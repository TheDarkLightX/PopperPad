//! Strict, bounded reading of one JSON request per line, and the line that answers it.
//!
//! A request must be the canonical bytes of its value. Everything else gets a committed answer that says why. The
//! loop over standard input and output belongs to a shell, and the adapter that answers a request is an argument.

use crate::adapter_protocol::{
    build_boundary_failure_response, require_sha256_ref, AdapterBinding, AdapterOperation,
    AdapterRequest, AdapterResponse, ExecutionContext, InvalidInput, InvalidInputCode,
    RequestFields, ADAPTER_PROTOCOL_VERSION, REQUEST_SCHEMA,
};
use crate::codec::sha256_bytes;
use crate::error::{Error, Result};
use crate::json::{
    decode_utf8, dumps, loads, parse_int, raw_decode_with, Build, Json, Layout, Map,
};
use crate::pyrepr::{repr, repr_points, repr_str};
use sha2::{Digest, Sha256};

pub const MAX_REQUEST_BYTES: usize = 1_048_576;
pub const MAX_REQUEST_DEPTH: usize = 64;

const REQUEST_FIELDS: [&str; 10] = [
    "binding_hash",
    "case_id",
    "command",
    "execution_context",
    "expected_pre_state_hash",
    "operation",
    "protocol_version",
    "request_id",
    "schema",
    "state",
];
const EXECUTION_CONTEXT_FIELDS: [&str; 2] = ["now_epoch_s", "time_class"];

/// Why a line is not a request: Python's `StrictJSONParseError`, which is always about `$`, and
/// `RequestValidationError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: InvalidInputCode,
    pub field_path: &'static str,
    pub detail: String,
}

/// What reading a line gives.
pub type Read<T> = std::result::Result<T, Refusal>;

impl Refusal {
    fn new(code: InvalidInputCode, field_path: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            field_path,
            detail: detail.into(),
        }
    }

    fn schema(field_path: &'static str, detail: impl Into<String>) -> Self {
        Self::new(InvalidInputCode::SchemaMismatch, field_path, detail)
    }

    fn not_canonical(detail: impl Into<String>) -> Self {
        Self::new(InvalidInputCode::NonCanonicalJson, "$", detail)
    }
}

/// Refuses floats, constants and repeated keys as soon as they are read, and remembers which it was.
///
/// Python text may hold half of a surrogate pair, and the refusal of one names its place in the canonical text. A
/// `String` cannot hold it. So this reader keeps every text as its UTF-8 bytes, half a pair being three of them,
/// with one character for each byte. Such texts are equal, sort and are escaped as the originals are.
struct Strict {
    refused: Option<InvalidInputCode>,
}

impl Strict {
    fn refuse<T>(&mut self, code: InvalidInputCode, detail: String) -> Result<T> {
        self.refused = Some(code);
        Err(Error::new("StrictJSONParseError", detail))
    }
}

impl Build for Strict {
    type Value = Json;

    fn null(&mut self) -> Json {
        Json::Null
    }

    fn boolean(&mut self, value: bool) -> Json {
        value.into()
    }

    fn integer(&mut self, literal: &str) -> Result<Json> {
        parse_int(literal).map(Json::Int)
    }

    fn float(&mut self, literal: &str) -> Result<Json> {
        self.refuse(
            InvalidInputCode::FloatNotAllowed,
            format!("floating-point JSON value is not allowed: {literal}"),
        )
    }

    fn constant(&mut self, literal: &str) -> Result<Json> {
        self.float(literal)
    }

    fn string(&mut self, text: String) -> Json {
        text.into()
    }

    fn array(&mut self, items: Vec<Json>) -> Json {
        Json::Array(items)
    }

    fn object(&mut self, pairs: Vec<(String, Json)>) -> Result<Json> {
        let mut map = Map::with_capacity(pairs.len());
        for (key, value) in pairs {
            if map.contains_key(&key) {
                let shown = repr_points(code_points(&bytes_of(&key)).into_iter());
                return self.refuse(
                    InvalidInputCode::DuplicateJsonKey,
                    format!("duplicate key {shown}"),
                );
            }
            map.insert(key, value);
        }
        Ok(map.into())
    }

    fn text(&mut self, text: String, halves: &[(usize, u32)]) -> String {
        let mut bytes = text.into_bytes();
        for &(at, half) in halves {
            // U+FFFD, which stands for the half, takes three bytes as well.
            for (byte, shift) in bytes[at..at + 3].iter_mut().zip([12, 6, 0]) {
                *byte = 0x80 | (half >> shift & 0x3f) as u8;
            }
            bytes[at] |= 0xe0;
        }
        bytes.into_iter().map(char::from).collect()
    }
}

