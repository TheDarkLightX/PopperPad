//! What every representable market state must satisfy.

use crate::json::Json;
use crate::market::{
    are_refs, is_id, BountyPhase, BountyState, ChallengeState, ChallengeStatus, SubmissionStatus,
};
use crate::object;
use crate::refs::{closed_text, is_ref};
use crate::values::Amount;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

closed_text!(
    /// The codes of the reference, without those for values that Rust's types and [`BountyTerms`] rule out.
    ///
    /// No [`BountyState`] can hold a time that breaks a rule. The four codes for such times are for a profile that
    /// names one, see [`refinement::market_adapter`](crate::refinement::market_adapter).
    ///
    /// [`BountyTerms`]: crate::market::BountyTerms
    MarketStateViolationCode {
        TermsDeadline = "terms_deadline",
        TermsChallengeWindow = "terms_challenge_window",
        SubmissionId = "submission_id",
        SubmissionSubmitterRef = "submission_submitter_ref",
        SubmissionRecipeRef = "submission_recipe_ref",
        SubmissionVerifierRef = "submission_verifier_ref",
        SubmissionEvidenceRefs = "submission_evidence_refs",
        SubmissionArtifactRefs = "submission_artifact_refs",
        SubmissionSubmittedAt = "submission_submitted_at",
        SubmissionReceiptRef = "submission_receipt_ref",
        ChallengeId = "challenge_id",
        ChallengeSubmissionId = "challenge_submission_id",
        ChallengeChallengerRef = "challenge_challenger_ref",
        ChallengeFindingKind = "challenge_finding_kind",
        ChallengeEvidenceRefs = "challenge_evidence_refs",
        ChallengeOpenedAt = "challenge_opened_at",
        ChallengeReceiptRef = "challenge_receipt_ref",
        DuplicateSubmissionId = "duplicate_submission_id",
        DuplicateChallengeId = "duplicate_challenge_id",
        ChallengeUnknownSubmission = "challenge_unknown_submission",
        DuplicatePayableSubmissionId = "duplicate_payable_submission_id",
        PayableUnknownSubmission = "payable_unknown_submission",
        PayableSubmissionNotVerified = "payable_submission_not_verified",
        PayableIdsFormat = "payable_ids_format",
        MultipleOpenChallenges = "multiple_open_challenges",
        OpenChallengeOutsideOpenPhase = "open_challenge_outside_open_phase",
        OpenChallengeWithoutDeposit = "open_challenge_without_deposit",
        ResolvedChallengeRetainsDeposit = "resolved_challenge_retains_deposit",
        RejectedSubmissionRetainsBond = "rejected_submission_retains_bond",
        TerminalRetainsBond = "terminal_retains_bond",
        TerminalRetainsDeposit = "terminal_retains_deposit",
        TerminalHasOpenChallenge = "terminal_has_open_challenge",
        NonSettledHasSettlement = "non_settled_has_settlement",
        SettlementRefType = "settlement_ref_type",
        ProcessedCommandIdsFormat = "processed_command_ids_format",
        DraftHasEscrow = "draft_has_escrow",
        DraftHasActivity = "draft_has_activity",
        OpenWithoutEscrow = "open_without_escrow",
        OpenHasPayableIds = "open_has_payable_ids",
        OpenHasSettlement = "open_has_settlement",
        PayableWithoutEscrow = "payable_without_escrow",
        PayableWithoutSubmission = "payable_without_submission",
        PayableWithOpenChallenge = "payable_with_open_challenge",
        SettledRetainsEscrow = "settled_retains_escrow",
        SettledWithoutPayableSubmission = "settled_without_payable_submission",
        SettledWithoutReceipt = "settled_without_receipt",
        ExpiredRetainsEscrow = "expired_retains_escrow",
        ExpiredHasPayableIds = "expired_has_payable_ids",
        CanceledRetainsEscrow = "canceled_retains_escrow",
        CanceledHasActivity = "canceled_has_activity",
    }
);
use MarketStateViolationCode as Code;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketStateViolation {
    pub code: MarketStateViolationCode,
    pub field_path: String,
    pub detail: String,
}

