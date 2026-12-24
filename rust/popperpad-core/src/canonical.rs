//! The byte-compatible v1 JSON format of existing pads. It may hold finite floats.

use crate::codec::sha256_bytes;
use crate::error::Result;
use crate::json::{dumps, Json, Layout};

pub fn canonical_json_bytes(value: &Json) -> Result<Vec<u8>> {
    let mut encoded = dumps(value, Layout::Canonical)?;
    encoded.push('\n');
    Ok(encoded.into_bytes())
}

pub fn stable_sha256(value: &Json) -> Result<String> {
    Ok(sha256_bytes(&canonical_json_bytes(value)?))
}
