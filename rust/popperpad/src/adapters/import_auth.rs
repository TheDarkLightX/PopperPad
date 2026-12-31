//! Which of a bundle's signatures are from keys that the reader trusts.

use popperpad_core::imports::{
    bundle_signature_message, AuthenticatedBundleSignatures, BundleSignature, TrustPolicy,
};
use popperpad_core::result::Reject;
use popperpad_core::verifier::verify_ed25519_signature;
use popperpad_core::{BigInt, Result};

/// Every signature must be good and from a trusted key, and there must be as many as the policy asks for.
pub fn authenticate_bundle_signatures(
    unsigned_bundle_root: &str,
    signatures: &[BundleSignature],
    policy: &TrustPolicy,
) -> Result<std::result::Result<AuthenticatedBundleSignatures, Reject>> {
    let policy = policy.fields();
    let message = bundle_signature_message(unsigned_bundle_root)?;
    let mut admitted: Vec<String> = Vec::new();
    for signature in signatures {
        let key_id = signature.key_id();
        let refused = |code: &str| Ok(Err(Reject::new(code).with("key_id", key_id)));
        if admitted.iter().any(|known| known == key_id) {
            return refused("DUPLICATE_SIGNATURE");
        }
        let trusted = policy.trusted_signers.iter();
        let Some(trusted) = trusted.clone().find(|signer| signer.key_id() == key_id) else {
            return refused("UNKNOWN_SIGNER");
        };
        if signature.algorithm() != trusted.algorithm() {
            return refused("SIGNATURE_ALGORITHM_MISMATCH");
        }
        if !verify_ed25519_signature(trusted.public_key(), signature.signature(), &message) {
            return refused("INVALID_SIGNATURE");
        }
        admitted.push(key_id.to_owned());
    }
    if policy.require_signatures && BigInt::from(admitted.len()) < policy.minimum_signatures {
        return Ok(Err(Reject::new("SIGNATURE_THRESHOLD_NOT_MET")
            .with("required", policy.minimum_signatures.clone())
            .with("admitted", admitted.len())));
    }
    admitted.sort_unstable();
    AuthenticatedBundleSignatures::new(unsigned_bundle_root.to_owned(), admitted).map(Ok)
}