impl MarketStateViolation {
    #[must_use]
    pub fn render(&self) -> String {
        format!(
            "{} at {}: {}",
            self.code.as_str(),
            self.field_path,
            self.detail
        )
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "code" => self.code,
            "field_path" => &self.field_path,
            "detail" => &self.detail,
        }
    }
}

/// Every broken invariant, in a fixed order. The checks of later fields assume that earlier ones are well formed.
#[must_use]
pub fn market_state_violations(state: &BountyState) -> Vec<MarketStateViolation> {
    let fields = field_violations(state);
    if let Some(found) = fields.into_iter().find(|found| !found.is_empty()) {
        return found;
    }
    let mut found = Violations(Vec::new());
    for check in [
        uniqueness,
        references,
        payable,
        challenges_and_bonds,
        phase,
        terminal,
    ] {
        check(state, &mut found);
    }
    found.0
}

/// The malformed fields of the submissions, of the challenges and of the other collections. Only the first of the
/// three that is not empty is reported.
pub(crate) fn field_violations(state: &BountyState) -> [Vec<MarketStateViolation>; 3] {
    [submission_fields, challenge_fields, collection_fields].map(|check| {
        let mut found = Violations(Vec::new());
        check(state, &mut found);
        found.0
    })
}

struct Violations(Vec<MarketStateViolation>);

impl Violations {
    fn unless(&mut self, holds: bool, code: Code, field_path: impl Display, detail: impl Display) {
        if !holds {
            self.0.push(MarketStateViolation {
                code,
                field_path: field_path.to_string(),
                detail: detail.to_string(),
            });
        }
    }
}

fn submission_fields(state: &BountyState, found: &mut Violations) {
    for (index, submission) in state.submissions.iter().enumerate() {
        let mut check = |holds, code, field, detail| {
            found.unless(
                holds,
                code,
                format_args!("$.submissions[{index}].{field}"),
                detail,
            );
        };
        check(
            is_id(&submission.submission_id),
            Code::SubmissionId,
            "submission_id",
            "invalid id format",
        );
        check(
            !submission.submitter_ref.is_empty(),
            Code::SubmissionSubmitterRef,
            "submitter_ref",
            "must be non-empty string",
        );
        check(
            is_ref(&submission.recipe_ref),
            Code::SubmissionRecipeRef,
            "recipe_ref",
            "invalid ref format",
        );
        check(
            is_ref(&submission.verifier_ref),
            Code::SubmissionVerifierRef,
            "verifier_ref",
            "invalid ref format",
        );
        check(
            are_refs(&submission.evidence_refs),
            Code::SubmissionEvidenceRefs,
            "evidence_refs",
            "must be tuple of valid refs",
        );
        check(
            are_refs(&submission.artifact_refs),
            Code::SubmissionArtifactRefs,
            "artifact_refs",
            "must be tuple of valid refs",
        );
        check(
            submission
                .verifier_receipt_ref
                .as_deref()
                .is_none_or(is_ref),
            Code::SubmissionReceiptRef,
            "verifier_receipt_ref",
            "must be null or valid ref",
        );
    }
}

fn challenge_fields(state: &BountyState, found: &mut Violations) {
    for (index, challenge) in state.challenges.iter().enumerate() {
        let mut check = |holds, code, field, detail| {
            found.unless(
                holds,
                code,
                format_args!("$.challenges[{index}].{field}"),
                detail,
            );
        };
        check(
            is_id(&challenge.challenge_id),
            Code::ChallengeId,
            "challenge_id",
            "invalid id format",
        );
        check(
            is_id(&challenge.submission_id),
            Code::ChallengeSubmissionId,
            "submission_id",
            "invalid id format",
        );
        check(
            !challenge.challenger_ref.is_empty(),
            Code::ChallengeChallengerRef,
            "challenger_ref",
            "must be non-empty string",
        );
        check(
            !challenge.finding_kind.is_empty(),
            Code::ChallengeFindingKind,
            "finding_kind",
            "must be non-empty string",
        );
        check(
            are_refs(&challenge.evidence_refs),
            Code::ChallengeEvidenceRefs,
            "evidence_refs",
            "must be tuple of valid refs",
        );
        check(
            challenge.verifier_receipt_ref.as_deref().is_none_or(is_ref),
            Code::ChallengeReceiptRef,
            "verifier_receipt_ref",
            "must be null or valid ref",
        );
    }
}