/// The bytes that a [`Strict`] text stands for.
fn bytes_of(text: &str) -> Vec<u8> {
    text.chars()
        .filter_map(|character| u8::try_from(character).ok())
        .collect()
}

/// Decodes UTF-8 in which halves of surrogate pairs may occur.
fn code_points(mut bytes: &[u8]) -> Vec<u32> {
    let mut points = Vec::new();
    while let Some((&first, rest)) = bytes.split_first() {
        let (following, mask) = match first {
            0..=0x7f => (0, 0x7f),
            0x80..=0xdf => (1, 0x1f),
            0xe0..=0xef => (2, 0x0f),
            _ => (3, 0x07),
        };
        let (following, rest) = rest.split_at(following);
        points.push(
            following
                .iter()
                .fold(u32::from(first & mask), |code, byte| {
                    code << 6 | u32::from(byte & 0x3f)
                }),
        );
        bytes = rest;
    }
    points
}

/// The text of Python's `UnicodeEncodeError` for the first halves of surrogate pairs, if there are any.
fn encoding_problem(points: &[u32]) -> Option<String> {
    let is_half = |code: &u32| (0xd800..0xe000).contains(code);
    let start = points.iter().position(is_half)?;
    let length = points[start..]
        .iter()
        .take_while(|code| is_half(code))
        .count();
    let place = if length == 1 {
        format!("character '\\u{:04x}' in position {start}", points[start])
    } else {
        format!("characters in position {start}-{}", start + length - 1)
    };
    Some(format!(
        "'utf-8' codec can't encode {place}: surrogates not allowed"
    ))
}

/// Whether more than [`MAX_REQUEST_DEPTH`] arrays and objects are open at once. It looks at the text alone, before
/// anything is parsed.
fn nested_too_deeply(text: &str) -> bool {
    let (mut depth, mut quoted) = (0_isize, false);
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\\' => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => {
                depth += 1;
                if depth > MAX_REQUEST_DEPTH as isize {
                    return true;
                }
            }
            b']' | b'}' if !quoted => depth -= 1,
            _ => {}
        }
    }
    false
}

/// Python's `str.isspace` for one character.
fn is_space(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\x1c'..='\x1f')
}

/// The value of bytes that are its canonical JSON, without the newline that ends canonical files.
pub fn parse_canonical_json(data: &[u8]) -> Read<Json> {
    let text = decode_utf8(data).map_err(|error| {
        Refusal::new(
            InvalidInputCode::InvalidUtf8,
            "$",
            format!("non-utf-8 input: {error}"),
        )
    })?;
    if text.is_empty() {
        return Err(Refusal::not_canonical("empty input"));
    }
    if nested_too_deeply(text) {
        return Err(Refusal::not_canonical(format!(
            "nested more than {MAX_REQUEST_DEPTH} levels deep"
        )));
    }
    let mut strict = Strict { refused: None };
    let (value, end) =
        raw_decode_with(text, &mut strict).map_err(|error| match strict.refused {
            Some(code) => Refusal::new(code, "$", error.message),
            None if error.class == "JSONDecodeError" => {
                Refusal::not_canonical(format!("invalid json: {error}"))
            }
            None => Refusal::not_canonical(format!("invalid json value: {error}")),
        })?;
    if !text[end..].chars().all(is_space) {
        return Err(Refusal::not_canonical("trailing content after json value"));
    }
    let canonical = bytes_of(&dumps(&value, Layout::Canonical).expect("a value without floats"));
    if canonical == data {
        return Ok(loads(text).expect("text that was just read"));
    }
    Err(Refusal::not_canonical(
        match encoding_problem(&code_points(&canonical)) {
            Some(problem) => format!("value is outside canonical unicode JSON: {problem}"),
            None => {
                "input is not canonical JSON (byte encoding differs from canonical form)".to_owned()
            }
        },
    ))
}

/// Canonical JSON bytes without the final newline.
pub fn serialize_json(value: &Json) -> Result<Vec<u8>> {
    dumps(value, Layout::Canonical).map(String::into_bytes)
}

