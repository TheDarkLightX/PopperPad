//! The `popperpad market` commands.

use super::{integer, path, plain, Shell};
use crate::files;
use crate::keys::SigningKey;
use crate::market_book::{Market, PostedEvent};
use crate::pad::Pad;
use clap::Subcommand;
use num_bigint::BigInt;
use popperpad_core::error::require;
use popperpad_core::json::{loads_bytes, Map};
use popperpad_core::market_events::{
    locked_atoms, net_positions, BountyHistory, EventAction, Verdict,
};
use popperpad_core::schemas::SCHEMA_EVIDENCE_V1;
use popperpad_core::{object, utc, Error, Json, Result};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a signing key
    Keygen {
        #[arg(long, value_parser = path())]
        out: PathBuf,
    },
    /// Print the account a key controls
    Account {
        #[command(flatten)]
        signer: Signer,
    },
    /// Offer a bounty and sign its opening
    Open {
        #[command(flatten)]
        signer: Signer,
        /// Path to a popperpad/market/bounty/v1 object (or '-' for stdin)
        #[arg(long, value_parser = path())]
        bounty: PathBuf,
    },
    /// Hand in evidence for a bounty
    Submit(Submission),
    /// Judge a submission as an accepted verifier
    Verify {
        #[command(flatten)]
        on: Target,
        submission_id: String,
        #[command(flatten)]
        verdict: Acceptance,
    },
    /// Dispute a verified submission
    Challenge(Dispute),
    /// Judge a challenge as an accepted verifier
    Resolve {
        #[command(flatten)]
        on: Target,
        challenge_id: String,
        #[command(flatten)]
        verdict: Ruling,
    },
    /// Close the challenge window once it has passed
    Advance(Target),
    /// Pay the first valid submission and return the bonds
    Settle(Target),
    /// Withdraw your bounty before anyone has worked on it
    Cancel(Target),
    /// Show one bounty, or all of them
    Show {
        /// Bounty ref (sha256:<64hex>)
        bounty_ref: Option<String>,
    },
}

#[derive(Debug, clap::Args)]
pub struct Signer {
    /// Path to your Ed25519 private key (PEM)
    #[arg(long, value_parser = path())]
    key: PathBuf,
}

#[derive(Debug, clap::Args)]
pub struct Target {
    #[command(flatten)]
    signer: Signer,
    /// Bounty ref (sha256:<64hex>)
    bounty_ref: String,
}

#[derive(Debug, clap::Args)]
pub struct Submission {
    #[command(flatten)]
    on: Target,
    /// Accepted recipe ref
    #[arg(long)]
    recipe: String,
    /// Accepted verifier account that should judge it
    #[arg(long)]
    verifier: String,
    /// Evidence ref; repeatable
    #[arg(long, required = true)]
    evidence: Vec<String>,
    /// Artifact ref; repeatable
    #[arg(long)]
    artifact: Vec<String>,
    /// Bond in atoms
    #[arg(long, value_parser = integer)]
    bond: BigInt,
    /// Submission id (default: s1, s2, ...)
    #[arg(long)]
    id: Option<String>,
}

#[derive(Debug, clap::Args)]
pub struct Dispute {
    #[command(flatten)]
    on: Target,
    submission_id: String,
    /// Finding kind listed in the bounty's policy
    #[arg(long)]
    finding: String,
    /// Evidence ref; repeatable
    #[arg(long, required = true)]
    evidence: Vec<String>,
    /// Deposit in atoms
    #[arg(long, value_parser = integer)]
    deposit: BigInt,
    /// Challenge id (default: c1, c2, ...)
    #[arg(long)]
    id: Option<String>,
}

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct Acceptance {
    #[arg(long)]
    accept: bool,
    #[arg(long)]
    reject: bool,
}

#[derive(Debug, clap::Args)]
#[group(required = true, multiple = false)]
pub struct Ruling {
    #[arg(long)]
    uphold: bool,
    #[arg(long)]
    reject: bool,
}

impl Command {
    /// Whether the command makes the pad if there is none.
    pub const fn needs_pad(&self) -> bool {
        !matches!(
            self,
            Self::Keygen { .. } | Self::Account { .. } | Self::Show { .. }
        )
    }
}

pub fn run(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    match answer(command, pad, shell) {
        Ok(shown) => shell.print(&shown, 0),
        Err(error) if error.is_value_error() || error.is_os_error() => {
            shell.print(&object! {"ok" => false, "error" => error.message}, 1)
        }
        Err(error) => Err(error),
    }
}

