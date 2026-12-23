use super::fields::Fields;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::market::{reject, BountyTerms, MarketPolicy, PolicyFields, RejectionCode, TermsFields};
use crate::market_invariants::{MarketStateViolation, MarketStateViolationCode as Code};
use crate::result::Reject;
use crate::values::Amount;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive};
use std::collections::BTreeSet;

/// The part of a profile that is about the market: the terms and rules of one bounty, and the concrete values that
/// stand for what an abstract state does not name.
///
/// The reference takes any integer for a time and any value for a command id here, and leaves it to the market to
/// refuse them. The market's types cannot hold such values, so the profile keeps the refusal in their place.
#[derive(Debug, Clone, PartialEq)]
pub struct SingleSlotMarketProfileData {
    /// The terms, or what is wrong with every state under them.
    pub(super) terms: Result<BountyTerms, Vec<MarketStateViolation>>,
    pub(super) policy: Result<MarketPolicy, Reject>,
    pub(super) submission_id: String,
    pub(super) challenge_id: String,
    pub(super) command_ids: Map,
    pub(super) sponsor_ref: String,
    pub(super) submitter_ref: String,
    pub(super) challenger_ref: String,
    pub(super) recipe_ref: String,
    pub(super) verifier_ref: String,
    pub(super) evidence_refs: Vec<String>,
    pub(super) artifact_refs: Vec<String>,
    pub(super) verifier_receipt_ref: String,
    pub(super) challenge_evidence_refs: Vec<String>,
    pub(super) challenge_receipt_ref: String,
    pub(super) settlement_ref: String,
    pub(super) time_representatives: Map,
    pub(super) reward_atoms: BigInt,
    pub(super) bond_atoms: BigInt,
    pub(super) deposit_atoms: BigInt,
}

impl SingleSlotMarketProfileData {
    #[must_use]
    pub fn verifier_ref(&self) -> &str {
        &self.verifier_ref
    }

    #[must_use]
    pub const fn time_representatives(&self) -> &Map {
        &self.time_representatives
    }
}

/// Reads the `semantic_profile` of a [`DataAdapterProfile`](crate::adapter_protocol::DataAdapterProfile).
pub fn parse_market_profile(semantic: &Map) -> Result<SingleSlotMarketProfileData> {
    let semantic = Fields(semantic);
    let terms = parse_terms(semantic.object("bounty_terms")?)?;
    let policy = parse_policy(semantic.object("market_policy")?)?;
    let identities = semantic.object("identities")?;
    let time_representatives = semantic.object("time_representatives")?.0;
    if has_equal_values(time_representatives) {
        return Err(Error::value(
            "time_representatives must be distinct, so a time names one class",
        ));
    }
    let command_ids = semantic.object("command_ids")?.0;
    let bounds = semantic.object("bounds")?;
    Ok(SingleSlotMarketProfileData {
        terms,
        policy,
        submission_id: identities.text("submission_id")?,
        challenge_id: identities.text("challenge_id")?,
        command_ids: command_ids.clone(),
        sponsor_ref: identities.text("sponsor_ref")?,
        submitter_ref: identities.text("submitter_ref")?,
        challenger_ref: identities.text("challenger_ref")?,
        recipe_ref: identities.reference("recipe_ref")?,
        verifier_ref: identities.reference("verifier_ref")?,
        evidence_refs: identities.references("evidence_refs")?,
        artifact_refs: identities.references("artifact_refs")?,
        verifier_receipt_ref: identities.reference("verifier_receipt_ref")?,
        challenge_evidence_refs: identities.references("challenge_evidence_refs")?,
        challenge_receipt_ref: identities.reference("challenge_receipt_ref")?,
        settlement_ref: identities.text("settlement_ref")?,
        time_representatives: time_representatives.clone(),
        reward_atoms: bounds.integer("reward_atoms")?,
        bond_atoms: bounds.integer("bond_atoms")?,
        deposit_atoms: bounds.integer("deposit_atoms")?,
    })
}

