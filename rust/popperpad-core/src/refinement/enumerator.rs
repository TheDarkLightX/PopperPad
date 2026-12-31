//! Visits every abstract state that commands can reach, and commits to every decision on the way.

use super::finite_state::{
    abstract_state_hash, initial_abstract_state, SingleSlotAbstractCommand,
    SingleSlotAbstractState, TimeClass,
};
use super::market_adapter::{
    apply_bound_adapter, bind_market_adapter, command_json_with_verifier_receipt,
    parse_market_profile, SingleSlotMarketProfileData,
};
use crate::adapter_protocol::{
    AdapterBinding, AdapterDecisionKind, AdapterOperation, AdapterRequest, AdapterResponse,
    DataAdapterProfile, ExecutionContext, RequestFields, ADAPTER_PROTOCOL_VERSION, REQUEST_SCHEMA,
};
use crate::codec::canonical_hash;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::market::{verifier_statement_signing_bytes, VerifierReceipt};
use crate::object;
use crate::pyrepr::repr_frozen;
use crate::verifier::ed25519_verifier_ref;
use ed25519_dalek::{Signer, SigningKey};
use num_bigint::BigInt;
use num_traits::Signed;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const CORPUS_DOMAIN: &str = "popperpad-enumeration-corpus/v1";
/// The budget that the reference takes if its caller names none.
pub const DEFAULT_MAX_STATES: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumerationResult {
    pub reachable_states: usize,
    pub command_variants: usize,
    pub time_classes: usize,
    pub total_cases: usize,
    pub enabled_transitions: usize,
    pub accept_count: usize,
    pub reject_count: usize,
    pub reject_reasons: BTreeMap<String, usize>,
    pub committed_failure_count: usize,
    /// Commits to every pre-state, command, time class and complete answer, in the order of the visits.
    pub corpus_hash: String,
    pub search_complete: bool,
    pub budget_exhausted: bool,
}

/// Asks the adapter about every reachable state, command and time class, breadth first, until there is no new state
/// or one more than `max_states`.
pub fn enumerate_all_transitions(
    profile: &DataAdapterProfile,
    binding: &AdapterBinding,
    verifier_private_key: &[u8],
    max_states: usize,
) -> Result<EnumerationResult> {
    if max_states == 0 {
        return Err(Error::value("max_states must be a positive integer"));
    }
    let market = parse_market_profile(&profile.fields().semantic_profile)?;
    let verifier = Verifier::new(verifier_private_key, &market)?;
    let bound = bind_market_adapter(profile, binding)?;
    let binding_hash = binding.hash()?;

    let mut search = Search::new(max_states);
    while let Some(state) = search.queue.pop_front() {
        let state_hash = abstract_state_hash(&state);
        for command in SingleSlotAbstractCommand::ALL {
            // The first class comes first: its time is missing before anything is wrong with the command.
            time_for_class(&market, TimeClass::PreDeadline)?;
            let (command, is_signed) = verifier.sign_command(&market, &state, command)?;
            let command_hash =
                canonical_hash("popperpad-enumeration-command/v1", &command.clone().into())?;
            for class in TimeClass::ALL {
                let now = time_for_class(&market, *class)?;
                let request = AdapterRequest::new(RequestFields {
                    schema: REQUEST_SCHEMA.to_owned(),
                    protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
                    request_id: format!("enum-{state_hash}-{command_hash}-{}", class.as_str()),
                    case_id: "enumeration".to_owned(),
                    binding_hash: binding_hash.clone(),
                    operation: AdapterOperation::Step,
                    state: state.as_json(),
                    command: Some(command.clone()),
                    execution_context: ExecutionContext::new(class.as_str(), now.clone())?,
                    expected_pre_state_hash: state_hash.clone(),
                })?;
                let response = apply_bound_adapter(&bound, &request)?;
                check_answer(&response, is_signed)?;
                search.record(&state, &command, *class, &response)?;
                if search.budget_exhausted {
                    return search.finish();
                }
            }
        }
    }
    search.finish()
}

/// The exact time that a profile commits to.
fn time_for_class(market: &SingleSlotMarketProfileData, class: TimeClass) -> Result<&BigInt> {
    let time = market.time_representatives().get(class.as_str());
    time.and_then(Json::as_int)
        .filter(|time| !time.is_negative())
        .ok_or_else(|| {
            Error::value(format!(
                "invalid or missing time representative for {}",
                class.as_str()
            ))
        })
}

fn check_answer(response: &AdapterResponse, is_signed: bool) -> Result<()> {
    let decision = &response.body().decision;
    let reason_code = decision.reason_code.as_deref().unwrap_or_default();
    if is_signed && matches!(reason_code, "INVALID_EVIDENCE" | "MISSING_EVIDENCE") {
        return Err(Error::new(
            "RuntimeError",
            "generated verifier evidence was not admitted",
        ));
    }
    if decision.kind == AdapterDecisionKind::InvalidInput {
        let details = repr_frozen(&decision.reason_details.clone().into());
        return Err(Error::new(
            "RuntimeError",
            format!(
                "enumeration produced INVALID_INPUT for an admitted case: {reason_code}: {details}"
            ),
        ));
    }
    Ok(())
}

