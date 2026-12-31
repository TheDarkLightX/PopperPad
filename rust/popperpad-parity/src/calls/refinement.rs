use super::adapter::run_shell;
use super::market::read_state;
use crate::arguments::{integer, list, map, position};
use crate::damage::{changed, problems};
use crate::{bytes, text, Answer};
use ed25519_dalek::{Signer, SigningKey};
use popperpad_core::adapter_protocol::*;
use popperpad_core::codec::{canonical_json_bytes, sha256_bytes};
use popperpad_core::market::{
    market_state_hash, verifier_receipt_json, verifier_receipt_ref,
    verifier_statement_signing_bytes, VerifierReceipt,
};
use popperpad_core::market_invariants::MarketStateViolation;
use popperpad_core::refinement::enumerator::enumerate_all_transitions;
use popperpad_core::refinement::finite_state::*;
use popperpad_core::refinement::market_adapter::*;
use popperpad_core::refinement::profile::*;
use popperpad_core::values::freeze_json;
use popperpad_core::{object, Json, Map, Result};
use std::sync::LazyLock;

const A: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const STATE_ORDER: [&str; 11] = [
    "phase",
    "escrow_atoms",
    "submission_status",
    "submission_time_class",
    "bond_atoms",
    "challenge_status",
    "challenge_opened_time_class",
    "deposit_atoms",
    "payable",
    "settled",
    "processed_command_mask",
];

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match (call, arguments) {
        ("problems", [kind, value, damages]) => {
            problems(value, damages, |value| check(text(kind), value))
        }
        ("state", [value]) => show_state(&SingleSlotAbstractState::from_json(&frozen(value)?)?),
        ("command", [value]) => {
            let command = SingleSlotAbstractCommand::from_json(&frozen(value)?)?;
            command.as_json().into()
        }
        ("receipt", [value]) => {
            let receipt = parse_verifier_receipt_value(&frozen(value)?)?;
            vec![
                verifier_receipt_json(&receipt),
                verifier_receipt_ref(&receipt).into(),
            ]
            .into()
        }
        ("apply", [changes, question @ ..]) => {
            let response = Adapter::new(changes)?.ask_as_told(question)?;
            let decision = &response.body().decision;
            vec![
                decision.kind.into(),
                decision.reason_code.as_ref().into(),
                decision.reason_details.clone().into(),
                Json::from(response.response_commitment()),
            ]
            .into()
        }
        ("apply_unbound", [changes, bound_changes]) => apply_unbound(changes, bound_changes)?,
        ("validate", [changes, states]) => validate(&Adapter::new(changes)?, list(states))?,
        ("tour", [changes, states]) => {
            let adapter = Adapter::new(changes)?;
            let answers = list(states).iter().map(|state| tour(&adapter, state));
            answers.collect::<Result<Vec<_>>>()?.into()
        }
        ("walk", [changes, steps]) => walk(&Adapter::new(changes)?, list(steps))?,
        ("session", [changes, input]) => {
            let adapter = Adapter::new(changes)?;
            let output = run_shell(text(input).as_bytes(), &adapter.binding, |request| {
                apply_bound_adapter(&adapter.bound, request)
            })?;
            // An uncaught error ends the reference with another exit code. Here it is the answer.
            vec![output.lines().collect::<Vec<_>>().into(), Json::from(0)].into()
        }
        ("enumerate", [changes, key, max_states, bound_changes]) => {
            let adapter = Adapter::new(changes)?;
            let binding = if bound_changes.is_null() {
                adapter.binding
            } else {
                Adapter::new(bound_changes)?.binding
            };
            enumerate(
                &adapter.profile,
                &binding,
                &bytes(key),
                position(max_states),
            )?
        }
        ("concretize", [changes, state]) => concretize(&Adapter::new(changes)?.market()?, state)?,
        ("project", [changes, bounty]) => {
            let market = Adapter::new(changes)?.market()?;
            market.project_state(&read_state(bounty)?)?.as_json().into()
        }
        ("statement", [changes, state, command]) => {
            let market = Adapter::new(changes)?.market()?;
            let command = SingleSlotAbstractCommand::from_json(&frozen(command)?)?;
            let state = SingleSlotAbstractState::from_json(&frozen(state)?)?;
            let statement = market.verifier_statement_for_abstract_command(&state, command)?;
            let signed = statement.map(|it| hex::encode(verifier_statement_signing_bytes(&it)));
            signed.into()
        }
        ("load", [profile, manifest, sources]) => {
            let profile = match profile {
                Json::Null => load_profile(PROFILE_JSON)?,
                profile => load_profile(&bytes(profile))?,
            };
            let sources = source_files(sources);
            let manifest = load_source_manifest(&bytes(manifest), &profile, &sources)?;
            show_binding(&manifest, &load_binding(&profile, &manifest, &sources)?)?
        }
        ("built_in", []) => show_binding(&BUILT_IN.0, &BUILT_IN.1)?,
        ("bind", [manifest, sources]) => {
            let manifest = super::adapter::manifest(manifest)?;
            let binding = load_binding(
                &load_profile(PROFILE_JSON)?,
                &manifest,
                &source_files(sources),
            )?;
            show_binding(&manifest, &binding)?
        }
        _ => panic!("no such call: refinement.{call}"),
    })
}

