//! Answers requests about abstract states with the decisions of the market core.
//!
//! An abstract state and command become a bounty and a market command, the market decides, and the next bounty
//! becomes an abstract state again. A profile supplies the identities, references and times. Nothing is normalized:
//! what does not match exactly is answered with `INVALID_INPUT`.

mod concrete;
mod fields;
mod market_profile;
mod receipt;

pub use market_profile::{parse_market_profile, SingleSlotMarketProfileData};
pub use receipt::parse_verifier_receipt_value;

use super::finite_state::{
    abstract_state_hash, validate_state_bounds, SingleSlotAbstractCommand, SingleSlotAbstractState,
};
use crate::adapter_protocol::{
    build_invalid_input_response, build_response, AdapterBinding, AdapterDecision,
    AdapterDecisionKind, AdapterOperation, AdapterRequest, AdapterResponse, DataAdapterProfile,
    ExecutionContext, InvalidInput, InvalidInputCode,
};
use crate::codec::canonical_hash;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::market::{
    apply_market_command, reject, verifier_receipt_json, verifier_receipt_ref, BountyState,
    MarketCommand, MarketDecision, MarketEffect, MarketEvidence, RejectionCode, TransitionReceipt,
    VerifierReceipt,
};
use crate::market_invariants::{market_state_violations, MarketStateViolation};
use crate::object;
use crate::result::Reject;

const ZERO_HASH: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
const RECEIPT: &str = "verifier_receipt";

/// A profile that matches its binding, parsed once for any number of requests.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundMarketAdapter {
    binding_hash: String,
    market: SingleSlotMarketProfileData,
}

/// Checks a profile against its binding and parses it. The inner error is the answer to every request.
pub fn bind_market_adapter(
    profile: &DataAdapterProfile,
    binding: &AdapterBinding,
) -> Result<Result<BoundMarketAdapter, InvalidInput>> {
    let mismatch = |field_path, detail| {
        InvalidInput::new(InvalidInputCode::ProfileMismatch, field_path, detail).map(Err)
    };
    let (expected, actual) = (&binding.fields().profile_hash, profile.hash()?);
    if *expected != actual {
        return mismatch(
            "$.binding_hash",
            format!("binding profile_hash {expected} does not match loaded profile {actual}"),
        );
    }
    match parse_market_profile(&profile.fields().semantic_profile) {
        Ok(market) => Ok(Ok(BoundMarketAdapter {
            binding_hash: binding.hash()?,
            market,
        })),
        Err(error) => mismatch(
            "$.profile",
            format!("bound semantic profile is invalid: {error}"),
        ),
    }
}

/// Answers one request. Use [`bind_market_adapter`] and [`apply_bound_adapter`] for several.
pub fn apply_data_adapter(
    profile: &DataAdapterProfile,
    binding: &AdapterBinding,
    request: &AdapterRequest,
) -> Result<AdapterResponse> {
    apply_bound_adapter(&bind_market_adapter(profile, binding)?, request)
}

/// Answers a request. Fails if a transition ends at a time that the profile gives no class of the model.
pub fn apply_bound_adapter(
    bound: &Result<BoundMarketAdapter, InvalidInput>,
    request: &AdapterRequest,
) -> Result<AdapterResponse> {
    let refuse = |code, field_path, detail| {
        let invalid = InvalidInput::new(code, field_path, detail)?;
        build_invalid_input_response(request, &invalid, Map::new(), ZERO_HASH.to_owned())
    };
    let bound = match bound {
        Ok(bound) => bound,
        Err(invalid) => {
            return build_invalid_input_response(
                request,
                invalid,
                Map::new(),
                ZERO_HASH.to_owned(),
            );
        }
    };
    let (fields, expected) = (request.fields(), &bound.binding_hash);
    if fields.binding_hash != *expected {
        return refuse(
            InvalidInputCode::BindingMismatch,
            "$.binding_hash",
            format!("expected {expected}, got {}", fields.binding_hash),
        );
    }
    let (state, concrete) = match bound.market.read_state(&fields.state) {
        Ok(states) => states,
        Err(error) => {
            return refuse(
                InvalidInputCode::AbstractStateOutOfDomain,
                "$.state",
                error.to_string(),
            );
        }
    };
    Question {
        request,
        market: &bound.market,
        state_hash: abstract_state_hash(&state),
        state,
        concrete,
    }
    .answer()
}