fn collection_fields(state: &BountyState, found: &mut Violations) {
    found.unless(
        state.payable_submission_ids.iter().all(|id| is_id(id)),
        Code::PayableIdsFormat,
        "$.payable_submission_ids",
        "must be tuple of valid ids",
    );
    found.unless(
        state.settlement_ref.as_deref() != Some(""),
        Code::SettlementRefType,
        "$.settlement_ref",
        "must be null or non-empty string",
    );
    found.unless(
        state.processed_command_ids.iter().all(|id| is_id(id)),
        Code::ProcessedCommandIdsFormat,
        "$.processed_command_ids",
        "must contain valid ids",
    );
}

fn uniqueness(state: &BountyState, found: &mut Violations) {
    found.unless(
        all_differ(state.submissions.iter().map(|value| &value.submission_id)),
        Code::DuplicateSubmissionId,
        "$.submissions",
        "ids must be unique",
    );
    found.unless(
        all_differ(state.challenges.iter().map(|value| &value.challenge_id)),
        Code::DuplicateChallengeId,
        "$.challenges",
        "ids must be unique",
    );
    found.unless(
        all_differ(state.payable_submission_ids.iter()),
        Code::DuplicatePayableSubmissionId,
        "$.payable_submission_ids",
        "must be unique",
    );
}

fn all_differ<'a>(ids: impl Iterator<Item = &'a String>) -> bool {
    let mut seen = BTreeSet::new();
    ids.into_iter().all(|id| seen.insert(id))
}

fn references(state: &BountyState, found: &mut Violations) {
    let submission_ids: BTreeSet<_> = state
        .submissions
        .iter()
        .map(|submission| &submission.submission_id)
        .collect();
    for challenge in &state.challenges {
        found.unless(
            submission_ids.contains(&challenge.submission_id),
            Code::ChallengeUnknownSubmission,
            path_of(challenge),
            format_args!("references unknown submission {}", challenge.submission_id),
        );
    }
}

fn path_of(challenge: &ChallengeState) -> String {
    format!("$.challenges[{}]", challenge.challenge_id)
}

fn payable(state: &BountyState, found: &mut Violations) {
    let status_by_id: BTreeMap<_, _> = state
        .submissions
        .iter()
        .map(|submission| (&submission.submission_id, submission.status))
        .collect();
    for id in &state.payable_submission_ids {
        let path = format_args!("$.payable_submission_ids[{id}]");
        match status_by_id.get(id) {
            None => found.unless(
                false,
                Code::PayableUnknownSubmission,
                path,
                "references unknown submission",
            ),
            Some(status) => found.unless(
                *status == SubmissionStatus::Verified,
                Code::PayableSubmissionNotVerified,
                path,
                format_args!("submission status is {}, not verified", status.as_str()),
            ),
        }
    }
}

fn challenges_and_bonds(state: &BountyState, found: &mut Violations) {
    let open: Vec<_> = state
        .challenges
        .iter()
        .filter(|challenge| challenge.status == ChallengeStatus::Open)
        .collect();
    found.unless(
        all_differ(open.iter().map(|challenge| &challenge.submission_id)),
        Code::MultipleOpenChallenges,
        "$.challenges",
        "multiple open challenges per submission",
    );
    found.unless(
        open.is_empty() || state.phase == BountyPhase::Open,
        Code::OpenChallengeOutsideOpenPhase,
        "$.phase",
        "open challenges exist outside OPEN phase",
    );
    for challenge in open {
        found.unless(
            challenge.deposit_locked > Amount::ZERO,
            Code::OpenChallengeWithoutDeposit,
            path_of(challenge),
            "open challenge has no locked deposit",
        );
    }
    for challenge in &state.challenges {
        found.unless(
            challenge.status == ChallengeStatus::Open || challenge.deposit_locked == Amount::ZERO,
            Code::ResolvedChallengeRetainsDeposit,
            path_of(challenge),
            "resolved challenge retains deposit",
        );
    }
    for submission in &state.submissions {
        found.unless(
            submission.status != SubmissionStatus::Rejected
                || submission.bond_locked == Amount::ZERO,
            Code::RejectedSubmissionRetainsBond,
            format_args!("$.submissions[{}]", submission.submission_id),
            "rejected submission retains bond",
        );
    }
}

