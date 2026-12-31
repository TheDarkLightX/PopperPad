//! Ed25519 public keys and signatures.

use crate::codec::canonical_hash;
use crate::error::{Error, Result};
use crate::json::Json;
use crate::object;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};

/// The identity of a market verifier's public key.
pub fn ed25519_verifier_ref(public_key: &[u8]) -> Result<String> {
    Ok(public_key_ref(
        "market-verifier-key/v1",
        &public_key_bytes(public_key)?,
    ))
}

pub(crate) fn public_key_bytes(public_key: &[u8]) -> Result<[u8; 32]> {
    public_key
        .try_into()
        .map_err(|_| Error::value("Ed25519 public key must be exactly 32 bytes"))
}

pub(crate) fn signature_bytes(signature: &[u8]) -> Result<[u8; 64]> {
    signature
        .try_into()
        .map_err(|_| Error::value("Ed25519 signature must be exactly 64 bytes"))
}

/// The same key has another identity in every domain.
pub(crate) fn public_key_ref(domain: &str, public_key: &[u8; 32]) -> String {
    let key = object! {"algorithm" => "ed25519", "public_key_hex" => hex::encode(public_key)};
    exact_hash(domain, &key)
}

/// The hash of a value without floats, under a domain that is a constant of this crate.
pub(crate) fn exact_hash(domain: &str, value: &Json) -> String {
    canonical_hash(domain, value).expect("a valid domain, and a value without floats")
}

/// Whether the reference accepts the signature. It asks OpenSSL.
///
/// OpenSSL and `verify` both compute `R` without clearing the cofactor and compare its bytes, and both take keys of
/// small order and unusual encodings of keys. `verify_strict` refuses such keys.
#[must_use]
pub fn verify_ed25519_signature(public_key: &[u8], signature: &[u8], message: &[u8]) -> bool {
    let (Ok(public_key), Ok(signature)) = (public_key.try_into(), signature.try_into()) else {
        return false;
    };
    let signature = Signature::from_bytes(signature);
    VerifyingKey::from_bytes(public_key).is_ok_and(|key| key.verify(message, &signature).is_ok())
}
