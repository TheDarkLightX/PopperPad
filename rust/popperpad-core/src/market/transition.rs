use super::encoding::commitment;
use super::evidence::{authenticated, has_bound_receipt};
use super::{
    are_refs, is_id, market_state_hash, BountyPhase, BountyState, CancelBounty, ChallengeState,
    ChallengeStatus, MarketAction, MarketCommand, MarketEffect, MarketEvidence, MarketPolicy,
    OpenBounty, OpenChallenge, RejectionCode as Code, ResolveChallenge, SettleBounty,
    SubmissionState, SubmissionStatus, SubmitCandidate, TransitionReceipt, VerifySubmission,
};
use crate::json::Json;
use crate::market_invariants::market_state_violations;
use crate::refs::is_ref;
use crate::result::{Committed, Decision, Reject};
use crate::values::Amount;
use num_bigint::BigUint;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;

pub type MarketDecision = Decision<BountyState, MarketEffect, TransitionReceipt>;

/// Apply one command to a bounty. The checks run in a fixed order, and the first that fails is the answer.
pub fn apply_market_command(
    state: &BountyState,
    command: &MarketCommand,
    policy: &MarketPolicy,
    evidence: &MarketEvidence,
) -> MarketDecision {
    if let Some(violation) = market_state_violations(state).first() {
        return Err(reject(Code::InvalidState, "state", violation.render()));
    }
    require(
        !policy.slashable_findings.contains(""),
        Code::InvalidPolicy,
        "policy",
        "slashable_findings must be a non-empty frozenset of strings",
    )?;
    check_form(command)?;
    let receipts = authenticated(evidence)?;
    let has_receipt = has_bound_receipt(state, command, policy, &receipts)?;
    require(
        !state.processed_command_ids.contains(&command.command_id),
        Code::DuplicateCommand,
        "command_id",
        &command.command_id,
    )?;

    let transition = Transition {
        state,
        command,
        policy,
    };
    match &command.action {
        MarketAction::OpenBounty(action) => transition.open_bounty(action),
        MarketAction::SubmitCandidate(action) => transition.submit_candidate(action),
        MarketAction::VerifySubmission(action) => transition.verify_submission(action, has_receipt),
        MarketAction::OpenChallenge(action) => transition.open_challenge(action),
        MarketAction::ResolveChallenge(action) => transition.resolve_challenge(action, has_receipt),
        MarketAction::AdvanceBounty => transition.advance_bounty(),
        MarketAction::SettleBounty(action) => transition.settle_bounty(action),
        MarketAction::CancelBounty(action) => transition.cancel_bounty(action),
    }
}

pub(crate) fn reject(code: Code, field: &str, reason: impl Display) -> Reject {
    Reject::new(code.as_str())
        .with("field", field)
        .with("reason", reason.to_string())
}

pub(super) fn require(
    holds: bool,
    code: Code,
    field: &str,
    reason: impl Display,
) -> Result<(), Reject> {
    if holds {
        Ok(())
    } else {
        Err(reject(code, field, reason))
    }
}

/// The checks that come before the evidence is read.
fn check_form(command: &MarketCommand) -> Result<(), Reject> {
    let invalid = "invalid field type";
    require(
        is_id(&command.command_id),
        Code::InvalidCommand,
        "command_id",
        &command.command_id,
    )?;
    match &command.action {
        MarketAction::SubmitCandidate(action) => require(
            are_refs(&action.evidence_refs) && are_refs(&action.artifact_refs),
            Code::InvalidCommand,
            "submit_candidate",
            invalid,
        ),
        MarketAction::OpenChallenge(action) => require(
            are_refs(&action.evidence_refs),
            Code::InvalidCommand,
            "open_challenge",
            invalid,
        ),
        _ => Ok(()),
    }
}

/// A command that is about to change a valid state.
struct Transition<'a> {
    state: &'a BountyState,
    command: &'a MarketCommand,
    policy: &'a MarketPolicy,
}

