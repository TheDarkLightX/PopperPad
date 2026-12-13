#![forbid(unsafe_code)]

mod bundle;
#[cfg(not(target_arch = "wasm32"))]
mod lean;
#[cfg(not(target_arch = "wasm32"))]
pub use lean::{check_public_term, LeanReplay, MAX_TERM_BYTES};
pub mod provenance;
mod receipt;
mod science;
mod status;

pub use bundle::{
    inspect, Acquisition, Bundle, Citation, Claim, ReadReport, ReadRequest, MAX_MANIFEST_BYTES,
    MAX_PAYLOAD_BYTES,
};
pub use receipt::{ReceiptEvidence, ReceiptPolicy};
pub use science::{covers_ordered, Interval};
pub use status::{decide, Checks, Decision, Reason, Status, CHECK_COUNT, REFUSALS};

use ed25519_dalek::{Signature, VerifyingKey};
use popperpad_core::canonical_json_bytes;
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;

fn fields(value: &Value, names: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == names.len() && names.iter().all(|name| object.contains_key(*name))
    })
}

fn is_ref(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|suffix| suffix.len() == 2 * 32 && suffix.bytes().all(lowercase_hex))
}

fn string_ref(value: &Value) -> Option<&str> {
    value.as_str().filter(|reference| is_ref(reference))
}

fn lowercase_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn decode_hex<const LENGTH: usize>(value: &str) -> Option<[u8; LENGTH]> {
    if value.len() != 2 * LENGTH || !value.bytes().all(lowercase_hex) {
        return None;
    }
    let mut result = [0; LENGTH];
    hex::decode_to_slice(value, &mut result).ok()?;
    Some(result)
}

fn verify(public_key: &[u8; 32], signature: &[u8; 64], message: &[u8]) -> bool {
    VerifyingKey::from_bytes(public_key).is_ok_and(|key| {
        key.verify_strict(message, &Signature::from_bytes(signature))
            .is_ok()
    })
}

// CPython's pinned reference runs with this recursion ceiling. Its JSON
// decoding and canonical conversion consume at least one frame per container.
pub const MAX_JSON_DEPTH: usize = 1_000;

fn parse_json<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, serde_json::Error> {
    let mut depth = 0_usize;
    let mut in_string = false;
    let mut escaped = false;
    for &byte in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else {
            match byte {
                b'"' => in_string = true,
                b'[' | b'{' => {
                    depth += 1;
                    if depth > MAX_JSON_DEPTH {
                        return Err(serde_json::Error::io(std::io::Error::other(
                            "JSON nesting exceeds reference ceiling",
                        )));
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    decode_json(bytes)
}

fn decode_json<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    deserializer.disable_recursion_limit();
    let parsed = T::deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(parsed)
}

// In arbitrary-precision mode serde_json encodes a number as a specially
// named map entry in its Value visitor. Canonical PopperPad maps may use that
// name literally. Decode their map and array containers explicitly.
const SERDE_NUMBER_KEY: &[u8] = br#""$serde_json::private::Number""#;

fn parse_object(bytes: &[u8]) -> Option<Value> {
    let value = if bytes
        .windows(SERDE_NUMBER_KEY.len())
        .any(|window| window == SERDE_NUMBER_KEY)
    {
        let raw: &RawValue = parse_json(bytes).ok()?;
        parse_literal_maps(raw).ok()?
    } else {
        parse_json(bytes).ok()?
    };
    value.is_object().then_some(value)
}

fn parse_literal_maps(raw: &RawValue) -> Result<Value, serde_json::Error> {
    let bytes = raw.get().as_bytes();
    match bytes.first() {
        Some(b'{') => {
            let entries: BTreeMap<String, &RawValue> = decode_json(bytes)?;
            entries
                .into_iter()
                .map(|(key, value)| Ok((key, parse_literal_maps(value)?)))
                .collect::<Result<serde_json::Map<_, _>, _>>()
                .map(Value::Object)
        }
        Some(b'[') => {
            let items: Vec<&RawValue> = decode_json(bytes)?;
            items
                .into_iter()
                .map(parse_literal_maps)
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        _ => decode_json(bytes),
    }
}

fn canonical_object(bytes: &[u8]) -> Option<Value> {
    let value = parse_object(bytes)?;
    if canonical_json_bytes(&value).ok()?.as_slice() == bytes {
        Some(value)
    } else {
        None
    }
}

fn sorted_refs(value: &Value) -> Option<Vec<String>> {
    let refs: Vec<_> = value
        .as_array()?
        .iter()
        .map(|item| string_ref(item).map(str::to_owned))
        .collect::<Option<_>>()?;
    refs.windows(2)
        .all(|pair| pair[0] < pair[1])
        .then_some(refs)
}

pub fn inspect_json(request: &[u8]) -> Result<String, serde_json::Error> {
    let request: ReadRequest = parse_json(request)?;
    serde_json::to_string(&inspect(request))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn check_bundle(request: &[u8]) -> Result<String, wasm_bindgen::JsError> {
    inspect_json(request).map_err(Into::into)
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(10)] // Nine outcome bits plus the terminating iteration.
    fn status_precedence() {
        let flags: [bool; CHECK_COUNT] = kani::any();
        let expected = match flags.iter().position(|passed| !passed) {
            Some(bit @ 0..=6) => Decision {
                status: Status::Refused,
                reason: REFUSALS[bit],
            },
            Some(7) => Decision {
                status: Status::Missing,
                reason: Reason::DependencyMissing,
            },
            Some(8) => Decision {
                status: Status::Provisional,
                reason: Reason::ReplayNotPerformed,
            },
            _ => Decision {
                status: Status::Exact,
                reason: Reason::ReplayVerified,
            },
        };
        assert_eq!(decide(Checks::from_vector(flags)), expected);
    }

    // Two intervals are necessary for internal gaps, overlap and inversion.
    // Four endpoints are necessary for two nonempty pieces with a gap.
    const PIECES: usize = 2;
    const ENDPOINT: u8 = 3;

    #[kani::proof]
    #[kani::unwind(5)] // Four endpoint positions plus loop termination.
    fn ordered_coverage() {
        let low: u8 = kani::any();
        let high: u8 = kani::any();
        let endpoints: [u8; PIECES * 2] = kani::any();
        let len: usize = kani::any();
        kani::assume(low <= ENDPOINT && high <= ENDPOINT && len <= PIECES);
        kani::assume(endpoints.iter().all(|p| *p <= ENDPOINT));
        let pieces = [
            Interval {
                start: endpoints[0],
                end: endpoints[1],
            },
            Interval {
                start: endpoints[2],
                end: endpoints[3],
            },
        ];
        let parts = &pieces[..len];
        let mut expansion = [0; ENDPOINT as usize * PIECES];
        let mut size = 0;
        let mut positive = true;
        for p in parts {
            positive &= p.start < p.end;
            for x in p.start..p.end {
                expansion[size] = x;
                size += 1;
            }
        }
        let expected = positive
            && low <= high
            && size == usize::from(high.saturating_sub(low))
            && (low..high)
                .enumerate()
                .all(|(i, rank)| expansion[i] == rank);
        assert_eq!(covers_ordered(&low, &high, parts), expected);
    }
}