fn phase(state: &BountyState, found: &mut Violations) {
    let has_escrow = state.escrow_locked > Amount::ZERO;
    let has_payable_ids = !state.payable_submission_ids.is_empty();
    let has_settlement = state.settlement_ref.is_some();
    let has_activity =
        !state.submissions.is_empty() || !state.challenges.is_empty() || has_payable_ids;
    let (escrow, payable_ids, settlement) = (
        "$.escrow_locked",
        "$.payable_submission_ids",
        "$.settlement_ref",
    );
    match state.phase {
        BountyPhase::Draft => {
            found.unless(
                !has_escrow,
                Code::DraftHasEscrow,
                escrow,
                "draft must have zero escrow",
            );
            found.unless(
                !has_activity && !has_settlement,
                Code::DraftHasActivity,
                "$",
                "draft must have no activity",
            );
        }
        BountyPhase::Open => {
            found.unless(
                has_escrow,
                Code::OpenWithoutEscrow,
                escrow,
                "open must have positive escrow",
            );
            found.unless(
                !has_payable_ids,
                Code::OpenHasPayableIds,
                payable_ids,
                "open must have no payable ids",
            );
            found.unless(
                !has_settlement,
                Code::OpenHasSettlement,
                settlement,
                "open must have no settlement",
            );
        }
        BountyPhase::Payable => {
            found.unless(
                has_escrow,
                Code::PayableWithoutEscrow,
                escrow,
                "payable must have positive escrow",
            );
            found.unless(
                has_payable_ids,
                Code::PayableWithoutSubmission,
                payable_ids,
                "payable must have at least one submission",
            );
            found.unless(
                !has_open_challenge(state),
                Code::PayableWithOpenChallenge,
                "$.challenges",
                "payable must have no open challenges",
            );
        }
        BountyPhase::Settled => {
            found.unless(
                !has_escrow,
                Code::SettledRetainsEscrow,
                escrow,
                "settled must have zero escrow",
            );
            found.unless(
                has_payable_ids,
                Code::SettledWithoutPayableSubmission,
                payable_ids,
                "settled must reference payable submissions",
            );
            found.unless(
                has_settlement,
                Code::SettledWithoutReceipt,
                settlement,
                "settled must have a settlement ref",
            );
        }
        BountyPhase::Expired => {
            found.unless(
                !has_escrow,
                Code::ExpiredRetainsEscrow,
                escrow,
                "expired must have zero escrow",
            );
            found.unless(
                !has_payable_ids,
                Code::ExpiredHasPayableIds,
                payable_ids,
                "expired must have no payable ids",
            );
        }
        BountyPhase::Canceled => {
            found.unless(
                !has_escrow,
                Code::CanceledRetainsEscrow,
                escrow,
                "canceled must have zero escrow",
            );
            found.unless(
                !has_activity,
                Code::CanceledHasActivity,
                "$",
                "canceled must have no activity",
            );
        }
    }
}

fn terminal(state: &BountyState, found: &mut Violations) {
    found.unless(
        state.phase == BountyPhase::Settled || state.settlement_ref.is_none(),
        Code::NonSettledHasSettlement,
        "$.settlement_ref",
        "non-settled state has settlement ref",
    );
    if !matches!(
        state.phase,
        BountyPhase::Settled | BountyPhase::Expired | BountyPhase::Canceled
    ) {
        return;
    }
    found.unless(
        state
            .submissions
            .iter()
            .all(|submission| submission.bond_locked == Amount::ZERO),
        Code::TerminalRetainsBond,
        "$.submissions",
        "terminal state retains submission bond",
    );
    found.unless(
        state
            .challenges
            .iter()
            .all(|challenge| challenge.deposit_locked == Amount::ZERO),
        Code::TerminalRetainsDeposit,
        "$.challenges",
        "terminal state retains challenge deposit",
    );
    found.unless(
        !has_open_challenge(state),
        Code::TerminalHasOpenChallenge,
        "$.challenges",
        "terminal state has open challenge",
    );
}

fn has_open_challenge(state: &BountyState) -> bool {
    state
        .challenges
        .iter()
        .any(|challenge| challenge.status == ChallengeStatus::Open)
}