fn frozen(value: &Json) -> Result<Map> {
    freeze_json(value).map(|value| map(&value).clone())
}

fn check(kind: &str, value: &Json) -> Result<()> {
    let value = &frozen(value)?;
    match kind {
        "profile" => parse_market_profile(value).map(drop),
        "state" => SingleSlotAbstractState::from_json(value).map(drop),
        "command" => SingleSlotAbstractCommand::from_json(value).map(drop),
        "receipt" => parse_verifier_receipt_value(value).map(drop),
        _ => panic!("no such object: {kind}"),
    }
}

/// The adapter for a changed profile, with the questions that the calls ask it.
struct Adapter {
    profile: DataAdapterProfile,
    binding: AdapterBinding,
    bound: Result<BoundMarketAdapter, InvalidInput>,
}

impl Adapter {
    fn new(changes: &Json) -> Result<Self> {
        let mut fields = load_profile(PROFILE_JSON)?.fields().clone();
        fields.semantic_profile = frozen(&changed(&fields.semantic_profile.into(), changes))?;
        let profile = DataAdapterProfile::new(fields)?;
        let mut binding = BUILT_IN.1.fields().clone();
        binding.profile_hash = profile.hash()?;
        let binding = AdapterBinding::new(binding)?;
        let bound = bind_market_adapter(&profile, &binding)?;
        Ok(Self {
            profile,
            binding,
            bound,
        })
    }

    fn market(&self) -> Result<SingleSlotMarketProfileData> {
        parse_market_profile(&self.profile.fields().semantic_profile)
    }

    /// The binding hash and the hash of the state are the right ones, unless the call has others.
    fn ask_as_told(&self, question: &[Json]) -> Result<AdapterResponse> {
        let optional = |index| question.get(index).and_then(Json::as_str);
        let operation = AdapterOperation::parse(text(&question[0])).expect("an operation");
        let state = frozen(&question[1])?;
        let command = match &question[2] {
            Json::Null => None,
            command => Some(frozen(command)?),
        };
        let time = list(&question[3]);
        let request = AdapterRequest::new(RequestFields {
            schema: REQUEST_SCHEMA.to_owned(),
            protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
            request_id: "r".to_owned(),
            case_id: "c".to_owned(),
            binding_hash: match optional(4) {
                Some(hash) => hash.to_owned(),
                None => self.binding.hash()?,
            },
            operation,
            expected_pre_state_hash: optional(5).map_or_else(|| state_hash(&state), str::to_owned),
            state,
            command,
            execution_context: ExecutionContext::new(text(&time[0]), integer(&time[1]))?,
        })?;
        apply_bound_adapter(&self.bound, &request)
    }

    fn step(&self, state: &Map, command: &Map, class: &str) -> Result<AdapterResponse> {
        let market = self.market()?;
        let now: Json = match market.time_representatives().get(class) {
            Some(Json::Int(now)) => now.clone().into(),
            Some(Json::Bool(true)) => 1.into(),
            _ => 0.into(),
        };
        self.ask_as_told(&[
            AdapterOperation::Step.into(),
            state.clone().into(),
            command.clone().into(),
            vec![class.into(), now].into(),
        ])
    }