/// Signs the statements that verdicts need, with the key of the verifier that the profile names.
struct Verifier {
    key: SigningKey,
    public_key: Vec<u8>,
}

impl Verifier {
    fn new(private_key: &[u8], market: &SingleSlotMarketProfileData) -> Result<Self> {
        let private_key: &[u8; 32] = private_key
            .try_into()
            .map_err(|_| Error::value("verifier_private_key must be exactly 32 bytes"))?;
        let key = SigningKey::from_bytes(private_key);
        let public_key = key.verifying_key().to_bytes().to_vec();
        if ed25519_verifier_ref(&public_key)? != market.verifier_ref() {
            return Err(Error::value(
                "verifier_private_key does not match the bounded profile verifier",
            ));
        }
        Ok(Self { key, public_key })
    }

    /// The command of a request, and whether it has a receipt. A statement does not mention the time, so one
    /// signature serves every time class.
    fn sign_command(
        &self,
        market: &SingleSlotMarketProfileData,
        state: &SingleSlotAbstractState,
        command: SingleSlotAbstractCommand,
    ) -> Result<(Map, bool)> {
        let Some(statement) = market.verifier_statement_for_abstract_command(state, command)?
        else {
            return Ok((command.as_json(), false));
        };
        let signature = self.key.sign(&verifier_statement_signing_bytes(&statement));
        let receipt = VerifierReceipt {
            statement,
            public_key: self.public_key.clone(),
            signature: signature.to_bytes().to_vec(),
        };
        Ok((command_json_with_verifier_receipt(command, &receipt), true))
    }
}

struct Search {
    max_states: usize,
    visited: BTreeSet<String>,
    queue: VecDeque<SingleSlotAbstractState>,
    corpus: Vec<Json>,
    accept_count: usize,
    reject_reasons: BTreeMap<String, usize>,
    committed_failure_count: usize,
    budget_exhausted: bool,
}

impl Search {
    fn new(max_states: usize) -> Self {
        let initial = initial_abstract_state();
        Self {
            max_states,
            visited: BTreeSet::from([abstract_state_hash(&initial)]),
            queue: VecDeque::from([initial]),
            corpus: Vec::new(),
            accept_count: 0,
            reject_reasons: BTreeMap::new(),
            committed_failure_count: 0,
            budget_exhausted: false,
        }
    }

    fn record(
        &mut self,
        state: &SingleSlotAbstractState,
        command: &Map,
        class: TimeClass,
        response: &AdapterResponse,
    ) -> Result<()> {
        let decision = &response.body().decision;
        self.corpus.push(object! {
            "pre_state" => state.as_json(),
            "command" => command.clone(),
            "time_class" => class,
            "decision_kind" => decision.kind,
            "reason_code" => decision.reason_code.as_ref(),
            "post_state" => decision.post_state.clone(),
            "effects" => decision.effects.clone(),
            "effect_plan_hash" => decision.effect_plan_hash.as_ref(),
            "receipt" => decision.receipt.clone(),
            "response_commitment" => response.response_commitment(),
        });
        match decision.kind {
            AdapterDecisionKind::Accept => self.accept_count += 1,
            AdapterDecisionKind::CommittedFailure => self.committed_failure_count += 1,
            AdapterDecisionKind::Reject | AdapterDecisionKind::InvalidInput => {
                let reason = decision.reason_code.clone().unwrap_or_default();
                *self.reject_reasons.entry(reason).or_default() += 1;
                return Ok(());
            }
        }
        if let (Some(next), Some(hash)) = (&decision.post_state, &decision.post_state_hash) {
            self.visit(next, hash)?;
        }
        Ok(())
    }

    fn visit(&mut self, state: &Map, state_hash: &str) -> Result<()> {
        if self.visited.contains(state_hash) {
            return Ok(());
        }
        if self.visited.len() >= self.max_states {
            self.budget_exhausted = true;
            return Ok(());
        }
        self.visited.insert(state_hash.to_owned());
        self.queue
            .push_back(SingleSlotAbstractState::from_json(state)?);
        Ok(())
    }

    fn finish(self) -> Result<EnumerationResult> {
        Ok(EnumerationResult {
            reachable_states: self.visited.len(),
            command_variants: SingleSlotAbstractCommand::ALL.len(),
            time_classes: TimeClass::ALL.len(),
            total_cases: self.corpus.len(),
            enabled_transitions: self.accept_count + self.committed_failure_count,
            accept_count: self.accept_count,
            reject_count: self.reject_reasons.values().sum(),
            reject_reasons: self.reject_reasons,
            committed_failure_count: self.committed_failure_count,
            corpus_hash: canonical_hash(CORPUS_DOMAIN, &Json::Array(self.corpus))?,
            search_complete: !self.budget_exhausted,
            budget_exhausted: self.budget_exhausted,
        })
    }
}
