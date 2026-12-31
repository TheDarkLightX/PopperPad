//! The life of one bounty: escrow, submissions, challenges and payouts, as pure decisions over immutable values.

mod command;
mod encoding;
mod evidence;
mod transition;

pub use command::{
    CancelBounty, MarketAction, MarketCommand, OpenBounty, OpenChallenge, Payout, ResolveChallenge,
    SettleBounty, SubmitCandidate, VerifySubmission,
};
pub(crate) use encoding::framed;
pub use encoding::{market_policy_hash, market_state_hash, market_state_json};
pub use evidence::{
    challenge_verifier_statement, submission_verifier_statement, verifier_receipt_json,
    verifier_receipt_ref, verifier_statement_json, verifier_statement_signing_bytes,
    ChallengeVerifierStatement, MarketEvidence, StatementScope, SubmissionVerifierStatement,
    VerifierReceipt, VerifierStatement,
};
pub(crate) use transition::reject;
pub use transition::{apply_market_command, MarketDecision};

use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::object;
use crate::refs::{closed_text, is_ref};
use crate::values::Amount;
use std::collections::BTreeSet;
use std::ops::Deref;

closed_text!(BountyPhase {
    Draft = "draft",
    Open = "open",
    Payable = "payable",
    Settled = "settled",
    Expired = "expired",
    Canceled = "canceled",
});
closed_text!(SubmissionStatus { Pending = "pending", Verified = "verified", Rejected = "rejected" });
closed_text!(ChallengeStatus { Open = "open", Upheld = "upheld", Rejected = "rejected" });
closed_text!(SubmissionVerdict { Accepted = "accepted", Rejected = "rejected" });
closed_text!(ChallengeVerdict { Upheld = "upheld", Rejected = "rejected" });
closed_text!(
    /// The reference publishes this order as `REJECTION_PRECEDENCE`.
    RejectionCode {
        InvalidState = "INVALID_STATE",
        InvalidPolicy = "INVALID_POLICY",
        InvalidCommand = "INVALID_COMMAND",
        InvalidEvidence = "INVALID_EVIDENCE",
        DuplicateCommand = "DUPLICATE_COMMAND",
        WrongPhase = "WRONG_PHASE",
        TimeWindow = "TIME_WINDOW",
        DuplicateEntity = "DUPLICATE_ENTITY",
        UnknownEntity = "UNKNOWN_ENTITY",
        PolicyMismatch = "POLICY_MISMATCH",
        MissingEvidence = "MISSING_EVIDENCE",
        InsufficientAmount = "INSUFFICIENT_AMOUNT",
        ConservationFailure = "CONSERVATION_FAILURE",
    }
);

/// What the sponsor of a bounty offers. [`BountyTerms::new`] checks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermsFields {
    pub bounty_id: String,
    pub sponsor_ref: String,
    pub claim_ref: String,
    pub context_ref: Option<String>,
    pub reward: Amount,
    pub minimum_submission_bond: Amount,
    pub deadline_epoch_s: u64,
    pub challenge_window_seconds: u64,
    pub accepted_recipe_refs: BTreeSet<String>,
    pub accepted_verifier_refs: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BountyTerms(TermsFields);

impl BountyTerms {
    pub fn new(fields: TermsFields) -> Result<Self> {
        require(is_id(&fields.bounty_id), "invalid bounty_id")?;
        require(
            !fields.sponsor_ref.is_empty(),
            "sponsor_ref must be non-empty",
        )?;
        require(
            is_ref(&fields.claim_ref),
            "claim_ref must be sha256:<64hex>",
        )?;
        require(
            fields.context_ref.as_deref().is_none_or(is_ref),
            "context_ref must be null or sha256:<64hex>",
        )?;
        require(fields.reward > Amount::ZERO, "reward must be positive")?;
        require(
            are_some_refs(&fields.accepted_recipe_refs),
            "accepted_recipe_refs must be non-empty valid refs",
        )?;
        require(
            are_some_refs(&fields.accepted_verifier_refs),
            "accepted_verifier_refs must be non-empty valid refs",
        )?;
        Ok(Self(fields))
    }
}

impl Deref for BountyTerms {
    type Target = TermsFields;

