//! A bounty as signed, hash-linked events that anyone can replay to the same state.
//!
//! A bounty object fixes the terms, the policy and the unit of money. Each later step is an event that names the one
//! before it and carries its author's signature. The author, the payouts and the settlement reference are derived from
//! the signer and the state, so an event cannot claim them.

mod form;

pub use crate::market::verifier_statement_signing_bytes as verdict_signing_bytes;
pub use form::{event_json, event_signing_bytes, parse_bounty, parse_market_event};

use crate::json::Json;
use crate::market::{
    apply_market_command, challenge_verifier_statement, initial_bounty,
    submission_verifier_statement, verifier_receipt_ref, BountyState, BountyTerms, CancelBounty,
    MarketAction, MarketCommand, MarketEffect, MarketEvidence, MarketPolicy, OpenBounty,
    OpenChallenge, Payout, ResolveChallenge, SettleBounty, SubmissionState, SubmitCandidate,
    TransitionReceipt, VerifierReceipt, VerifierStatement, VerifySubmission,
};
use crate::result::{Committed, Decision, Reject};
use crate::values::Amount;
use crate::verifier::ed25519_verifier_ref;
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// The only payout rule: the submission that was handed in first gets everything.
pub const FIRST_VALID: &str = "first_valid";
/// In one list. Every later read of a bounty hashes all of it at each step, so nobody may post an event that makes
/// that slow.
pub const MAX_ENTRIES: usize = 64;
/// Characters in one string.
pub const MAX_TEXT: usize = 256;
/// 9999-12-31T23:59:59Z, the last time a log record can carry.
pub const LAST_RECORDABLE_SECOND: u64 = 253_402_300_799;

/// What a sponsor offers. `asset` names the unit every amount is counted in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bounty {
    pub terms: BountyTerms,
    pub policy: MarketPolicy,
    pub asset: String,
}

/// One step. Only [`parse_market_event`] checks the signature of one from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketEvent {
    pub bounty_ref: String,
    pub previous_ref: String,
    pub occurred_at: u64,
    pub action: EventAction,
    pub signer_key: [u8; 32],
}

impl MarketEvent {
    #[must_use]
    pub fn signer_ref(&self) -> String {
        ed25519_verifier_ref(&self.signer_key).expect("a key of 32 bytes")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventAction {
    Open,
    Submit {
        submission_id: String,
        recipe_ref: String,
        verifier_ref: String,
        evidence_refs: Vec<String>,
        artifact_refs: Vec<String>,
        bond: Amount,
    },
    /// `verify` or `resolve`, with the signature of the verifier's receipt.
    Judge {
        verdict: Verdict,
        receipt_signature: [u8; 64],
    },
    Challenge {
        challenge_id: String,
        submission_id: String,
        finding_kind: String,
        evidence_refs: Vec<String>,
        deposit: Amount,
    },
    Advance,
    Settle,
    Cancel,
}

/// What a verifier decides about one entry of a bounty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Verify {
        submission_id: String,
        accepted: bool,
    },
    Resolve {
        challenge_id: String,
        upheld: bool,
    },
}

/// An event and when the log that holds it recorded it, in seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedEvent {
    pub event_ref: String,
    pub event: MarketEvent,
    /// Negative for a time before 1970 or one that cannot be read, and as late as any event can be.
    pub recorded_at: i128,
}

