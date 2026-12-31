use crate::{bytes, text, Answer};
use popperpad_core::adapter_jsonl::{
    oversized_answer, parse_canonical_json, process_line, strip_jsonl_delimiter, OversizedPayload,
    MAX_REQUEST_BYTES, MAX_REQUEST_DEPTH,
};
use popperpad_core::adapter_protocol::*;
use popperpad_core::{codec, object, Json, Map, Result};

const A: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let argument = |index: usize| &arguments[index];
    Ok(match call {
        "constants" => constants(),
        "parse" => match parse_canonical_json(&run_bytes(argument(0))) {
            Ok(value) => object! {"parsed" => value},
            Err(refusal) => object! {
                "refused" => vec![refusal.code.as_str(), refusal.field_path, &refusal.detail],
            },
        },
        "process_line" => {
            let binding = parity_binding()?;
            let apply = |request: &AdapterRequest| adapter(&binding, request);
            utf8(process_line(&run_bytes(argument(0)), &binding, apply)?)
        }
        "run_shell" => {
            let binding = parity_binding()?;
            run_shell(&run_bytes(argument(0)), &binding, |request| {
                adapter(&binding, request)
            })?
            .into()
        }
        "strip" => hex::encode(strip_jsonl_delimiter(&bytes(argument(0)))).into(),
        "oversized" => {
            let mut payload = OversizedPayload::default();
            for chunk in items(argument(0)) {
                if payload.add(&bytes(chunk)) {
                    break;
                }
            }
            payload.hash().into()
        }
        "invalid_input" => invalid_input(arguments)?.details().into(),
        "source_file" => {
            let file = source_file(arguments)?;
            vec![file.path(), file.sha256()].into()
        }
        "manifest" => {
            let manifest = manifest(argument(0))?;
            object! {"json" => manifest.as_json(), "hash" => manifest.hash()?}
        }
        "profile" => {
            let profile = profile(argument(0))?;
            object! {"json" => profile.as_json(), "hash" => profile.hash()?}
        }
        "binding" => {
            let binding = binding(argument(0))?;
            object! {"json" => binding.as_json(), "hash" => binding.hash()?}
        }
        "context" => context(argument(0))?.as_json(),
        "request" => {
            let request = request(argument(0))?;
            object! {"json" => request.as_json(), "hash" => request.hash()?}
        }
        "response" => response(argument(0))?.as_json(),
        "boundary" => boundary(argument(0))?.as_json(),
        "build_response" => {
            build_response(&request(argument(0))?, decision(argument(1)))?.as_json()
        }
        "build_invalid" => build_invalid_input_response(
            &request(argument(0))?,
            &invalid_input(items(argument(1)))?,
            object(argument(2)),
            text(argument(3)).to_owned(),
        )?
        .as_json(),
        "build_boundary" => build_boundary_failure_response(
            text(argument(0)),
            text(argument(1)),
            &invalid_input(items(argument(2)))?,
        )?
        .as_json(),
        _ => panic!("no such call: adapter.{call}"),
    })
}

fn parity_binding() -> Result<AdapterBinding> {
    AdapterBinding::new(BindingFields {
        schema: BINDING_SCHEMA.to_owned(),
        profile_hash: A.to_owned(),
        source_manifest_hash: B.to_owned(),
        model_ir_hash: None,
        protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
        adapter_implementation_id: "parity".to_owned(),
    })
}

/// Stands in for the market adapter. Its answers show every part of the request.
fn adapter(binding: &AdapterBinding, request: &AdapterRequest) -> Result<AdapterResponse> {
    let fields = request.fields();
    let expected = binding.hash()?;
    if fields.binding_hash != expected {
        let invalid = InvalidInput::new(
            InvalidInputCode::BindingMismatch,
            "$.binding_hash",
            format!("expected {expected}, got {}", fields.binding_hash),
        )?;
        return build_invalid_input_response(request, &invalid, fields.state.clone(), A.to_owned());
    }
    build_response(
        request,
        AdapterDecision {
            kind: AdapterDecisionKind::Accept,
            reason_code: None,
            reason_details: Map::new(),
            pre_state: fields.state.clone(),
            pre_state_hash: fields.expected_pre_state_hash.clone(),
            post_state: Some(fields.command.as_ref().unwrap_or(&fields.state).clone()),
            post_state_hash: Some(fields.expected_pre_state_hash.clone()),
            effects: Vec::new(),
            effect_plan_hash: Some(B.to_owned()),
            receipt: Some(object(&fields.execution_context.as_json())),
            state_violations: Vec::new(),
            projection_warnings: vec![fields.operation.as_str().to_owned()],
        },
    )
}