impl Transition<'_> {
    fn open_bounty(&self, action: &OpenBounty) -> MarketDecision {
        let terms = &self.state.terms;
        self.require_phase(BountyPhase::Draft)?;
        require(
            self.command.now_epoch_s < terms.deadline_epoch_s,
            Code::TimeWindow,
            "deadline",
            "bounty must open before deadline",
        )?;
        self.require_sponsor(&action.sponsor_ref)?;
        let required = terms.reward.max(self.policy.minimum_bounty);
        require(
            action.funded == required,
            Code::InsufficientAmount,
            "funded",
            format_args!("must equal {} atoms", required.atoms()),
        )?;

        let mut next = self.next_state();
        next.phase = BountyPhase::Open;
        next.escrow_locked = action.funded;
        let lock = MarketEffect::new(
            "lock_escrow",
            &action.sponsor_ref,
            action.funded,
            &terms.bounty_id,
        );
        Ok(self.commit(next, "bounty_opened", vec![lock]))
    }

    fn submit_candidate(&self, action: &SubmitCandidate) -> MarketDecision {
        let terms = &self.state.terms;
        require(
            is_id(&action.submission_id) && !action.submitter_ref.is_empty(),
            Code::InvalidCommand,
            "submission",
            &action.submission_id,
        )?;
        require(
            is_ref(&action.recipe_ref) && is_ref(&action.verifier_ref),
            Code::InvalidCommand,
            "recipe_or_verifier_ref",
            "invalid ref",
        )?;
        self.require_phase(BountyPhase::Open)?;
        require(
            self.command.now_epoch_s <= terms.deadline_epoch_s,
            Code::TimeWindow,
            "deadline",
            "submission arrived after deadline",
        )?;
        require(
            self.state.submission(&action.submission_id).is_none(),
            Code::DuplicateEntity,
            "submission_id",
            &action.submission_id,
        )?;
        require(
            terms.accepted_recipe_refs.contains(&action.recipe_ref),
            Code::PolicyMismatch,
            "recipe_ref",
            &action.recipe_ref,
        )?;
        self.require_accepted_verifier(&action.verifier_ref)?;
        require_evidence(&action.evidence_refs)?;
        let required = terms
            .minimum_submission_bond
            .max(self.policy.minimum_submission_bond);
        require_at_least(required, action.bond, "bond")?;

        let mut next = self.next_state();
        next.submissions.push(SubmissionState {
            submission_id: action.submission_id.clone(),
            submitter_ref: action.submitter_ref.clone(),
            recipe_ref: action.recipe_ref.clone(),
            verifier_ref: action.verifier_ref.clone(),
            evidence_refs: action.evidence_refs.clone(),
            artifact_refs: action.artifact_refs.clone(),
            submitted_at: self.command.now_epoch_s,
            status: SubmissionStatus::Pending,
            bond_locked: action.bond,
            verifier_receipt_ref: None,
        });
        let lock = MarketEffect::new(
            "lock_submission_bond",
            &action.submitter_ref,
            action.bond,
            &action.submission_id,
        );
        Ok(self.commit(next, "candidate_submitted", vec![lock]))
    }

    fn verify_submission(&self, action: &VerifySubmission, has_receipt: bool) -> MarketDecision {
        require(
            is_id(&action.submission_id) && is_ref(&action.verifier_ref),
            Code::InvalidCommand,
            "submission_or_verifier",
            "invalid",
        )?;
        require_receipt_ref(&action.verifier_receipt_ref)?;
        self.require_phase(BountyPhase::Open)?;
        self.require_challenge_window("verification arrived too late")?;
        let at = self.submission_index(&action.submission_id)?;
        let submission = &self.state.submissions[at];
        require(
            submission.status == SubmissionStatus::Pending,
            Code::PolicyMismatch,
            "submission_status",
            submission.status.as_str(),
        )?;
        require(
            action.verifier_ref == submission.verifier_ref,
            Code::PolicyMismatch,
            "verifier_ref",
            &action.verifier_ref,
        )?;
        require_receipt(has_receipt, &action.verifier_receipt_ref)?;
        self.require_accepted_verifier(&action.verifier_ref)?;

        let mut next = self.next_state();
        let judged = &mut next.submissions[at];
        judged.verifier_receipt_ref = Some(action.verifier_receipt_ref.clone());
        if action.accepted {
            judged.status = SubmissionStatus::Verified;
            return Ok(self.commit(next, "submission_verified", Vec::new()));
        }
        judged.status = SubmissionStatus::Rejected;
        judged.bond_locked = Amount::ZERO;
        let refund = refund_bond(submission, "honest_verifier_rejection");
        Ok(self.commit_failure(
            next,
            "submission_rejected",
            "VERIFIER_REJECTED",
            vec![refund],
        ))
    }

    fn open_challenge(&self, action: &OpenChallenge) -> MarketDecision {
        require(
            is_id(&action.challenge_id) && is_id(&action.submission_id),
            Code::InvalidCommand,
            "challenge_or_submission_id",
            "invalid",
        )?;
        require(
            !action.challenger_ref.is_empty() && !action.finding_kind.is_empty(),
            Code::InvalidCommand,
            "challenger_or_finding",
            "must be non-empty",
        )?;
        self.require_phase(BountyPhase::Open)?;
        self.require_challenge_window("challenge arrived too late")?;
        require(
            self.state.challenge(&action.challenge_id).is_none(),
            Code::DuplicateEntity,
            "challenge_id",
            &action.challenge_id,
        )?;
        let submission = &self.state.submissions[self.submission_index(&action.submission_id)?];
        require(
            submission.status == SubmissionStatus::Verified,
            Code::PolicyMismatch,
            "submission_status",
            submission.status.as_str(),
        )?;
        require(
            !self.state.challenges.iter().any(|challenge| {
                challenge.submission_id == action.submission_id
                    && challenge.status == ChallengeStatus::Open
            }),
            Code::PolicyMismatch,
            "submission_id",
            "already has an open challenge",
        )?;
        require(
            self.policy
                .slashable_findings
                .contains(&action.finding_kind),
            Code::PolicyMismatch,
            "finding_kind",
            &action.finding_kind,
        )?;
        require_evidence(&action.evidence_refs)?;
        // An open challenge always holds a deposit, even under a policy that asks for none.
        let required = self.policy.minimum_challenge_deposit.max(Amount::new(1));
        require_at_least(required, action.deposit, "deposit")?;

        let mut next = self.next_state();
        next.challenges.push(ChallengeState {
            challenge_id: action.challenge_id.clone(),
            submission_id: action.submission_id.clone(),
            challenger_ref: action.challenger_ref.clone(),
            finding_kind: action.finding_kind.clone(),
            evidence_refs: action.evidence_refs.clone(),
            opened_at: self.command.now_epoch_s,
            status: ChallengeStatus::Open,
            deposit_locked: action.deposit,
            verifier_receipt_ref: None,
        });
        let lock = MarketEffect::new(
            "lock_challenge_deposit",
            &action.challenger_ref,
            action.deposit,
            &action.challenge_id,
        );
        Ok(self.commit(next, "challenge_opened", vec![lock]))
    }

    fn resolve_challenge(&self, action: &ResolveChallenge, has_receipt: bool) -> MarketDecision {
        require(
            is_id(&action.challenge_id) && is_ref(&action.verifier_ref),
            Code::InvalidCommand,
            "challenge_or_verifier",
            "invalid",
        )?;
        require_receipt_ref(&action.verifier_receipt_ref)?;
        self.require_phase(BountyPhase::Open)?;
        let at = self.challenge_index(&action.challenge_id)?;
        let challenge = &self.state.challenges[at];
        require(
            challenge.status == ChallengeStatus::Open,
            Code::PolicyMismatch,
            "challenge_status",
            challenge.status.as_str(),
        )?;
        // The challenge window limits filing. A challenge that was filed in time can still be decided after it.
        require(
            u128::from(self.command.now_epoch_s) <= self.resolution_deadline(challenge),
            Code::TimeWindow,
            "resolution_deadline",
            "challenge adjudication timed out",
        )?;
        self.require_accepted_verifier(&action.verifier_ref)?;
        let subject = self.submission_index(&challenge.submission_id)?;
        require_receipt(has_receipt, &action.verifier_receipt_ref)?;

        let mut next = self.next_state();
        let resolved = &mut next.challenges[at];
        resolved.deposit_locked = Amount::ZERO;
        resolved.verifier_receipt_ref = Some(action.verifier_receipt_ref.clone());
        if !action.upheld {
            resolved.status = ChallengeStatus::Rejected;
            let slash = self.slash_deposit(challenge);
            return Ok(self.commit_failure(
                next,
                "challenge_rejected",
                "CHALLENGE_REJECTED",
                vec![slash],
            ));
        }
        resolved.status = ChallengeStatus::Upheld;
        let slashed = &mut next.submissions[subject];
        slashed.status = SubmissionStatus::Rejected;
        slashed.bond_locked = Amount::ZERO;
        let submission = &self.state.submissions[subject];
        let effects = vec![
            MarketEffect::new(
                "refund_challenge_deposit",
                &challenge.challenger_ref,
                challenge.deposit_locked,
                &challenge.challenge_id,
            ),
            MarketEffect::new(
                "slash_submission_bond",
                &self.policy.treasury_ref,
                submission.bond_locked,
                &submission.submission_id,
            )
            .with("finding_kind", &challenge.finding_kind),
        ];
        Ok(self.commit(next, "challenge_upheld", effects))
    }

    fn advance_bounty(&self) -> MarketDecision {
        self.require_phase(BountyPhase::Open)?;
        let now = u128::from(self.command.now_epoch_s);
        require(
            now > self.challenge_deadline(),
            Code::TimeWindow,
            "challenge_deadline",
            "window is still open",
        )?;
        require(
            !self.state.challenges.iter().any(|challenge| {
                challenge.status == ChallengeStatus::Open
                    && now <= self.resolution_deadline(challenge)
            }),
            Code::PolicyMismatch,
            "challenges",
            "challenge adjudication is still open",
        )?;

        let mut next = self.next_state();
        let mut effects = Vec::new();
        for challenge in &mut next.challenges {
            if challenge.status == ChallengeStatus::Open {
                effects.push(
                    self.slash_deposit(challenge)
                        .with("reason", "resolution_timeout"),
                );
                challenge.status = ChallengeStatus::Rejected;
                challenge.deposit_locked = Amount::ZERO;
            }
        }
        next.payable_submission_ids = self.eligible_submission_ids();
        if !next.payable_submission_ids.is_empty() {
            next.phase = BountyPhase::Payable;
            return Ok(self.commit(next, "bounty_payable", effects));
        }

        effects.push(self.refund_escrow("no_payable_submission"));
        next.phase = BountyPhase::Expired;
        next.escrow_locked = Amount::ZERO;
        release_bonds(&mut next, &mut effects, "bounty_expired");
        Ok(self.commit_failure(next, "bounty_expired", "NO_PAYABLE_SUBMISSION", effects))
    }

    fn settle_bounty(&self, action: &SettleBounty) -> MarketDecision {
        require(
            !action.settlement_ref.is_empty(),
            Code::InvalidCommand,
            "settlement_ref",
            "must be non-empty",
        )?;
        require(
            action
                .payouts
                .iter()
                .all(|payout| is_id(&payout.submission_id) && !payout.recipient_ref.is_empty()),
            Code::InvalidCommand,
            "payout",
            "invalid recipient or submission",
        )?;
        self.require_phase(BountyPhase::Payable)?;
        require(
            !action.payouts.is_empty(),
            Code::MissingEvidence,
            "payouts",
            "must be non-empty",
        )?;
        self.check_payouts(action)?;

        let mut next = self.next_state();
        let mut effects: Vec<_> = action
            .payouts
            .iter()
            .map(|payout| {
                MarketEffect::new(
                    "payout",
                    &payout.recipient_ref,
                    payout.amount,
                    &payout.submission_id,
                )
            })
            .collect();
        next.phase = BountyPhase::Settled;
        next.escrow_locked = Amount::ZERO;
        next.settlement_ref = Some(action.settlement_ref.clone());
        release_bonds(&mut next, &mut effects, "settlement_complete");
        Ok(self.commit(next, "bounty_settled", effects))
    }

    /// Each payout goes to the author of another payable submission, and together they are the whole escrow.
    fn check_payouts(&self, action: &SettleBounty) -> Result<(), Reject> {
        let payable: BTreeSet<_> = self.state.payable_submission_ids.iter().collect();
        let mut submitters: BTreeMap<_, _> = self
            .state
            .submissions
            .iter()
            .filter(|submission| payable.contains(&submission.submission_id))
            .map(|submission| (&submission.submission_id, &submission.submitter_ref))
            .collect();
        let mut total = BigUint::ZERO;
        for payout in &action.payouts {
            let id = &payout.submission_id;
            require(
                payable.contains(id),
                Code::UnknownEntity,
                "submission_id",
                id,
            )?;
            let submitter = submitters
                .remove(id)
                .ok_or_else(|| reject(Code::DuplicateEntity, "submission_id", id))?;
            require(
                payout.recipient_ref == *submitter,
                Code::PolicyMismatch,
                "recipient_ref",
                &payout.recipient_ref,
            )?;
            total += payout.amount.atoms();
        }
        let escrow = self.state.escrow_locked.atoms();
        require(
            total == BigUint::from(escrow),
            Code::ConservationFailure,
            "payouts",
            format_args!("sum {total} != escrow {escrow}"),
        )
    }

    fn cancel_bounty(&self, action: &CancelBounty) -> MarketDecision {
        self.require_phase(BountyPhase::Open)?;
        require(
            self.command.now_epoch_s < self.state.terms.deadline_epoch_s,
            Code::TimeWindow,
            "deadline",
            "cannot cancel at or after deadline",
        )?;
        require(
            self.state.submissions.is_empty() && self.state.challenges.is_empty(),
            Code::PolicyMismatch,
            "market_activity",
            "cannot cancel after activity",
        )?;
        self.require_sponsor(&action.sponsor_ref)?;

        let mut next = self.next_state();
        next.phase = BountyPhase::Canceled;
        next.escrow_locked = Amount::ZERO;
        let refund = self.refund_escrow("sponsor_cancel_before_activity");
        Ok(self.commit(next, "bounty_canceled", vec![refund]))
    }

    fn require_phase(&self, phase: BountyPhase) -> Result<(), Reject> {
        require(
            self.state.phase == phase,
            Code::WrongPhase,
            "phase",
            self.state.phase.as_str(),
        )
    }

    fn require_sponsor(&self, sponsor_ref: &str) -> Result<(), Reject> {
        require(
            sponsor_ref == self.state.terms.sponsor_ref,
            Code::PolicyMismatch,
            "sponsor_ref",
            sponsor_ref,
        )
    }

    fn require_accepted_verifier(&self, verifier_ref: &str) -> Result<(), Reject> {
        require(
            self.state
                .terms
                .accepted_verifier_refs
                .contains(verifier_ref),
            Code::PolicyMismatch,
            "verifier_ref",
            verifier_ref,
        )
    }

    fn require_challenge_window(&self, late: &str) -> Result<(), Reject> {
        require(
            u128::from(self.command.now_epoch_s) <= self.challenge_deadline(),
            Code::TimeWindow,
            "challenge_deadline",
            late,
        )
    }

    fn submission_index(&self, submission_id: &str) -> Result<usize, Reject> {
        self.state
            .submissions
            .iter()
            .position(|submission| submission.submission_id == submission_id)
            .ok_or_else(|| reject(Code::UnknownEntity, "submission_id", submission_id))
    }

    fn challenge_index(&self, challenge_id: &str) -> Result<usize, Reject> {
        self.state
            .challenges
            .iter()
            .position(|challenge| challenge.challenge_id == challenge_id)
            .ok_or_else(|| reject(Code::UnknownEntity, "challenge_id", challenge_id))
    }

    /// Two times can add up to more than a time.
    fn challenge_deadline(&self) -> u128 {
        let terms = &self.state.terms;
        u128::from(terms.deadline_epoch_s) + u128::from(terms.challenge_window_seconds)
    }

    fn resolution_deadline(&self, challenge: &ChallengeState) -> u128 {
        let decided_by =
            u128::from(challenge.opened_at) + u128::from(self.policy.challenge_resolution_seconds);
        decided_by.max(self.challenge_deadline())
    }

    /// The verified submissions, the earliest first.
    fn eligible_submission_ids(&self) -> Vec<String> {
        let mut verified: Vec<_> = self
            .state
            .submissions
            .iter()
            .filter(|submission| submission.status == SubmissionStatus::Verified)
            .map(|submission| (submission.submitted_at, &submission.submission_id))
            .collect();
        verified.sort_unstable();
        verified.into_iter().map(|(_, id)| id.clone()).collect()
    }

    fn slash_deposit(&self, challenge: &ChallengeState) -> MarketEffect {
        MarketEffect::new(
            "slash_challenge_deposit",
            &self.policy.treasury_ref,
            challenge.deposit_locked,
            &challenge.challenge_id,
        )
        .with("finding_kind", &challenge.finding_kind)
    }

    fn refund_escrow(&self, reason: &str) -> MarketEffect {
        let terms = &self.state.terms;
        MarketEffect::new(
            "refund_escrow",
            &terms.sponsor_ref,
            self.state.escrow_locked,
            &terms.bounty_id,
        )
        .with("reason", reason)
    }

    /// The state with the command remembered, so that it cannot be applied again.
    fn next_state(&self) -> BountyState {
        let mut next = self.state.clone();
        next.processed_command_ids
            .insert(self.command.command_id.clone());
        next
    }

    fn commit(
        &self,
        next_state: BountyState,
        event_kind: &'static str,
        effects: Vec<MarketEffect>,
    ) -> Committed<BountyState, MarketEffect, TransitionReceipt> {
        let plan: Vec<Json> = effects.iter().map(MarketEffect::as_json).collect();
        let receipt = TransitionReceipt {
            version: "popperpad/market-receipt/v1",
            bounty_id: next_state.terms.bounty_id.clone(),
            command_id: self.command.command_id.clone(),
            event_kind,
            occurred_at: self.command.now_epoch_s,
            previous_phase: self.state.phase,
            next_phase: next_state.phase,
            command_hash: commitment("market-command/v1", &self.command.as_json()),
            state_hash: market_state_hash(&next_state),
            effect_plan_hash: commitment("market-effects/v1", &plan.into()),
        };
        Committed {
            next_state,
            effects,
            receipt,
            failure: None,
        }
    }

    fn commit_failure(
        &self,
        next_state: BountyState,
        event_kind: &'static str,
        failure_code: &str,
        effects: Vec<MarketEffect>,
    ) -> Committed<BountyState, MarketEffect, TransitionReceipt> {
        Committed {
            failure: Some(Reject::new(failure_code)),
            ..self.commit(next_state, event_kind, effects)
        }
    }
}