/// A bounty after its first events. `effects` are all money movements so far.
#[derive(Debug, Clone, PartialEq)]
pub struct BountyBook {
    pub bounty_ref: String,
    pub bounty: Bounty,
    pub state: BountyState,
    pub head_ref: String,
    pub last_time: u64,
    pub effects: Vec<MarketEffect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefusedEvent {
    pub event_ref: String,
    pub reason: Reject,
}

/// The one line of events that counts, and what the rules refused on the way.
#[derive(Debug, Clone, PartialEq)]
pub struct BountyHistory {
    pub book: BountyBook,
    pub applied: Vec<String>,
    pub refused: Vec<RefusedEvent>,
}

pub type BookDecision = Decision<BountyBook, MarketEffect, TransitionReceipt>;

#[must_use]
pub fn open_book(bounty_ref: &str, bounty: Bounty) -> BountyBook {
    BountyBook {
        bounty_ref: bounty_ref.to_owned(),
        state: initial_bounty(bounty.terms.clone()),
        bounty,
        head_ref: bounty_ref.to_owned(),
        last_time: 0,
        effects: Vec::new(),
    }
}

/// What a verifier signs to verify or resolve now, or nothing when the entry does not exist.
#[must_use]
pub fn verdict_statement(book: &BountyBook, verdict: &Verdict) -> Option<VerifierStatement> {
    let (state, policy) = (&book.state, &book.bounty.policy);
    // A statement takes only the outcome from the command, so the rest of the command can stay empty.
    let (verifier_ref, verifier_receipt_ref) = (String::new(), String::new());
    match verdict {
        Verdict::Verify {
            submission_id,
            accepted,
        } => {
            let submission = state.submission(submission_id)?;
            let command = VerifySubmission {
                submission_id: submission_id.clone(),
                verifier_ref,
                verifier_receipt_ref,
                accepted: *accepted,
            };
            let statement = submission_verifier_statement(state, &command, policy, submission);
            Some(VerifierStatement::Submission(statement))
        }
        Verdict::Resolve {
            challenge_id,
            upheld,
        } => {
            let challenge = state.challenge(challenge_id)?;
            let command = ResolveChallenge {
                challenge_id: challenge_id.clone(),
                verifier_ref,
                verifier_receipt_ref,
                upheld: *upheld,
            };
            let statement = challenge_verifier_statement(state, &command, policy, challenge);
            Some(VerifierStatement::Challenge(statement))
        }
    }
}

/// Decide one event against the book it follows. A refused event changes nothing.
pub fn apply_market_event(book: &BountyBook, event_ref: &str, event: &MarketEvent) -> BookDecision {
    if event.bounty_ref != book.bounty_ref {
        return Err(refusal("WRONG_BOUNTY", &event.bounty_ref));
    }
    if event.previous_ref != book.head_ref {
        let reason = format!("the bounty is at {}", book.head_ref);
        return Err(refusal("STALE_EVENT", reason));
    }
    if event.occurred_at < book.last_time {
        let reason = format!("the event before it is from {}", book.last_time);
        return Err(refusal("TIME_WENT_BACK", reason));
    }
    let (action, evidence) = market_action(book, event);
    let command = MarketCommand {
        command_id: event.previous_ref.clone(),
        now_epoch_s: event.occurred_at,
        action,
    };
    let decided = apply_market_command(&book.state, &command, &book.bounty.policy, &evidence)?;
    Ok(Committed {
        next_state: BountyBook {
            bounty_ref: book.bounty_ref.clone(),
            bounty: book.bounty.clone(),
            state: decided.next_state,
            head_ref: event_ref.to_owned(),
            last_time: event.occurred_at,
            effects: [book.effects.as_slice(), &decided.effects].concat(),
        },
        effects: decided.effects,
        receipt: decided.receipt,
        failure: decided.failure,
    })
}

/// Follow the links from the bounty. Where several events follow the same one, the earliest valid one counts.
///
/// `events` are in the order the log recorded them. Later additions can only extend the result, never change the part
/// already decided. An event recorded before the time it claims never counts, so nobody can end a waiting period early
/// by signing a later time.
#[must_use]
pub fn replay_bounty(bounty_ref: &str, bounty: Bounty, events: &[RecordedEvent]) -> BountyHistory {
    let mut followers: BTreeMap<&str, Vec<&RecordedEvent>> = BTreeMap::new();
    for recorded in events {
        let previous_ref = &recorded.event.previous_ref;
        followers.entry(previous_ref).or_default().push(recorded);
    }
    let mut book = open_book(bounty_ref, bounty);
    let mut applied = Vec::new();
    let mut refused = Vec::new();
    'next: loop {
        // Taken out of the map, so refs that lead back to themselves do not go on for ever.
        for recorded in followers.remove(book.head_ref.as_str()).unwrap_or_default() {
            let event_ref = recorded.event_ref.clone();
            match apply_recorded(&book, recorded) {
                Ok(decided) => {
                    book = decided.next_state;
                    applied.push(event_ref);
                    continue 'next;
                }
                Err(reason) => refused.push(RefusedEvent { event_ref, reason }),
            }
        }
        return BountyHistory {
            book,
            applied,
            refused,
        };
    }
}

fn apply_recorded(book: &BountyBook, recorded: &RecordedEvent) -> BookDecision {
    if i128::from(recorded.event.occurred_at) > recorded.recorded_at {
        let reason = format!("it was recorded at {}", recorded.recorded_at);
        return Err(refusal("NOT_YET_HAPPENED", reason));
    }
    apply_market_event(book, &recorded.event_ref, &recorded.event)
}

/// What each account received minus what it paid in, in atoms.
#[must_use]
pub fn net_positions(effects: &[MarketEffect]) -> BTreeMap<String, BigInt> {
    let mut totals: BTreeMap<String, BigInt> = BTreeMap::new();
    for effect in effects {
        let total = totals.entry(effect.account_ref.clone()).or_default();
        if effect.kind.starts_with("lock_") {
            *total -= effect.amount.atoms();
        } else {
            *total += effect.amount.atoms();
        }
    }
    totals
}