impl SingleSlotMarketProfileData {
    /// An abstract state within the bounds, and the bounty that it stands for.
    fn read_state(
        &self,
        state: &Map,
    ) -> Result<(
        SingleSlotAbstractState,
        Result<BountyState, Vec<MarketStateViolation>>,
    )> {
        let state = SingleSlotAbstractState::from_json(state)?;
        validate_state_bounds(
            &state,
            &self.reward_atoms,
            &self.bond_atoms,
            &self.deposit_atoms,
        )?;
        let concrete = self.concretize_state(&state)?;
        Ok((state, concrete))
    }

    /// Whether the profile gives the class of a request the time of the request. It may name more classes than the
    /// model has.
    fn represents(&self, context: &ExecutionContext) -> bool {
        let now = Json::from(context.now_epoch_s().clone());
        self.time_representatives
            .get(context.time_class())
            .is_some_and(|time| time.py_eq(&now))
    }
}

/// A request whose state is in the domain.
struct Question<'a> {
    request: &'a AdapterRequest,
    market: &'a SingleSlotMarketProfileData,
    state: SingleSlotAbstractState,
    state_hash: String,
    /// Has the violations of a bounty that the market's types cannot hold.
    concrete: Result<BountyState, Vec<MarketStateViolation>>,
}

impl Question<'_> {
    fn answer(&self) -> Result<AdapterResponse> {
        let fields = self.request.fields();
        if fields.expected_pre_state_hash != self.state_hash {
            return self.refuse(
                InvalidInputCode::PreStateHashMismatch,
                "$.expected_pre_state_hash",
                format!(
                    "expected {}, got {}",
                    self.state_hash, fields.expected_pre_state_hash
                ),
            );
        }
        match (fields.operation, &fields.command) {
            (AdapterOperation::Step, Some(command)) => self.step(command),
            _ => self.validate_state(),
        }
    }

    fn refuse(
        &self,
        code: InvalidInputCode,
        field_path: &str,
        detail: String,
    ) -> Result<AdapterResponse> {
        let invalid = InvalidInput::new(code, field_path, detail)?;
        let state = self.state.as_json();
        build_invalid_input_response(self.request, &invalid, state, self.state_hash.clone())
    }

    /// The answer that leaves the state as it is.
    fn unchanged(&self, kind: AdapterDecisionKind) -> AdapterDecision {
        AdapterDecision {
            kind,
            reason_code: None,
            reason_details: Map::new(),
            pre_state: self.state.as_json(),
            pre_state_hash: self.state_hash.clone(),
            post_state: Some(self.state.as_json()),
            post_state_hash: Some(self.state_hash.clone()),
            effects: Vec::new(),
            effect_plan_hash: None,
            receipt: None,
            state_violations: Vec::new(),
            projection_warnings: Vec::new(),
        }
    }

    fn validate_state(&self) -> Result<AdapterResponse> {
        let violations = match &self.concrete {
            Ok(state) => market_state_violations(state),
            Err(violations) => violations.clone(),
        };
        let reason_details = into_map(object! {"violation_count" => violations.len()});
        let decision = if violations.is_empty() {
            AdapterDecision {
                reason_details,
                effect_plan_hash: Some(canonical_hash(
                    "popperpad-market-effects/v1",
                    &Json::Array(Vec::new()),
                )?),
                receipt: Some(into_map(object! {
                    "version" => "popperpad/validation-receipt/v1",
                    "request_id" => &self.request.fields().request_id,
                    "state_hash" => &self.state_hash,
                    "violation_count" => 0_u64,
                })),
                ..self.unchanged(AdapterDecisionKind::Accept)
            }
        } else {
            AdapterDecision {
                reason_code: Some(RejectionCode::InvalidState.as_str().to_owned()),
                reason_details,
                state_violations: violations.iter().map(|it| into_map(it.as_json())).collect(),
                ..self.unchanged(AdapterDecisionKind::Reject)
            }
        };
        build_response(self.request, decision)
    }

    fn step(&self, command: &Map) -> Result<AdapterResponse> {
        let out_of_domain = |error: Error| {
            self.refuse(
                InvalidInputCode::AbstractCommandOutOfDomain,
                "$.command",
                error.to_string(),
            )
        };
        let (command, receipt) = match parse_command_and_receipt(command) {
            Ok(parsed) => parsed,
            Err(error) => return out_of_domain(error),
        };
        let context = &self.request.fields().execution_context;
        let now = context.now_epoch_s();
        if !self.market.represents(context) {
            return self.refuse(
                InvalidInputCode::AbstractStateOutOfDomain,
                "$.execution_context",
                format!(
                    "time_class {} with now_epoch_s {now} does not match profile representative",
                    context.time_class()
                ),
            );
        }
        let receipt_ref = receipt.as_ref().map(verifier_receipt_ref);
        let command = match self.market.concretize_command(command, now, receipt_ref) {
            Ok(command) => command,
            Err(error) => return out_of_domain(error),
        };
        let evidence = MarketEvidence {
            verifier_receipts: Vec::from_iter(receipt),
        };
        let decision = match self.decide(command, &evidence) {
            Ok(committed) => {
                let next = self.market.project_state(&committed.next_state)?;
                let failure = committed.failure;
                AdapterDecision {
                    kind: match failure {
                        None => AdapterDecisionKind::Accept,
                        Some(_) => AdapterDecisionKind::CommittedFailure,
                    },
                    reason_code: failure.as_ref().map(|failure| failure.code.clone()),
                    reason_details: failure.map(|failure| failure.details).unwrap_or_default(),
                    pre_state: self.state.as_json(),
                    pre_state_hash: self.state_hash.clone(),
                    post_state: Some(next.as_json()),
                    post_state_hash: Some(abstract_state_hash(&next)),
                    effects: (committed.effects.iter().map(MarketEffect::as_json))
                        .map(into_map)
                        .collect(),
                    effect_plan_hash: Some(committed.receipt.effect_plan_hash.clone()),
                    receipt: Some(transition_receipt_json(&committed.receipt)),
                    state_violations: Vec::new(),
                    projection_warnings: Vec::new(),
                }
            }
            Err(reject) => AdapterDecision {
                reason_code: Some(reject.code),
                reason_details: reject.details,
                ..self.unchanged(AdapterDecisionKind::Reject)
            },
        };
        build_response(self.request, decision)
    }

    /// The market's decision. It checks the state, the policy and the command in this order, also where one of them
    /// is a refusal already.
    fn decide(
        &self,
        command: Result<MarketCommand, Reject>,
        evidence: &MarketEvidence,
    ) -> MarketDecision {
        let invalid_state = |violation: &MarketStateViolation| {
            reject(RejectionCode::InvalidState, "state", violation.render())
        };
        let state = (self.concrete.as_ref()).map_err(|violations| invalid_state(&violations[0]))?;
        match (&self.market.policy, &command) {
            (Ok(policy), Ok(command)) => apply_market_command(state, command, policy, evidence),
            (Err(refusal), _) | (_, Err(refusal)) => {
                let violations = market_state_violations(state);
                let violation = violations.first().map(invalid_state);
                Err(violation.unwrap_or_else(|| refusal.clone()))
            }
        }
    }
}

