use super::{ChallengeVerdict, SubmissionVerdict};
use crate::json::Json;
use crate::object;
use crate::values::Amount;

/// A request to change a bounty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketCommand {
    pub command_id: String,
    pub now_epoch_s: u64,
    pub action: MarketAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarketAction {
    OpenBounty(OpenBounty),
    SubmitCandidate(SubmitCandidate),
    VerifySubmission(VerifySubmission),
    OpenChallenge(OpenChallenge),
    ResolveChallenge(ResolveChallenge),
    AdvanceBounty,
    SettleBounty(SettleBounty),
    CancelBounty(CancelBounty),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenBounty {
    pub sponsor_ref: String,
    pub funded: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitCandidate {
    pub submission_id: String,
    pub submitter_ref: String,
    pub recipe_ref: String,
    pub verifier_ref: String,
    pub evidence_refs: Vec<String>,
    pub artifact_refs: Vec<String>,
    pub bond: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifySubmission {
    pub submission_id: String,
    pub verifier_ref: String,
    pub verifier_receipt_ref: String,
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenChallenge {
    pub challenge_id: String,
    pub submission_id: String,
    pub challenger_ref: String,
    pub finding_kind: String,
    pub evidence_refs: Vec<String>,
    pub deposit: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveChallenge {
    pub challenge_id: String,
    pub verifier_ref: String,
    pub verifier_receipt_ref: String,
    pub upheld: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettleBounty {
    pub settlement_ref: String,
    pub payouts: Vec<Payout>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payout {
    pub recipient_ref: String,
    pub submission_id: String,
    pub amount: Amount,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelBounty {
    pub sponsor_ref: String,
}

impl MarketCommand {
    /// The value that the receipt of a transition commits to.
    pub(super) fn as_json(&self) -> Json {
        let (id, now) = (&self.command_id, self.now_epoch_s);
        match &self.action {
            MarketAction::OpenBounty(action) => object! {
                "kind" => "open_bounty",
                "command_id" => id,
                "sponsor_ref" => &action.sponsor_ref,
                "funded_atoms" => action.funded,
                "now_epoch_s" => now,
            },
            MarketAction::SubmitCandidate(action) => object! {
                "kind" => "submit_candidate",
                "command_id" => id,
                "submission_id" => &action.submission_id,
                "submitter_ref" => &action.submitter_ref,
                "recipe_ref" => &action.recipe_ref,
                "verifier_ref" => &action.verifier_ref,
                "evidence_refs" => action.evidence_refs.clone(),
                "artifact_refs" => action.artifact_refs.clone(),
                "bond_atoms" => action.bond,
                "now_epoch_s" => now,
            },
            MarketAction::VerifySubmission(action) => object! {
                "kind" => "verify_submission",
                "command_id" => id,
                "submission_id" => &action.submission_id,
                "verifier_ref" => &action.verifier_ref,
                "verifier_receipt_ref" => &action.verifier_receipt_ref,
                "accepted" => action.accepted,
                "now_epoch_s" => now,
            },
            MarketAction::OpenChallenge(action) => object! {
                "kind" => "open_challenge",
                "command_id" => id,
                "challenge_id" => &action.challenge_id,
                "submission_id" => &action.submission_id,
                "challenger_ref" => &action.challenger_ref,
                "finding_kind" => &action.finding_kind,
                "evidence_refs" => action.evidence_refs.clone(),
                "deposit_atoms" => action.deposit,
                "now_epoch_s" => now,
            },
            MarketAction::ResolveChallenge(action) => object! {
                "kind" => "resolve_challenge",
                "command_id" => id,
                "challenge_id" => &action.challenge_id,
                "verifier_ref" => &action.verifier_ref,
                "verifier_receipt_ref" => &action.verifier_receipt_ref,
                "upheld" => action.upheld,
                "now_epoch_s" => now,
            },
            MarketAction::AdvanceBounty => object! {
                "kind" => "advance_bounty",
                "command_id" => id,
                "now_epoch_s" => now,
            },
            MarketAction::SettleBounty(action) => object! {
                "kind" => "settle_bounty",
                "command_id" => id,
                "settlement_ref" => &action.settlement_ref,
                "payouts" => action.payouts.iter().map(Payout::as_json).collect::<Vec<_>>(),
                "now_epoch_s" => now,
            },
            MarketAction::CancelBounty(action) => object! {
                "kind" => "cancel_bounty",
                "command_id" => id,
                "sponsor_ref" => &action.sponsor_ref,
                "now_epoch_s" => now,
            },
        }
    }
}

impl VerifySubmission {
    #[must_use]
    pub const fn outcome(&self) -> SubmissionVerdict {
        if self.accepted {
            SubmissionVerdict::Accepted
        } else {
            SubmissionVerdict::Rejected
        }
    }
}

impl ResolveChallenge {
    #[must_use]
    pub const fn outcome(&self) -> ChallengeVerdict {
        if self.upheld {
            ChallengeVerdict::Upheld
        } else {
            ChallengeVerdict::Rejected
        }
    }
}

impl Payout {
    fn as_json(&self) -> Json {
        object! {
            "recipient_ref" => &self.recipient_ref,
            "submission_id" => &self.submission_id,
            "amount_atoms" => self.amount,
        }
    }
}
