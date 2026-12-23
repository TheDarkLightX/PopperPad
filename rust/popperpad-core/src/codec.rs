//! The integer-only canonical JSON profile, and hashes under an explicit domain.

use crate::error::{Error, Result};
use crate::json::{dumps, Json, Layout};
use crate::values::freeze_json;
use sha2::{Digest, Sha256};

pub const CANONICAL_JSON_VERSION: &str = "popperpad-json-int-v2";
const DOMAIN_PREFIX: &[u8] = b"PopperPad\0";

pub fn canonical_json_bytes(value: &Json) -> Result<Vec<u8>> {
    let mut encoded = dumps(&freeze_json(value)?, Layout::Canonical)?;
    encoded.push('\n');
    Ok(encoded.into_bytes())
}

#[must_use]
pub fn sha256_bytes(data: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(data)))
}

pub fn domain_frame(domain: &str, data: &[u8]) -> Result<Vec<u8>> {
    if domain.is_empty() || domain.contains('\0') {
        return Err(Error::value("domain must be a non-empty NUL-free string"));
    }
    let length = u16::try_from(domain.len())
        .map_err(|_| Error::value("domain must encode to at most 65535 bytes"))?;
    Ok([
        DOMAIN_PREFIX,
        &length.to_be_bytes(),
        domain.as_bytes(),
        data,
    ]
    .concat())
}

pub fn domain_sha256(domain: &str, data: &[u8]) -> Result<String> {
    Ok(sha256_bytes(&domain_frame(domain, data)?))
}

pub fn canonical_hash(domain: &str, value: &Json) -> Result<String> {
    domain_sha256(domain, &canonical_json_bytes(value)?)
}