fn parse_command_and_receipt(
    data: &Map,
) -> Result<(SingleSlotAbstractCommand, Option<VerifierReceipt>)> {
    let mut command = data.clone();
    let receipt = command.shift_remove(RECEIPT);
    let command = SingleSlotAbstractCommand::from_json(&command)?;
    let Some(receipt) = receipt else {
        return Ok((command, None));
    };
    if !matches!(
        command,
        SingleSlotAbstractCommand::VerifySubmission { .. }
            | SingleSlotAbstractCommand::ResolveChallenge { .. }
    ) {
        return Err(Error::value(format!(
            "{RECEIPT} is not applicable to {}",
            command.kind().as_str()
        )));
    }
    let receipt = receipt
        .as_object()
        .ok_or_else(|| Error::value(format!("{RECEIPT} must be an object")))?;
    parse_verifier_receipt_value(receipt).map(|receipt| (command, Some(receipt)))
}

/// A command as a request carries it, with the signed receipt that it depends on.
#[must_use]
pub fn command_json_with_verifier_receipt(
    command: SingleSlotAbstractCommand,
    receipt: &VerifierReceipt,
) -> Map {
    let mut fields = command.as_json();
    fields.insert(RECEIPT.to_owned(), verifier_receipt_json(receipt));
    fields
}

/// The market's receipt, whose hash of the effects stays the authoritative one.
fn transition_receipt_json(receipt: &TransitionReceipt) -> Map {
    into_map(object! {
        "version" => receipt.version,
        "bounty_id" => &receipt.bounty_id,
        "command_id" => &receipt.command_id,
        "event_kind" => receipt.event_kind,
        "occurred_at" => receipt.occurred_at,
        "previous_phase" => receipt.previous_phase,
        "next_phase" => receipt.next_phase,
        "command_hash" => &receipt.command_hash,
        "state_hash" => &receipt.state_hash,
        "effect_plan_hash" => &receipt.effect_plan_hash,
    })
}

fn into_map(object: Json) -> Map {
    match object {
        Json::Object(map) => map,
        _ => Map::new(),
    }
}
