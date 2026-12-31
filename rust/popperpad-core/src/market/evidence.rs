//! What verifiers sign, and whether a signed receipt is for exactly the command that names it.

use super::encoding::{canonical_bytes, framed};
use super::transition::require;
use super::{
    market_policy_hash, market_state_hash, BountyState, ChallengeState, ChallengeVerdict,
    MarketAction, MarketCommand, MarketPolicy, RejectionCode, ResolveChallenge, SubmissionState,
    SubmissionVerdict, VerifySubmission,
};
use crate::codec::sha256_bytes;
use crate::json::Json;
use crate::object;
use crate::result::Reject;
use crate::verifier::{ed25519_verifier_ref, verify_ed25519_signature};
use std::collections::BTreeMap;

/// The exact bounty, rules and moment that a statement is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementScope {
    pub pre_state_hash: String,
    pub policy_hash: String,
    pub bounty_id: String,
    pub claim_ref: String,
    pub context_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmissionVerifierStatement {
    pub scope: StatementScope,
    pub submission_id: String,
    pub recipe_ref: String,
    pub evidence_refs: Vec<String>,
    pub artifact_refs: Vec<String>,
    pub outcome: SubmissionVerdict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChallengeVerifierStatement {
    pub scope: StatementScope,
    pub challenge_id: String,
    pub submission_id: String,
    pub finding_kind: String,
    pub evidence_refs: Vec<String>,
    pub outcome: ChallengeVerdict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifierStatement {
    Submission(SubmissionVerifierStatement),
    Challenge(ChallengeVerifierStatement),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifierReceipt {
    pub statement: VerifierStatement,
    pub public_key: Vec<u8>,
    pub signature: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MarketEvidence {
    pub verifier_receipts: Vec<VerifierReceipt>,
}

impl StatementScope {
    #[must_use]
    pub fn current(state: &BountyState, policy: &MarketPolicy) -> Self {
        Self {
            pre_state_hash: market_state_hash(state),
            policy_hash: market_policy_hash(policy),
            bounty_id: state.terms.bounty_id.clone(),
            claim_ref: state.terms.claim_ref.clone(),
            context_ref: state.terms.context_ref.clone(),
        }
    }
}

/// What a verifier has to sign before the command can record its verdict on the submission.
#[must_use]
pub fn submission_verifier_statement(
    state: &BountyState,
    command: &VerifySubmission,
    policy: &MarketPolicy,
    submission: &SubmissionState,
) -> SubmissionVerifierStatement {
    SubmissionVerifierStatement {
        scope: StatementScope::current(state, policy),
        submission_id: submission.submission_id.clone(),
        recipe_ref: submission.recipe_ref.clone(),
        evidence_refs: submission.evidence_refs.clone(),
        artifact_refs: submission.artifact_refs.clone(),
        outcome: command.outcome(),
    }
}

/// What a verifier has to sign before the command can record its verdict on the challenge.
#[must_use]
pub fn challenge_verifier_statement(
    state: &BountyState,
    command: &ResolveChallenge,
    policy: &MarketPolicy,
    challenge: &ChallengeState,
) -> ChallengeVerifierStatement {
    ChallengeVerifierStatement {
        scope: StatementScope::current(state, policy),
        challenge_id: challenge.challenge_id.clone(),
        submission_id: challenge.submission_id.clone(),
        finding_kind: challenge.finding_kind.clone(),
        evidence_refs: challenge.evidence_refs.clone(),
        outcome: command.outcome(),
    }
}

#[must_use]
pub fn verifier_statement_json(statement: &VerifierStatement) -> Json {
    match statement {
        VerifierStatement::Submission(statement) => object! {
            "schema" => "popperpad/market-verifier-statement/submission/v1",
            "pre_state_hash" => &statement.scope.pre_state_hash,
            "policy_hash" => &statement.scope.policy_hash,
            "bounty_id" => &statement.scope.bounty_id,
            "claim_ref" => &statement.scope.claim_ref,
            "context_ref" => statement.scope.context_ref.as_ref(),
            "submission_id" => &statement.submission_id,
            "recipe_ref" => &statement.recipe_ref,
            "evidence_refs" => statement.evidence_refs.clone(),
            "artifact_refs" => statement.artifact_refs.clone(),
            "outcome" => statement.outcome,
        },
        VerifierStatement::Challenge(statement) => object! {
            "schema" => "popperpad/market-verifier-statement/challenge/v1",
            "pre_state_hash" => &statement.scope.pre_state_hash,
            "policy_hash" => &statement.scope.policy_hash,
            "bounty_id" => &statement.scope.bounty_id,
            "claim_ref" => &statement.scope.claim_ref,
            "context_ref" => statement.scope.context_ref.as_ref(),
            "challenge_id" => &statement.challenge_id,
            "submission_id" => &statement.submission_id,
            "finding_kind" => &statement.finding_kind,
            "evidence_refs" => statement.evidence_refs.clone(),
            "outcome" => statement.outcome,
        },
    }
}

/// The exact bytes a verifier signs.
#[must_use]
pub fn verifier_statement_signing_bytes(statement: &VerifierStatement) -> Vec<u8> {
    framed(
        "market-verifier-statement/v1",
        &verifier_statement_json(statement),
    )
}

#[must_use]
pub fn verifier_receipt_json(receipt: &VerifierReceipt) -> Json {
    object! {
        "schema" => "popperpad/market-verifier-receipt/v1",
        "algorithm" => "ed25519",
        "public_key_hex" => hex::encode(&receipt.public_key),
        "signature_hex" => hex::encode(&receipt.signature),
        "statement" => verifier_statement_json(&receipt.statement),
    }
}

#[must_use]
pub fn verifier_receipt_ref(receipt: &VerifierReceipt) -> String {
    sha256_bytes(&canonical_bytes(&verifier_receipt_json(receipt)))
}

/// The receipts by their refs, once every signature holds and no receipt is repeated.
pub(super) fn authenticated(
    evidence: &MarketEvidence,
) -> Result<BTreeMap<String, &VerifierReceipt>, Reject> {
    let receipts = &evidence.verifier_receipts;
    require(
        receipts.iter().all(is_authentic),
        RejectionCode::InvalidEvidence,
        "evidence",
        "invalid Ed25519 signature",
    )?;
    let by_ref: BTreeMap<_, _> = receipts
        .iter()
        .map(|receipt| (verifier_receipt_ref(receipt), receipt))
        .collect();
    require(
        by_ref.len() == receipts.len(),
        RejectionCode::InvalidEvidence,
        "evidence",
        "verifier receipt refs must be unique",
    )?;
    Ok(by_ref)
}

fn is_authentic(receipt: &VerifierReceipt) -> bool {
    verify_ed25519_signature(
        &receipt.public_key,
        &receipt.signature,
        &verifier_statement_signing_bytes(&receipt.statement),
    )
}

/// Whether the evidence has the receipt that a verdict names. If it has, the receipt must be for exactly this state,
/// policy, command and key.
pub(super) fn has_bound_receipt(
    state: &BountyState,
    command: &MarketCommand,
    policy: &MarketPolicy,
    receipts: &BTreeMap<String, &VerifierReceipt>,
) -> Result<bool, Reject> {
    match &command.action {
        MarketAction::VerifySubmission(action) => {
            let receipt = receipts.get(&action.verifier_receipt_ref);
            receipt.map(|receipt| check_submission_receipt(state, action, policy, receipt))
        }
        MarketAction::ResolveChallenge(action) => {
            let receipt = receipts.get(&action.verifier_receipt_ref);
            receipt.map(|receipt| check_challenge_receipt(state, action, policy, receipt))
        }
        _ => None,
    }
    .transpose()
    .map(|bound| bound.is_some())
}

fn check_submission_receipt(
    state: &BountyState,
    action: &VerifySubmission,
    policy: &MarketPolicy,
    receipt: &VerifierReceipt,
) -> Result<(), Reject> {
    let VerifierStatement::Submission(statement) = &receipt.statement else {
        return check_statement(false, "wrong statement kind");
    };
    check_statement(
        statement.scope == StatementScope::current(state, policy)
            && statement.submission_id == action.submission_id
            && statement.outcome == action.outcome(),
        NOT_CURRENT,
    )?;
    let submission = state.submission(&action.submission_id);
    check_statement(
        submission.is_none_or(|submission| {
            statement.recipe_ref == submission.recipe_ref
                && statement.evidence_refs == submission.evidence_refs
                && statement.artifact_refs == submission.artifact_refs
        }),
        "statement is not bound to the exact submission",
    )?;
    check_signer(receipt, &action.verifier_ref)?;
    submission.map_or(Ok(()), |submission| {
        check_signer(receipt, &submission.verifier_ref)
    })
}

fn check_challenge_receipt(
    state: &BountyState,
    action: &ResolveChallenge,
    policy: &MarketPolicy,
    receipt: &VerifierReceipt,
) -> Result<(), Reject> {
    let VerifierStatement::Challenge(statement) = &receipt.statement else {
        return check_statement(false, "wrong statement kind");
    };
    check_statement(
        statement.scope == StatementScope::current(state, policy)
            && statement.challenge_id == action.challenge_id
            && statement.outcome == action.outcome(),
        NOT_CURRENT,
    )?;
    check_statement(
        state
            .challenge(&action.challenge_id)
            .is_none_or(|challenge| {
                statement.submission_id == challenge.submission_id
                    && statement.finding_kind == challenge.finding_kind
                    && statement.evidence_refs == challenge.evidence_refs
            }),
        "statement is not bound to the exact challenge",
    )?;
    check_signer(receipt, &action.verifier_ref)
}

const NOT_CURRENT: &str =
    "statement is not bound to the current state, policy, command, and outcome";

fn check_statement(holds: bool, problem: &str) -> Result<(), Reject> {
    require(
        holds,
        RejectionCode::InvalidEvidence,
        "verifier_receipt",
        problem,
    )
}

fn check_signer(receipt: &VerifierReceipt, verifier_ref: &str) -> Result<(), Reject> {
    require(
        ed25519_verifier_ref(&receipt.public_key).is_ok_and(|signer| signer == verifier_ref),
        RejectionCode::InvalidEvidence,
        "verifier_ref",
        "signing key does not match command",
    )
}