/// The loop of the shell, over bytes in memory.
pub(super) fn run_shell(
    mut input: &[u8],
    binding: &AdapterBinding,
    apply: impl Fn(&AdapterRequest) -> Result<AdapterResponse>,
) -> Result<String> {
    let mut read_chunk = || {
        let limit = input.len().min(MAX_REQUEST_BYTES + 2);
        let end = input[..limit].iter().position(|byte| *byte == b'\n');
        let (chunk, rest) = input.split_at(end.map_or(limit, |at| at + 1));
        input = rest;
        chunk
    };
    let mut out = Vec::new();
    loop {
        let line = read_chunk();
        if line.is_empty() {
            return Ok(String::from_utf8(out).expect("an answer is text"));
        }
        if line.len() > MAX_REQUEST_BYTES && !line.ends_with(b"\n") {
            let mut payload = OversizedPayload::default();
            let mut chunk = line;
            while !chunk.is_empty() && !payload.add(chunk) {
                chunk = read_chunk();
            }
            out.extend(oversized_answer(binding, &payload.hash())?);
        } else {
            out.extend(process_line(strip_jsonl_delimiter(line), binding, &apply)?);
        }
        out.push(b'\n');
    }
}

fn constants() -> Json {
    object! {
        "PROFILE_SCHEMA" => PROFILE_SCHEMA,
        "BINDING_SCHEMA" => BINDING_SCHEMA,
        "REQUEST_SCHEMA" => REQUEST_SCHEMA,
        "RESPONSE_SCHEMA" => RESPONSE_SCHEMA,
        "BOUNDARY_RESPONSE_SCHEMA" => BOUNDARY_RESPONSE_SCHEMA,
        "SOURCE_MANIFEST_SCHEMA" => SOURCE_MANIFEST_SCHEMA,
        "ADAPTER_PROTOCOL_VERSION" => ADAPTER_PROTOCOL_VERSION,
        "CANONICAL_JSON_VERSION" => codec::CANONICAL_JSON_VERSION,
        "PROFILE_HASH_DOMAIN" => PROFILE_HASH_DOMAIN,
        "BINDING_HASH_DOMAIN" => BINDING_HASH_DOMAIN,
        "REQUEST_HASH_DOMAIN" => REQUEST_HASH_DOMAIN,
        "RESPONSE_HASH_DOMAIN" => RESPONSE_HASH_DOMAIN,
        "BOUNDARY_RESPONSE_HASH_DOMAIN" => BOUNDARY_RESPONSE_HASH_DOMAIN,
        "SOURCE_MANIFEST_HASH_DOMAIN" => SOURCE_MANIFEST_HASH_DOMAIN,
        "AdapterOperation" => AdapterOperation::ALL.to_vec(),
        "AdapterDecisionKind" => AdapterDecisionKind::ALL.to_vec(),
        "InvalidInputCode" => InvalidInputCode::ALL.to_vec(),
        "limits" => vec![MAX_REQUEST_BYTES, MAX_REQUEST_DEPTH],
    }
}

fn invalid_input(parts: &[Json]) -> Result<InvalidInput> {
    let code = InvalidInputCode::parse(text(&parts[0])).expect("a known code");
    InvalidInput::new(code, text(&parts[1]), text(&parts[2]))
}

fn source_file(parts: &[Json]) -> Result<SourceFileBinding> {
    SourceFileBinding::new(text(&parts[0]), text(&parts[1]))
}

pub(super) fn manifest(fields: &Json) -> Result<SourceManifest> {
    let files = items(field(fields, "files")).iter();
    SourceManifest::new(SourceManifestFields {
        files: files
            .map(|file| source_file(items(file)))
            .collect::<Result<_>>()?,
        schema: string(fields, "schema"),
        repository: string(fields, "repository"),
        commit: string(fields, "commit"),
        profile_hash: string(fields, "profile_hash"),
        codec_version: string(fields, "codec_version"),
    })
}

fn profile(fields: &Json) -> Result<DataAdapterProfile> {
    DataAdapterProfile::new(ProfileFields {
        schema: string(fields, "schema"),
        profile_id: string(fields, "profile_id"),
        profile_version: string(fields, "profile_version"),
        protocol_version: string(fields, "protocol_version"),
        abstraction_id: string(fields, "abstraction_id"),
        codec_version: string(fields, "codec_version"),
        semantic_profile: object(field(fields, "semantic_profile")),
        explicit_nonclaims: strings(fields, "explicit_nonclaims"),
    })
}