fn has_equal_values(map: &Map) -> bool {
    let values: Vec<&Json> = map.values().collect();
    (values.iter().enumerate())
        .any(|(index, value)| values[..index].iter().any(|other| other.py_eq(value)))
}

fn amount(fields: Fields, name: &str) -> Result<Amount> {
    Amount::from_int(&fields.integer(name)?)
}

fn parse_terms(terms: Fields) -> Result<Result<BountyTerms, Vec<MarketStateViolation>>> {
    let bounty_id = terms.text("bounty_id")?;
    let sponsor_ref = terms.text("sponsor_ref")?;
    let claim_ref = terms.reference("claim_ref")?;
    let context_ref = terms.optional_reference("context_ref")?;
    let reward = amount(terms, "reward_atoms")?;
    let minimum_submission_bond = amount(terms, "minimum_submission_bond_atoms")?;
    let deadline = terms.integer("deadline_epoch_s")?;
    let window = terms.integer("challenge_window_seconds")?;
    let fields = TermsFields {
        bounty_id,
        sponsor_ref,
        claim_ref,
        context_ref,
        reward,
        minimum_submission_bond,
        deadline_epoch_s: deadline.to_u64().unwrap_or_default(),
        challenge_window_seconds: window.to_u64().unwrap_or_default(),
        accepted_recipe_refs: BTreeSet::from_iter(terms.references("accepted_recipe_refs")?),
        accepted_verifier_refs: BTreeSet::from_iter(terms.references("accepted_verifier_refs")?),
    };
    if deadline.is_negative() || window.is_negative() {
        check_before_times(fields)?;
        return Err(Error::value("deadline/window values must be non-negative"));
    }
    let terms = BountyTerms::new(fields)?;
    let violations: Vec<_> = [
        too_late(&deadline, Code::TermsDeadline, "$.terms.deadline_epoch_s"),
        too_late(
            &window,
            Code::TermsChallengeWindow,
            "$.terms.challenge_window_seconds",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(if violations.is_empty() {
        Ok(terms)
    } else {
        Err(violations)
    })
}

/// The checks of [`BountyTerms`] that come before the one of its times. The two sets of refs come after it.
fn check_before_times(fields: TermsFields) -> Result<()> {
    let some_ref = BTreeSet::from([fields.claim_ref.clone()]);
    BountyTerms::new(TermsFields {
        accepted_recipe_refs: some_ref.clone(),
        accepted_verifier_refs: some_ref,
        ..fields
    })
    .map(drop)
}

/// The violation of a time that no market state can hold.
pub(super) fn too_late(
    time: &BigInt,
    code: Code,
    field_path: &str,
) -> Option<MarketStateViolation> {
    time.to_u64().is_none().then(|| MarketStateViolation {
        code,
        field_path: field_path.to_owned(),
        detail: "must be non-negative int".to_owned(),
    })
}

fn parse_policy(policy: Fields) -> Result<Result<MarketPolicy, Reject>> {
    let minimum_bounty = amount(policy, "minimum_bounty_atoms")?;
    let minimum_submission_bond = amount(policy, "minimum_submission_bond_atoms")?;
    let minimum_challenge_deposit = amount(policy, "minimum_challenge_deposit_atoms")?;
    let findings = BTreeSet::from_iter(policy.non_empty_texts("slashable_findings")?);
    let treasury_ref = policy.text("treasury_ref")?;
    let resolution = policy.integer("challenge_resolution_seconds")?;
    let policy = MarketPolicy::new(PolicyFields {
        minimum_bounty,
        minimum_submission_bond,
        minimum_challenge_deposit,
        treasury_ref,
        challenge_resolution_seconds: resolution.to_u64().unwrap_or_default(),
        ..PolicyFields::with_findings(findings)
    })?;
    Ok(if resolution.to_u64().is_some() {
        Ok(policy)
    } else {
        Err(reject(
            RejectionCode::InvalidPolicy,
            "policy",
            "challenge_resolution_seconds must be a non-negative integer",
        ))
    })
}
