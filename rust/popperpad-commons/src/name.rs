//! Names that nobody hands out: a person is a public key, a record is the hash of its bytes.

use crate::value::bad;
use popperpad_core::{Json, Result};
use sha2::{Digest, Sha256};
use std::fmt::{Debug, Display, Formatter};

/// A person's Ed25519 public key, written as 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(pub [u8; 32]);

/// The SHA-256 of a record, written as `sha256:` and 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ref(pub [u8; 32]);

/// 32 bytes from exactly 64 lowercase hexadecimal digits.
pub fn bytes32(text: &str) -> Result<[u8; 32]> {
    let mut out = [0; 32];
    let exact = text.len() == 64 && !text.bytes().any(|byte| byte.is_ascii_uppercase());
    if !exact || hex::decode_to_slice(text, &mut out).is_err() {
        return bad("expected 64 lowercase hexadecimal digits");
    }
    Ok(out)
}

impl Key {
    pub fn parse(text: &str) -> Result<Self> {
        bytes32(text).map(Self)
    }
}

impl Ref {
    pub fn parse(text: &str) -> Result<Self> {
        match text.strip_prefix("sha256:") {
            Some(digits) => bytes32(digits).map(Self),
            None => bad("a reference begins with sha256:"),
        }
    }

    /// The name of these bytes.
    #[must_use]
    pub fn of(data: &[u8]) -> Self {
        Self(Sha256::digest(data).into())
    }
}

impl Display for Key {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.write_str(&hex::encode(self.0))
    }
}

impl Display for Ref {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        write!(out, "sha256:{}", hex::encode(self.0))
    }
}

impl Debug for Key {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        write!(out, "Key({})", hex::encode(&self.0[..4]))
    }
}

impl Debug for Ref {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        write!(out, "Ref({})", hex::encode(&self.0[..4]))
    }
}

impl From<Key> for Json {
    fn from(key: Key) -> Self {
        Self::Str(key.to_string())
    }
}

impl From<Ref> for Json {
    fn from(name: Ref) -> Self {
        Self::Str(name.to_string())
    }
}
