//! The canonical values that hashes commit to.

use super::{BountyState, BountyTerms, ChallengeState, MarketPolicy, SubmissionState};
use crate::codec::{canonical_json_bytes, domain_frame, sha256_bytes};
use crate::json::Json;
use crate::object;

#[must_use]
pub fn market_state_hash(state: &BountyState) -> String {
    commitment("market-state/v1", &market_state_json(state))
}

#[must_use]
pub fn market_policy_hash(policy: &MarketPolicy) -> String {
    commitment(
        "market-policy/v1",
        &object! {
            "version" => &policy.version,
            "minimum_bounty_atoms" => policy.minimum_bounty,
            "minimum_submission_bond_atoms" => policy.minimum_submission_bond,
            "minimum_challenge_deposit_atoms" => policy.minimum_challenge_deposit,
            "slashable_findings" => policy.slashable_findings.iter().collect::<Vec<_>>(),
            "treasury_ref" => &policy.treasury_ref,
            "challenge_resolution_seconds" => policy.challenge_resolution_seconds,
        },
    )
}

/// The value that [`market_state_hash`] commits to. It holds every field of the state.
#[must_use]
pub fn market_state_json(state: &BountyState) -> Json {
    object! {
        "terms" => terms_json(&state.terms),
        "phase" => state.phase,
        "escrow_locked_atoms" => state.escrow_locked,
        "submissions" => state.submissions.iter().map(submission_json).collect::<Vec<_>>(),
        "challenges" => state.challenges.iter().map(challenge_json).collect::<Vec<_>>(),
        "payable_submission_ids" => state.payable_submission_ids.clone(),
        "settlement_ref" => state.settlement_ref.as_ref(),
        "processed_command_ids" => state.processed_command_ids.iter().collect::<Vec<_>>(),
    }
}

/// The bytes of a value that a market commits to. Such a value has no floats.
pub(super) fn canonical_bytes(value: &Json) -> Vec<u8> {
    canonical_json_bytes(value).expect("only a float has no canonical form")
}

/// The bytes of a value without floats under one of the market's domains.
pub(crate) fn framed(domain: &str, value: &Json) -> Vec<u8> {
    domain_frame(domain, &canonical_bytes(value)).expect("a short domain without NUL")
}

pub(super) fn commitment(domain: &str, value: &Json) -> String {
    sha256_bytes(&framed(domain, value))
}

fn terms_json(terms: &BountyTerms) -> Json {
    object! {
        "bounty_id" => &terms.bounty_id,
        "sponsor_ref" => &terms.sponsor_ref,
        "claim_ref" => &terms.claim_ref,
        "context_ref" => terms.context_ref.as_ref(),
        "reward_atoms" => terms.reward,
        "minimum_submission_bond_atoms" => terms.minimum_submission_bond,
        "deadline_epoch_s" => terms.deadline_epoch_s,
        "challenge_window_seconds" => terms.challenge_window_seconds,
        "accepted_recipe_refs" => terms.accepted_recipe_refs.iter().collect::<Vec<_>>(),
        "accepted_verifier_refs" => terms.accepted_verifier_refs.iter().collect::<Vec<_>>(),
    }
}

fn submission_json(submission: &SubmissionState) -> Json {
    object! {
        "submission_id" => &submission.submission_id,
        "submitter_ref" => &submission.submitter_ref,
        "recipe_ref" => &submission.recipe_ref,
        "verifier_ref" => &submission.verifier_ref,
        "evidence_refs" => submission.evidence_refs.clone(),
        "artifact_refs" => submission.artifact_refs.clone(),
        "submitted_at" => submission.submitted_at,
        "status" => submission.status,
        "bond_locked_atoms" => submission.bond_locked,
        "verifier_receipt_ref" => submission.verifier_receipt_ref.as_ref(),
    }
}

fn challenge_json(challenge: &ChallengeState) -> Json {
    object! {
        "challenge_id" => &challenge.challenge_id,
        "submission_id" => &challenge.submission_id,
        "challenger_ref" => &challenge.challenger_ref,
        "finding_kind" => &challenge.finding_kind,
        "evidence_refs" => challenge.evidence_refs.clone(),
        "opened_at" => challenge.opened_at,
        "status" => challenge.status,
        "deposit_locked_atoms" => challenge.deposit_locked,
        "verifier_receipt_ref" => challenge.verifier_receipt_ref.as_ref(),
    }
}