/// Everything the bounty still holds. Together with the net positions it is always zero.
#[must_use]
pub fn locked_atoms(state: &BountyState) -> BigInt {
    let bonds = state.submissions.iter().map(|it| it.bond_locked);
    let deposits = state.challenges.iter().map(|it| it.deposit_locked);
    let amounts = bonds.chain(deposits).chain([state.escrow_locked]);
    amounts.map(|amount| BigInt::from(amount.atoms())).sum()
}

/// The market action that an event stands for, and the evidence that it brings.
fn market_action(book: &BountyBook, event: &MarketEvent) -> (MarketAction, MarketEvidence) {
    let signer = event.signer_ref();
    let action = match &event.action {
        EventAction::Judge {
            verdict,
            receipt_signature,
        } => return judge(book, event, signer, verdict, receipt_signature),
        EventAction::Open => MarketAction::OpenBounty(OpenBounty {
            sponsor_ref: signer,
            funded: (book.bounty.terms.reward).max(book.bounty.policy.minimum_bounty),
        }),
        EventAction::Submit {
            submission_id,
            recipe_ref,
            verifier_ref,
            evidence_refs,
            artifact_refs,
            bond,
        } => MarketAction::SubmitCandidate(SubmitCandidate {
            submission_id: submission_id.clone(),
            submitter_ref: signer,
            recipe_ref: recipe_ref.clone(),
            verifier_ref: verifier_ref.clone(),
            evidence_refs: evidence_refs.clone(),
            artifact_refs: artifact_refs.clone(),
            bond: *bond,
        }),
        EventAction::Challenge {
            challenge_id,
            submission_id,
            finding_kind,
            evidence_refs,
            deposit,
        } => MarketAction::OpenChallenge(OpenChallenge {
            challenge_id: challenge_id.clone(),
            submission_id: submission_id.clone(),
            challenger_ref: signer,
            finding_kind: finding_kind.clone(),
            evidence_refs: evidence_refs.clone(),
            deposit: *deposit,
        }),
        EventAction::Advance => MarketAction::AdvanceBounty,
        EventAction::Settle => MarketAction::SettleBounty(SettleBounty {
            settlement_ref: event.previous_ref.clone(),
            payouts: first_valid_payout(&book.state).into_iter().collect(),
        }),
        EventAction::Cancel => MarketAction::CancelBounty(CancelBounty {
            sponsor_ref: signer,
        }),
    };
    (action, MarketEvidence::default())
}

/// A verdict with its receipt. If the entry does not exist or the signer is no verifier, it has none, and names a ref
/// that no receipt has.
fn judge(
    book: &BountyBook,
    event: &MarketEvent,
    signer: String,
    verdict: &Verdict,
    receipt_signature: &[u8; 64],
) -> (MarketAction, MarketEvidence) {
    // What a verifier signs covers the whole state, so this looks at the signer before it builds that.
    let is_verifier = book.bounty.terms.accepted_verifier_refs.contains(&signer);
    let receipt = is_verifier
        .then(|| verdict_statement(book, verdict))
        .flatten()
        .map(|statement| VerifierReceipt {
            statement,
            public_key: event.signer_key.to_vec(),
            signature: receipt_signature.to_vec(),
        });
    let receipt_ref = receipt
        .as_ref()
        .map_or_else(|| event.previous_ref.clone(), verifier_receipt_ref);
    let action = match verdict {
        Verdict::Verify {
            submission_id,
            accepted,
        } => MarketAction::VerifySubmission(VerifySubmission {
            submission_id: submission_id.clone(),
            verifier_ref: signer,
            verifier_receipt_ref: receipt_ref,
            accepted: *accepted,
        }),
        Verdict::Resolve {
            challenge_id,
            upheld,
        } => MarketAction::ResolveChallenge(ResolveChallenge {
            challenge_id: challenge_id.clone(),
            verifier_ref: signer,
            verifier_receipt_ref: receipt_ref,
            upheld: *upheld,
        }),
    };
    let verifier_receipts = receipt.into_iter().collect();
    (action, MarketEvidence { verifier_receipts })
}

/// The whole escrow goes to the payable submission that was handed in first.
fn first_valid_payout(state: &BountyState) -> Option<Payout> {
    let payable = &state.payable_submission_ids;
    let is_payable = |it: &&SubmissionState| payable.contains(&it.submission_id);
    let winner = state.submissions.iter().find(is_payable)?;
    Some(Payout {
        recipient_ref: winner.submitter_ref.clone(),
        submission_id: winner.submission_id.clone(),
        amount: state.escrow_locked,
    })
}

fn refusal(code: &str, reason: impl Into<Json>) -> Reject {
    Reject::new(code).with("reason", reason)
}