    /// The command with the receipt that it needs, signed with the key of the built-in verifier. The command alone if
    /// the state is none, or if the adapter cannot make the statement.
    fn signed(&self, state: &Map, command: SingleSlotAbstractCommand) -> Result<Map> {
        let Ok(state) = SingleSlotAbstractState::from_json(state) else {
            return Ok(command.as_json());
        };
        let market = self.market()?;
        let statement = market.verifier_statement_for_abstract_command(&state, command);
        let Ok(Some(statement)) = statement else {
            return Ok(command.as_json());
        };
        let seed: Vec<u8> = (1..=32).collect();
        let key = SigningKey::from_bytes(seed.as_slice().try_into().expect("32 bytes"));
        let signature = key.sign(&verifier_statement_signing_bytes(&statement));
        let receipt = VerifierReceipt {
            statement,
            public_key: key.verifying_key().to_bytes().to_vec(),
            signature: signature.to_bytes().to_vec(),
        };
        Ok(command_json_with_verifier_receipt(command, &receipt))
    }
}

/// The hash that a request about this state has to expect, or any hash if it is no state.
fn state_hash(state: &Map) -> String {
    SingleSlotAbstractState::from_json(state)
        .map_or_else(|_| A.to_owned(), |state| abstract_state_hash(&state))
}

fn short(response: &AdapterResponse) -> String {
    let decision = &response.body().decision;
    let receipt = decision.receipt.as_ref();
    let event = receipt.and_then(|receipt| receipt["event_kind"].as_str());
    let shown = decision.reason_code.as_deref().or(event);
    let shown = shown.expect("a reason or an event");
    format!("{} {shown}", decision.kind.as_str())
}

fn digest(responses: &[AdapterResponse]) -> Result<String> {
    let responses: Vec<Json> = responses.iter().map(AdapterResponse::as_json).collect();
    canonical_json_bytes(&responses.into()).map(|data| sha256_bytes(&data))
}

fn show_state(state: &SingleSlotAbstractState) -> Json {
    let slots = AbstractCommandKind::ALL.iter().copied();
    let masks = slots.clone().map(|slot| {
        let state = state.clone().with_command_processed(slot);
        u64::from(state.processed_command_mask)
    });
    let is_processed = |slot: &AbstractCommandKind| state.command_processed(*slot);
    object! {
        "json" => state.as_json(),
        "hash" => abstract_state_hash(state),
        "with" => masks.collect::<Vec<_>>(),
        "processed" => slots.filter(is_processed).collect::<Vec<_>>(),
    }
}

/// The answer of an adapter whose profile is not the one that the binding is for.
fn apply_unbound(changes: &Json, bound_changes: &Json) -> Answer {
    let (adapter, bound) = (Adapter::new(changes)?, Adapter::new(bound_changes)?);
    let state = initial_abstract_state();
    let request = AdapterRequest::new(RequestFields {
        schema: REQUEST_SCHEMA.to_owned(),
        protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
        request_id: "r".to_owned(),
        case_id: "c".to_owned(),
        binding_hash: bound.binding.hash()?,
        operation: AdapterOperation::ValidateState,
        state: state.as_json(),
        command: None,
        execution_context: ExecutionContext::new("x", 0.into())?,
        expected_pre_state_hash: abstract_state_hash(&state),
    })?;
    Ok(apply_data_adapter(&adapter.profile, &bound.binding, &request)?.as_json())
}

/// A state from its values in the order of `STATE_ORDER`.
fn named(values: &Json) -> Map {
    let names = STATE_ORDER.map(str::to_owned).into_iter();
    names.zip(list(values).iter().cloned()).collect()
}

fn validate(adapter: &Adapter, states: &[Json]) -> Answer {
    let responses = states.iter().map(|state| {
        adapter.ask_as_told(&[
            AdapterOperation::ValidateState.into(),
            named(state).into(),
            Json::Null,
            vec![Json::from("any"), Json::from(0)].into(),
        ])
    });
    let responses = responses.collect::<Result<Vec<_>>>()?;
    let codes = |response: &AdapterResponse| {
        let violations = response.body().decision.state_violations.iter();
        Json::Array(violations.map(|it| it["code"].clone()).collect())
    };
    let codes: Vec<Json> = responses.iter().map(codes).collect();
    Ok(vec![Json::Array(codes), digest(&responses)?.into()].into())
}