fn binding(fields: &Json) -> Result<AdapterBinding> {
    AdapterBinding::new(BindingFields {
        schema: string(fields, "schema"),
        profile_hash: string(fields, "profile_hash"),
        source_manifest_hash: string(fields, "source_manifest_hash"),
        model_ir_hash: optional_string(fields, "model_ir_hash"),
        protocol_version: string(fields, "protocol_version"),
        adapter_implementation_id: string(fields, "adapter_implementation_id"),
    })
}

fn context(fields: &Json) -> Result<ExecutionContext> {
    let now = field(fields, "now_epoch_s").as_int().expect("an integer");
    ExecutionContext::new(string(fields, "time_class"), now.clone())
}

fn request(fields: &Json) -> Result<AdapterRequest> {
    AdapterRequest::new(RequestFields {
        schema: string(fields, "schema"),
        protocol_version: string(fields, "protocol_version"),
        request_id: string(fields, "request_id"),
        case_id: string(fields, "case_id"),
        binding_hash: string(fields, "binding_hash"),
        operation: AdapterOperation::parse(&string(fields, "operation")).expect("an operation"),
        state: object(field(fields, "state")),
        command: optional_object(fields, "command"),
        execution_context: context(field(fields, "execution_context"))?,
        expected_pre_state_hash: string(fields, "expected_pre_state_hash"),
    })
}

fn response(fields: &Json) -> Result<AdapterResponse> {
    let body = ResponseBody {
        schema: string(fields, "schema"),
        protocol_version: string(fields, "protocol_version"),
        request_id: string(fields, "request_id"),
        case_id: string(fields, "case_id"),
        binding_hash: string(fields, "binding_hash"),
        request_hash: string(fields, "request_hash"),
        decision: decision(fields),
    };
    AdapterResponse::new(body, string(fields, "response_commitment"))
}

fn boundary(fields: &Json) -> Result<BoundaryFailureResponse> {
    let body = BoundaryFailureBody {
        schema: string(fields, "schema"),
        protocol_version: string(fields, "protocol_version"),
        binding_hash: string(fields, "binding_hash"),
        input_bytes_hash: string(fields, "input_bytes_hash"),
        decision_kind: decision_kind(fields),
        reason_code: string(fields, "reason_code"),
        reason_details: object(field(fields, "reason_details")),
    };
    BoundaryFailureResponse::new(body, string(fields, "response_commitment"))
}

fn decision(fields: &Json) -> AdapterDecision {
    let objects = |name| items(field(fields, name)).iter().map(object).collect();
    AdapterDecision {
        kind: decision_kind(fields),
        reason_code: optional_string(fields, "reason_code"),
        reason_details: object(field(fields, "reason_details")),
        pre_state: object(field(fields, "pre_state")),
        pre_state_hash: string(fields, "pre_state_hash"),
        post_state: optional_object(fields, "post_state"),
        post_state_hash: optional_string(fields, "post_state_hash"),
        effects: objects("effects"),
        effect_plan_hash: optional_string(fields, "effect_plan_hash"),
        receipt: optional_object(fields, "receipt"),
        state_violations: objects("state_violations"),
        projection_warnings: strings(fields, "projection_warnings"),
    }
}

fn decision_kind(fields: &Json) -> AdapterDecisionKind {
    AdapterDecisionKind::parse(&string(fields, "decision_kind")).expect("a decision kind")
}

/// `[[hexadecimal text, repetitions], ...]`
fn run_bytes(runs: &Json) -> Vec<u8> {
    let mut data = Vec::new();
    for run in items(runs) {
        let run = items(run);
        let count = run[1]
            .as_u64()
            .and_then(|count| usize::try_from(count).ok());
        let count = count.expect("a number of repetitions");
        data.extend(bytes(&run[0]).repeat(count));
    }
    data
}

fn utf8(data: Vec<u8>) -> Json {
    String::from_utf8(data).expect("an answer is text").into()
}

fn field<'a>(fields: &'a Json, name: &str) -> &'a Json {
    fields.get(name).expect("every field is given")
}

fn items(value: &Json) -> &[Json] {
    value.as_array().expect("an array")
}

fn object(value: &Json) -> Map {
    value.as_object().expect("an object").clone()
}

fn string(fields: &Json, name: &str) -> String {
    text(field(fields, name)).to_owned()
}

fn strings(fields: &Json, name: &str) -> Vec<String> {
    let items = items(field(fields, name)).iter();
    items.map(|item| text(item).to_owned()).collect()
}

fn optional_string(fields: &Json, name: &str) -> Option<String> {
    field(fields, name).as_str().map(str::to_owned)
}

fn optional_object(fields: &Json, name: &str) -> Option<Map> {
    field(fields, name).as_object().cloned()
}