fn answer(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<Json> {
    let mut market = Market::new(pad);
    let mut post = |on: &Target, action| {
        let posted = market.post(&on.bounty_ref, action, &on.signer.key()?, None)?;
        Ok(show_posted(&posted, shell))
    };
    let judge = |verdict| EventAction::Judge {
        verdict,
        receipt_signature: [0; 64],
    };
    match command {
        Command::Keygen { out } => Ok(show_account(&SigningKey::create(&plain(&out))?)),
        Command::Account { signer } => Ok(show_account(&signer.key()?)),
        Command::Show { bounty_ref } => show_market(&market, bounty_ref, shell),
        Command::Open { signer, bounty } => {
            let key = signer.key()?;
            let terms = loads_bytes(&shell.read(&bounty)?).map_err(|error| {
                let path = bounty.display();
                Error::validation(format!("{path} is not JSON: {}", error.message))
            })?;
            let posted = market.open(&terms, &key, None)?;
            Ok(show_posted(&posted, shell))
        }
        Command::Submit(given) => {
            let key = given.on.signer.key()?;
            let action = given.action(&market)?;
            let posted = market.post(&given.on.bounty_ref, action, &key, None)?;
            Ok(show_posted(&posted, shell))
        }
        Command::Challenge(given) => {
            let key = given.on.signer.key()?;
            let action = given.action(&market)?;
            let posted = market.post(&given.on.bounty_ref, action, &key, None)?;
            Ok(show_posted(&posted, shell))
        }
        Command::Verify {
            on,
            submission_id,
            verdict: Acceptance { accept, .. },
        } => post(
            &on,
            judge(Verdict::Verify {
                submission_id,
                accepted: accept,
            }),
        ),
        Command::Resolve {
            on,
            challenge_id,
            verdict: Ruling { uphold, .. },
        } => post(
            &on,
            judge(Verdict::Resolve {
                challenge_id,
                upheld: uphold,
            }),
        ),
        Command::Advance(on) => post(&on, EventAction::Advance),
        Command::Settle(on) => post(&on, EventAction::Settle),
        Command::Cancel(on) => post(&on, EventAction::Cancel),
    }
}

impl Signer {
    fn key(&self) -> Result<SigningKey> {
        SigningKey::load(&plain(&self.key))
    }
}

impl Submission {
    fn action(&self, market: &Market) -> Result<EventAction> {
        let recorded = market.recorded()?;
        let state = &recorded.history(&self.on.bounty_ref)?.book.state;
        let action = object! {
            "kind" => "submit",
            "submission_id" => id_or(self.id.as_ref(), 's', state.submissions.len()),
            "recipe_ref" => &self.recipe,
            "verifier_ref" => &self.verifier,
            "evidence_refs" => distinct(&self.evidence),
            "artifact_refs" => distinct(&self.artifact),
            "bond_atoms" => self.bond.clone(),
        };
        read_action(&action, market, &self.evidence, &self.artifact)
    }
}

impl Dispute {
    fn action(&self, market: &Market) -> Result<EventAction> {
        let recorded = market.recorded()?;
        let state = &recorded.history(&self.on.bounty_ref)?.book.state;
        let action = object! {
            "kind" => "challenge",
            "challenge_id" => id_or(self.id.as_ref(), 'c', state.challenges.len()),
            "submission_id" => &self.submission_id,
            "finding_kind" => &self.finding,
            "evidence_refs" => distinct(&self.evidence),
            "deposit_atoms" => self.deposit.clone(),
        };
        read_action(&action, market, &self.evidence, &[])
    }
}

/// The action that is stated here. If it has no valid form, evidence that is missing is still the first error.
fn read_action(
    action: &Json,
    market: &Market,
    evidence: &[String],
    artifacts: &[String],
) -> Result<EventAction> {
    EventAction::from_json(action).or_else(|error| {
        let recorded = market.recorded()?;
        recorded.require(&distinct(evidence), Some(SCHEMA_EVIDENCE_V1))?;
        recorded.require(&distinct(artifacts), None)?;
        Err(Error::validation(format!(
            "INVALID_EVENT: {}",
            error.message
        )))
    })
}

fn distinct(refs: &[String]) -> Vec<String> {
    let refs: BTreeSet<&String> = refs.iter().collect();
    refs.into_iter().cloned().collect()
}

/// The id that was given, or the next one after the `count` entries there are.
fn id_or(given: Option<&String>, letter: char, count: usize) -> String {
    match given {
        Some(id) if !id.is_empty() => id.clone(),
        _ => format!("{letter}{}", count + 1),
    }
}

fn show_account(key: &SigningKey) -> Json {
    object! {
        "ok" => true,
        "account_ref" => key.reference(),
        "public_key_hex" => hex::encode(key.public_key()),
    }
}

fn show_posted(posted: &PostedEvent, shell: &Shell) -> Json {
    object! {
        "ok" => true,
        "event_ref" => &posted.event_ref,
        "record_hash" => &posted.record_hash,
        "outcome" => posted.failure_code.as_deref().unwrap_or("accepted"),
        "bounty" => show_bounty(&posted.history, shell),
    }
}

fn show_market(market: &Market, bounty_ref: Option<String>, shell: &Shell) -> Result<Json> {
    let missing = || format!("there is no pad at {}", market.pad.root().display());
    require(files::exists(market.pad.log.path())?, &missing())?;
    let recorded = market.recorded()?;
    let chosen = match bounty_ref {
        Some(bounty_ref) => vec![bounty_ref],
        None => recorded.bounties.keys().cloned().collect(),
    };
    let bounties = chosen.iter().map(|bounty_ref| {
        let mut shown = show_bounty(recorded.history(bounty_ref)?, shell);
        if let Json::Object(shown) = &mut shown {
            let untried = recorded.untried(bounty_ref)?;
            shown.insert("untried_events".to_owned(), untried.into());
        }
        Ok(shown)
    });
    let bounties = bounties.collect::<Result<Vec<_>>>()?;
    let unreadable = recorded.unreadable.iter();
    let unreadable: Map = unreadable
        .map(|(reference, reason)| (reference.clone(), reason.into()))
        .collect();
    Ok(object! {"ok" => true, "bounties" => bounties, "unreadable" => unreadable})
}

fn show_bounty(history: &BountyHistory, shell: &Shell) -> Json {
    let book = &history.book;
    let (terms, policy, state) = (&book.bounty.terms, &book.bounty.policy, &book.state);
    let now = utc::seconds_of(&(shell.clock)()).unwrap_or_default();
    let challenges_until = terms.deadline_epoch_s + terms.challenge_window_seconds;
    let refused = history.refused.iter();
    // A refused event can count once it is recorded again.
    let refused = refused.filter(|refused| !history.applied.contains(&refused.event_ref));
    let refused = refused.map(|refused| {
        object! {"event_ref" => &refused.event_ref, "code" => &refused.reason.code}
    });
    let submissions = state.submissions.iter().map(|submission| {
        object! {
            "submission_id" => &submission.submission_id,
            "submitter_ref" => &submission.submitter_ref,
            "status" => submission.status,
        }
    });
    let challenges = state.challenges.iter().map(|challenge| {
        let judged_by = challenge.opened_at + policy.challenge_resolution_seconds;
        object! {
            "challenge_id" => &challenge.challenge_id,
            "submission_id" => &challenge.submission_id,
            "status" => challenge.status,
            "judge_by_epoch_s" => challenges_until.max(judged_by),
        }
    });
    let net: Map = net_positions(&book.effects)
        .into_iter()
        .map(|(account_ref, atoms)| (account_ref, atoms.into()))
        .collect();
    object! {
        "bounty_ref" => &book.bounty_ref,
        "bounty_id" => &terms.bounty_id,
        "phase" => state.phase,
        "asset" => &book.bounty.asset,
        "sponsor_ref" => &terms.sponsor_ref,
        "treasury_ref" => &policy.treasury_ref,
        "claim_ref" => &terms.claim_ref,
        "reward_atoms" => terms.reward.max(policy.minimum_bounty),
        "minimum_submission_bond_atoms" =>
            terms.minimum_submission_bond.max(policy.minimum_submission_bond),
        // The rules refuse a challenge that risks nothing.
        "minimum_challenge_deposit_atoms" => policy.minimum_challenge_deposit.atoms().max(1),
        "deadline_epoch_s" => terms.deadline_epoch_s,
        "challenges_until_epoch_s" => challenges_until,
        "head_ref" => &book.head_ref,
        "last_event_epoch_s" => book.last_time,
        "last_event_is_in_the_future" => i128::from(book.last_time) > i128::from(now),
        "events" => history.applied.clone(),
        "refused_events" => refused.collect::<Vec<_>>(),
        "submissions" => submissions.collect::<Vec<_>>(),
        "challenges" => challenges.collect::<Vec<_>>(),
        "locked_atoms" => locked_atoms(state),
        "net_atoms" => net,
    }
}