fn tour(adapter: &Adapter, state: &Json) -> Answer {
    let state = named(state);
    let (mut outcomes, mut responses) = (Vec::new(), Vec::new());
    for command in SingleSlotAbstractCommand::ALL {
        let command = adapter.signed(&state, command)?;
        let answered = TimeClass::ALL.iter();
        let answered = answered.map(|class| adapter.step(&state, &command, class.as_str()));
        let answered = answered.collect::<Result<Vec<_>>>()?;
        let mut shown: Vec<String> = answered.iter().map(short).collect();
        if shown.iter().all(|one| *one == shown[0]) {
            shown.truncate(1);
        }
        outcomes.push(match <[String; 1]>::try_from(shown) {
            Ok([only]) => only.into(),
            Err(shown) => Json::from(shown),
        });
        responses.extend(answered);
    }
    Ok(vec![Json::Array(outcomes), digest(&responses)?.into()].into())
}

fn walk(adapter: &Adapter, steps: &[Json]) -> Answer {
    let mut state = initial_abstract_state().as_json();
    let mut responses = Vec::new();
    for step in steps {
        let [number, class] = list(step) else {
            panic!("a step is a command and a time");
        };
        let command = SingleSlotAbstractCommand::ALL[position(number)];
        let response = adapter.step(&state, &adapter.signed(&state, command)?, text(class))?;
        if let Some(next) = &response.body().decision.post_state {
            state.clone_from(next);
        }
        responses.push(response);
    }
    let outcomes: Vec<String> = responses.iter().map(short).collect();
    Ok(vec![
        Json::from(outcomes),
        state.into(),
        digest(&responses)?.into(),
    ]
    .into())
}

fn enumerate(
    profile: &DataAdapterProfile,
    binding: &AdapterBinding,
    key: &[u8],
    max_states: usize,
) -> Answer {
    let result = enumerate_all_transitions(profile, binding, key, max_states)?;
    let reasons = result.reject_reasons.into_iter();
    let reasons: Map = reasons.map(|(code, count)| (code, count.into())).collect();
    Ok(object! {
        "reachable_states" => result.reachable_states,
        "command_variants" => result.command_variants,
        "time_classes" => result.time_classes,
        "total_cases" => result.total_cases,
        "enabled_transitions" => result.enabled_transitions,
        "accept_count" => result.accept_count,
        "reject_count" => result.reject_count,
        "reject_reasons" => reasons,
        "committed_failure_count" => result.committed_failure_count,
        "corpus_hash" => result.corpus_hash,
        "search_complete" => result.search_complete,
        "budget_exhausted" => result.budget_exhausted,
    })
}

fn concretize(market: &SingleSlotMarketProfileData, state: &Json) -> Answer {
    let state = SingleSlotAbstractState::from_json(&frozen(state)?)?;
    Ok(match market.concretize_state(&state)? {
        Ok(concrete) => object! {
            "hash" => market_state_hash(&concrete),
            "projected" => market.project_state(&concrete)?.as_json(),
        },
        Err(violations) => {
            let shown: Vec<_> = violations
                .iter()
                .map(MarketStateViolation::render)
                .collect();
            object! {"refused" => shown}
        }
    })
}

fn source_files(sources: &Json) -> SourceFiles {
    let sources = map(sources).iter();
    sources
        .map(|(path, contents)| (path.clone(), text(contents).as_bytes().to_vec()))
        .collect()
}

/// The manifest and the binding for the files of this checkout.
static BUILT_IN: LazyLock<(SourceManifest, AdapterBinding)> =
    LazyLock::new(|| load_built_in().expect("the files are those of the manifest"));

fn load_built_in() -> Result<(SourceManifest, AdapterBinding)> {
    let manifest = popperpad_core::json::loads_utf8(SOURCE_MANIFEST_JSON)?;
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let sources = list(field(&manifest, "files")).iter().map(|file| {
        let path = text(field(file, "path")).to_owned();
        let contents = std::fs::read(format!("{root}/{path}")).expect("a file of this checkout");
        (path, contents)
    });
    let sources: SourceFiles = sources.collect();
    let profile = load_profile(PROFILE_JSON)?;
    let manifest = load_source_manifest(SOURCE_MANIFEST_JSON, &profile, &sources)?;
    let binding = load_binding(&profile, &manifest, &sources)?;
    Ok((manifest, binding))
}

fn field<'a>(value: &'a Json, name: &str) -> &'a Json {
    value.get(name).expect("a field of the manifest")
}

fn show_binding(manifest: &SourceManifest, binding: &AdapterBinding) -> Answer {
    Ok(object! {
        "manifest" => manifest.hash()?,
        "binding" => binding.as_json(),
        "hash" => binding.hash()?,
    })
}