/// Answers one line, without its line ending. `apply` is the adapter that `binding` names, with its profile.
pub fn process_line(
    line: &[u8],
    binding: &AdapterBinding,
    apply: impl FnOnce(&AdapterRequest) -> Result<AdapterResponse>,
) -> Result<Vec<u8>> {
    match read_request(line) {
        Ok(request) => serialize_json(&apply(&request)?.as_json()),
        Err(refusal) => refuse(binding, refusal, &sha256_bytes(line)),
    }
}

/// The request on one line, or why there is none.
pub fn read_request(line: &[u8]) -> Read<AdapterRequest> {
    if line.len() > MAX_REQUEST_BYTES {
        return Err(Refusal::new(
            InvalidInputCode::InputTooLarge,
            "$",
            format!(
                "request is {} bytes; maximum is {MAX_REQUEST_BYTES}",
                line.len()
            ),
        ));
    }
    match parse_canonical_json(line)? {
        Json::Object(fields) => build_request(fields),
        _ => Err(Refusal::not_canonical("request must be a JSON object")),
    }
}

/// Checks the fields in the reference's order. The headers stay as the caller sent them.
fn build_request(mut fields: Map) -> Read<AdapterRequest> {
    require_exact_fields(&fields, &REQUEST_FIELDS, "$")?;
    let mut take = |name: &str| fields.swap_remove(name).unwrap_or(Json::Null);

    let request_id = non_empty_text(take("request_id"))
        .ok_or_else(|| Refusal::schema("$.request_id", "request_id must be a non-empty string"))?;
    let case_id = non_empty_text(take("case_id"))
        .ok_or_else(|| Refusal::schema("$.case_id", "case_id must be a non-empty string"))?;
    let schema = header(take("schema"), REQUEST_SCHEMA, "$.schema", "schema")?;
    let protocol_version = header(
        take("protocol_version"),
        ADAPTER_PROTOCOL_VERSION,
        "$.protocol_version",
        "protocol_version",
    )?;
    let binding_hash = sha256_ref(
        take("binding_hash"),
        InvalidInputCode::BindingMismatch,
        "$.binding_hash",
        "binding_hash",
    )?;
    let operation = text(take("operation"))
        .ok_or_else(|| Refusal::schema("$.operation", "operation must be a string"))?;
    let operation = AdapterOperation::parse(&operation).ok_or_else(|| {
        Refusal::schema(
            "$.operation",
            format!("{} is not a valid AdapterOperation", repr_str(&operation)),
        )
    })?;
    let Json::Object(state) = take("state") else {
        return Err(Refusal::new(
            InvalidInputCode::AbstractStateOutOfDomain,
            "$.state",
            "state must be a JSON object",
        ));
    };
    let command = read_command(take("command"), operation)?;
    let execution_context = read_execution_context(take("execution_context"))?;
    let expected_pre_state_hash = sha256_ref(
        take("expected_pre_state_hash"),
        InvalidInputCode::PreStateHashMismatch,
        "$.expected_pre_state_hash",
        "expected_pre_state_hash",
    )?;
    Ok(AdapterRequest::new(RequestFields {
        schema,
        protocol_version,
        request_id,
        case_id,
        binding_hash,
        operation,
        state,
        command,
        execution_context,
        expected_pre_state_hash,
    })
    .expect("every field was checked above"))
}

fn read_command(command: Json, operation: AdapterOperation) -> Read<Option<Map>> {
    let problem = match (command, operation) {
        (Json::Object(command), AdapterOperation::Step) => return Ok(Some(command)),
        (Json::Null, AdapterOperation::ValidateState) => return Ok(None),
        (Json::Null, AdapterOperation::Step) => "step operation requires a command",
        (Json::Object(_), AdapterOperation::ValidateState) => {
            "validate_state operation requires a null command"
        }
        _ => "command must be null or a JSON object",
    };
    Err(Refusal::new(
        InvalidInputCode::AbstractCommandOutOfDomain,
        "$.command",
        problem,
    ))
}

fn read_execution_context(context: Json) -> Read<ExecutionContext> {
    let Json::Object(mut fields) = context else {
        return Err(Refusal::schema(
            "$.execution_context",
            "execution_context must be a JSON object",
        ));
    };
    require_exact_fields(&fields, &EXECUTION_CONTEXT_FIELDS, "$.execution_context")?;
    let mut take = |name: &str| fields.swap_remove(name).unwrap_or(Json::Null);
    let time_class = text(take("time_class")).ok_or_else(|| {
        Refusal::schema(
            "$.execution_context.time_class",
            "execution_context.time_class must be a string",
        )
    })?;
    let Json::Int(now_epoch_s) = take("now_epoch_s") else {
        return Err(Refusal::schema(
            "$.execution_context.now_epoch_s",
            "execution_context.now_epoch_s must be an integer",
        ));
    };
    ExecutionContext::new(time_class, now_epoch_s)
        .map_err(|error| Refusal::schema("$.execution_context", error.message))
}

