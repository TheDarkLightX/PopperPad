//! Names that nobody hands out: a person is the hash of two public keys, a record is the hash of its bytes.

use crate::value::bad;
use popperpad_core::codec::domain_frame;
use popperpad_core::{Json, Result};
use sha2::{Digest, Sha256};
use std::fmt::{Debug, Display, Formatter};

/// Stands before the two keys when they are hashed, so that no other hash of this program can be taken for a name.
pub const DOMAIN: &str = "popperpad/commons/name/1";

/// A person: the hash of their two public keys, written as 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(pub [u8; 32]);

/// The two public keys behind a name, written one after the other as 128 hexadecimal digits.
///
/// The first signs every line. A quantum computer could find its private half, so the second one, which rests on
/// SHA-256 alone, signs from time to time for everything said before (see [`crate::bind`]). Both are in the name, so
/// that neither can be exchanged later.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    /// Ed25519.
    pub line: [u8; 32],
    /// SLH-DSA-SHA2-128s.
    pub bind: [u8; 32],
}

/// The SHA-256 of a record, written as `sha256:` and 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ref(pub [u8; 32]);

/// 32 bytes from exactly 64 lowercase hexadecimal digits.
pub fn bytes32(text: &str) -> Result<[u8; 32]> {
    exact(text)
}

/// `N` bytes from exactly two lowercase hexadecimal digits for each.
pub(crate) fn exact<const N: usize>(text: &str) -> Result<[u8; N]> {
    let mut out = [0; N];
    let exact = text.len() == 2 * N && !text.bytes().any(|byte| byte.is_ascii_uppercase());
    if !exact || hex::decode_to_slice(text, &mut out).is_err() {
        return bad(format!("expected {} lowercase hexadecimal digits", 2 * N));
    }
    Ok(out)
}

impl Key {
    pub fn parse(text: &str) -> Result<Self> {
        bytes32(text).map(Self)
    }
}

impl Keys {
    /// The only name that these two keys can have.
    #[must_use]
    pub fn name(&self) -> Key {
        let framed = domain_frame(DOMAIN, &self.bytes()).expect("a short domain without zeros");
        Key(Sha256::digest(framed).into())
    }

    pub fn parse(text: &str) -> Result<Self> {
        let both: [u8; 64] = exact(text)?;
        let (line, bind) = both.split_at(32);
        Ok(Self {
            line: line.try_into().expect("half of 64 bytes"),
            bind: bind.try_into().expect("half of 64 bytes"),
        })
    }

    fn bytes(&self) -> [u8; 64] {
        std::array::from_fn(|i| {
            if i < 32 {
                self.line[i]
            } else {
                self.bind[i - 32]
            }
        })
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

impl Display for Keys {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        out.write_str(&hex::encode(self.bytes()))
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

impl Debug for Keys {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        write!(out, "Keys({})", hex::encode(&self.name().0[..4]))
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

impl From<Keys> for Json {
    fn from(keys: Keys) -> Self {
        Self::Str(keys.to_string())
    }
}

impl From<Ref> for Json {
    fn from(name: Ref) -> Self {
        Self::Str(name.to_string())
    }
}