fn require_receipt_ref(receipt_ref: &str) -> Result<(), Reject> {
    require(
        is_ref(receipt_ref),
        Code::InvalidCommand,
        "verifier_receipt_ref",
        receipt_ref,
    )
}

fn require_receipt(has_receipt: bool, receipt_ref: &str) -> Result<(), Reject> {
    require(
        has_receipt,
        Code::MissingEvidence,
        "verifier_receipt_ref",
        receipt_ref,
    )
}

fn require_evidence(refs: &[String]) -> Result<(), Reject> {
    require(
        !refs.is_empty(),
        Code::MissingEvidence,
        "evidence_refs",
        "must be non-empty",
    )
}

fn require_at_least(required: Amount, offered: Amount, field: &str) -> Result<(), Reject> {
    require(
        offered >= required,
        Code::InsufficientAmount,
        field,
        format_args!("minimum is {} atoms", required.atoms()),
    )
}

fn refund_bond(submission: &SubmissionState, reason: &str) -> MarketEffect {
    MarketEffect::new(
        "refund_submission_bond",
        &submission.submitter_ref,
        submission.bond_locked,
        &submission.submission_id,
    )
    .with("reason", reason)
}

/// Gives back every bond that is still locked.
fn release_bonds(state: &mut BountyState, effects: &mut Vec<MarketEffect>, reason: &str) {
    for submission in &mut state.submissions {
        if submission.bond_locked > Amount::ZERO {
            effects.push(refund_bond(submission, reason));
            submission.bond_locked = Amount::ZERO;
        }
    }
}