fn text(value: Json) -> Option<String> {
    match value {
        Json::Str(text) => Some(text),
        _ => None,
    }
}

fn non_empty_text(value: Json) -> Option<String> {
    text(value).filter(|text| !text.is_empty())
}

/// A text field that has only one valid value.
fn header(value: Json, expected: &str, field_path: &'static str, name: &str) -> Read<String> {
    let value = text(value)
        .ok_or_else(|| Refusal::schema(field_path, format!("{name} must be a string")))?;
    if value == expected {
        return Ok(value);
    }
    Err(Refusal::schema(
        field_path,
        format!("{name} must be {expected}, got {}", repr_str(&value)),
    ))
}

fn sha256_ref(
    value: Json,
    code: InvalidInputCode,
    field_path: &'static str,
    name: &str,
) -> Read<String> {
    let value = text(value).unwrap_or_default();
    require_sha256_ref(&value, name)
        .map_err(|error| Refusal::new(code, field_path, error.message))?;
    Ok(value)
}

/// `expected` is sorted.
fn require_exact_fields(fields: &Map, expected: &[&str], field_path: &'static str) -> Read<()> {
    let mut unknown: Vec<&str> = (fields.keys().map(String::as_str))
        .filter(|name| !expected.contains(name))
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        return Err(Refusal::new(
            InvalidInputCode::UnknownField,
            field_path,
            format!("unknown fields: {}", repr(&unknown.into())),
        ));
    }
    let missing: Vec<&str> = (expected.iter().copied())
        .filter(|name| !fields.contains_key(*name))
        .collect();
    if !missing.is_empty() {
        return Err(Refusal::schema(
            field_path,
            format!("missing required fields: {}", repr(&missing.into())),
        ));
    }
    Ok(())
}

/// The committed answer to a line that is no request.
fn refuse(binding: &AdapterBinding, refusal: Refusal, input_bytes_hash: &str) -> Result<Vec<u8>> {
    let invalid = InvalidInput::new(refusal.code, refusal.field_path, refusal.detail)?;
    let response = build_boundary_failure_response(binding.hash()?, input_bytes_hash, &invalid)?;
    serialize_json(&response.as_json())
}

/// The answer to a record that is too long to keep, once [`OversizedPayload`] has hashed it.
pub fn oversized_answer(binding: &AdapterBinding, input_bytes_hash: &str) -> Result<Vec<u8>> {
    let refusal = Refusal::new(
        InvalidInputCode::InputTooLarge,
        "$",
        format!("request exceeds {MAX_REQUEST_BYTES} bytes"),
    );
    refuse(binding, refusal, input_bytes_hash)
}

/// Removes one line feed and the carriage return that may precede it.
#[must_use]
pub fn strip_jsonl_delimiter(line: &[u8]) -> &[u8] {
    match line.strip_suffix(b"\n") {
        Some(payload) => payload.strip_suffix(b"\r").unwrap_or(payload),
        None => line,
    }
}

/// Hashes a record that is too long to keep, without its delimiter, from chunks that each end at a line feed at the
/// latest.
#[derive(Debug, Clone, Default)]
pub struct OversizedPayload {
    digest: Sha256,
    /// The last chunk ended with a carriage return. The next one says whether it belongs to the delimiter.
    pending_cr: bool,
}

impl OversizedPayload {
    /// Adds a chunk, and says whether the record ends with it.
    pub fn add(&mut self, chunk: &[u8]) -> bool {
        if std::mem::take(&mut self.pending_cr) {
            if chunk.starts_with(b"\n") {
                return true;
            }
            self.digest.update(b"\r");
        }
        if chunk.ends_with(b"\n") {
            self.digest.update(strip_jsonl_delimiter(chunk));
            return true;
        }
        let kept = chunk.strip_suffix(b"\r");
        self.pending_cr = kept.is_some();
        self.digest.update(kept.unwrap_or(chunk));
        false
    }

    /// The hash of the whole payload, once the record or the input has ended.
    #[must_use]
    pub fn hash(mut self) -> String {
        if self.pending_cr {
            self.digest.update(b"\r");
        }
        format!("sha256:{}", hex::encode(self.digest.finalize()))
    }
}