    fn deref(&self) -> &TermsFields {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmissionState {
    pub submission_id: String,
    pub submitter_ref: String,
    pub recipe_ref: String,
    pub verifier_ref: String,
    pub evidence_refs: Vec<String>,
    pub artifact_refs: Vec<String>,
    pub submitted_at: u64,
    pub status: SubmissionStatus,
    pub bond_locked: Amount,
    pub verifier_receipt_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChallengeState {
    pub challenge_id: String,
    pub submission_id: String,
    pub challenger_ref: String,
    pub finding_kind: String,
    pub evidence_refs: Vec<String>,
    pub opened_at: u64,
    pub status: ChallengeStatus,
    pub deposit_locked: Amount,
    pub verifier_receipt_ref: Option<String>,
}

/// One bounty. Every transition first checks it with
/// [`market_state_violations`](crate::market_invariants::market_state_violations).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BountyState {
    pub terms: BountyTerms,
    pub phase: BountyPhase,
    pub escrow_locked: Amount,
    pub submissions: Vec<SubmissionState>,
    pub challenges: Vec<ChallengeState>,
    pub payable_submission_ids: Vec<String>,
    pub settlement_ref: Option<String>,
    pub processed_command_ids: BTreeSet<String>,
}

impl BountyState {
    #[must_use]
    pub fn submission(&self, submission_id: &str) -> Option<&SubmissionState> {
        self.submissions
            .iter()
            .find(|submission| submission.submission_id == submission_id)
    }

    #[must_use]
    pub fn challenge(&self, challenge_id: &str) -> Option<&ChallengeState> {
        self.challenges
            .iter()
            .find(|challenge| challenge.challenge_id == challenge_id)
    }
}

#[must_use]
pub fn initial_bounty(terms: BountyTerms) -> BountyState {
    BountyState {
        terms,
        phase: BountyPhase::Draft,
        escrow_locked: Amount::ZERO,
        submissions: Vec::new(),
        challenges: Vec::new(),
        payable_submission_ids: Vec::new(),
        settlement_ref: None,
        processed_command_ids: BTreeSet::new(),
    }
}

/// The rules of a market. [`MarketPolicy::new`] checks them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyFields {
    pub minimum_bounty: Amount,
    pub minimum_submission_bond: Amount,
    pub minimum_challenge_deposit: Amount,
    pub slashable_findings: BTreeSet<String>,
    pub treasury_ref: String,
    pub challenge_resolution_seconds: u64,
    pub version: String,
}

impl PolicyFields {
    /// The defaults, for a market without minimum amounts.
    #[must_use]
    pub fn with_findings(slashable_findings: BTreeSet<String>) -> Self {
        Self {
            minimum_bounty: Amount::ZERO,
            minimum_submission_bond: Amount::ZERO,
            minimum_challenge_deposit: Amount::ZERO,
            slashable_findings,
            treasury_ref: "protocol:treasury".to_owned(),
            challenge_resolution_seconds: 86_400,
            version: "popperpad/market-policy/v1".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketPolicy(PolicyFields);

impl MarketPolicy {
    pub fn new(fields: PolicyFields) -> Result<Self> {
        require(
            !fields.version.is_empty(),
            "version must be a non-empty string",
        )?;
        require(
            !fields.slashable_findings.is_empty(),
            "slashable_findings must be non-empty",
        )?;
        require(
            !fields.treasury_ref.is_empty(),
            "treasury_ref must be non-empty",
        )?;
        Ok(Self(fields))
    }
}

impl Deref for MarketPolicy {
    type Target = PolicyFields;

    fn deref(&self) -> &PolicyFields {
        &self.0
    }
}

/// One movement of money that the shell has to carry out.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketEffect {
    pub kind: &'static str,
    pub account_ref: String,
    pub amount: Amount,
    pub subject_ref: String,
    pub metadata: Map,
}

impl MarketEffect {
    fn new(kind: &'static str, account_ref: &str, amount: Amount, subject_ref: &str) -> Self {
        Self {
            kind,
            account_ref: account_ref.to_owned(),
            amount,
            subject_ref: subject_ref.to_owned(),
            metadata: Map::new(),
        }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.metadata.insert(name.to_owned(), value.into());
        self
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "kind" => self.kind,
            "account_ref" => &self.account_ref,
            "amount_atoms" => self.amount,
            "subject_ref" => &self.subject_ref,
            "metadata" => self.metadata.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionReceipt {
    pub version: &'static str,
    pub bounty_id: String,
    pub command_id: String,
    pub event_kind: &'static str,
    pub occurred_at: u64,
    pub previous_phase: BountyPhase,
    pub next_phase: BountyPhase,
    pub command_hash: String,
    pub state_hash: String,
    pub effect_plan_hash: String,
}

/// 1 to 128 ASCII letters, digits or characters of `._:/-`.
pub(crate) fn is_id(text: &str) -> bool {
    (1..=128).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:/-".contains(&byte))
}

pub(crate) fn are_refs(refs: &[String]) -> bool {
    refs.iter().all(|reference| is_ref(reference))
}

fn are_some_refs(refs: &BTreeSet<String>) -> bool {
    !refs.is_empty() && refs.iter().all(|reference| is_ref(reference))
}

fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::value(message))
    }
}
