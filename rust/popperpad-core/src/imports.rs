//! Whether one signed bundle may enter a pad under the local trust policy.

use crate::codec::{canonical_json_bytes, domain_frame};
use crate::ed25519_keys::require_holder;
use crate::error::{Error, Result};
use crate::object;
use crate::refs::{closed_text, is_ref};
use crate::result::{Committed, Decision, Reject};
use crate::verifier::{exact_hash, public_key_bytes, public_key_ref, signature_bytes};
use crate::verifier_receipts::{
    is_sorted_unique, require_ref, require_ref_list, require_sorted, TrustedVerifierV1,
};
use num_bigint::BigInt;
use num_traits::Signed;
use std::convert::Infallible;

const BUNDLE_SIGNATURE_DOMAIN: &str = "bundle-import-signature/v1";
const BUNDLE_SIGNER_KEY_DOMAIN: &str = "bundle-import-signer-key/v1";
const BUNDLE_IMPORT_POLICY_DOMAIN: &str = "bundle-import-policy/v1";
const SIGNATURE_STATEMENT_SCHEMA: &str = "popperpad/bundle-signature-statement/v1";

closed_text!(SignatureAlgorithm { Ed25519 = "ed25519" });
closed_text!(ImportTruthMode {
    Quarantined = "quarantined",
    TrustedReceipt = "trusted_receipt",
});
closed_text!(ImportAuthorityScope {
    Quarantined = "import_quarantined",
    TrustedReceipt = "import_trusted_receipt",
});

fn require_texts(field: &str, values: &[String]) -> Result<()> {
    if values.iter().any(String::is_empty) {
        return Err(Error::wrong_type(format!(
            "{field} must be a tuple of non-empty strings"
        )));
    }
    require_sorted(field, values)
}

pub fn bundle_signer_ref(_: SignatureAlgorithm, public_key: &[u8]) -> Result<String> {
    Ok(public_key_ref(
        BUNDLE_SIGNER_KEY_DOMAIN,
        &public_key_bytes(public_key)?,
    ))
}

/// The bytes a publisher signs.
pub fn bundle_signature_message(unsigned_bundle_root: &str) -> Result<Vec<u8>> {
    require_ref("unsigned_bundle_root", unsigned_bundle_root)?;
    let statement = canonical_json_bytes(&object! {
        "schema" => SIGNATURE_STATEMENT_SCHEMA,
        "unsigned_bundle_root" => unsigned_bundle_root,
    })?;
    domain_frame(BUNDLE_SIGNATURE_DOMAIN, &statement)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedSigner {
    key_id: String,
    algorithm: SignatureAlgorithm,
    public_key: [u8; 32],
}

impl TrustedSigner {
    pub fn new(key_id: String, algorithm: SignatureAlgorithm, public_key: &[u8]) -> Result<Self> {
        let public_key = public_key_bytes(public_key)?;
        if key_id != public_key_ref(BUNDLE_SIGNER_KEY_DOMAIN, &public_key) {
            return Err(Error::value(
                "key_id does not identify the supplied public key",
            ));
        }
        require_holder(&public_key)?;
        Ok(Self {
            key_id,
            algorithm,
            public_key,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    #[must_use]
    pub const fn algorithm(&self) -> SignatureAlgorithm {
        self.algorithm
    }

    #[must_use]
    pub const fn public_key(&self) -> &[u8; 32] {
        &self.public_key
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleSignature {
    key_id: String,
    algorithm: SignatureAlgorithm,
    signature: [u8; 64],
}

impl BundleSignature {
    pub fn new(key_id: String, algorithm: SignatureAlgorithm, signature: &[u8]) -> Result<Self> {
        require_ref("key_id", &key_id)?;
        Ok(Self {
            key_id,
            algorithm,
            signature: signature_bytes(signature)?,
        })
    }

    #[must_use]
    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    #[must_use]
    pub const fn algorithm(&self) -> SignatureAlgorithm {
        self.algorithm
    }

    #[must_use]
    pub const fn signature(&self) -> &[u8; 64] {
        &self.signature
    }
}

/// The keys whose signatures of one unsigned bundle root the shell has verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedBundleSignatures {
    unsigned_bundle_root: String,
    signer_key_ids: Vec<String>,
}

impl AuthenticatedBundleSignatures {
    pub fn new(unsigned_bundle_root: String, signer_key_ids: Vec<String>) -> Result<Self> {
        require_ref("unsigned_bundle_root", &unsigned_bundle_root)?;
        require_ref_list("signer_key_ids", &signer_key_ids)?;
        Ok(Self {
            unsigned_bundle_root,
            signer_key_ids,
        })
    }

    #[must_use]
    pub fn unsigned_bundle_root(&self) -> &str {
        &self.unsigned_bundle_root
    }

    #[must_use]
    pub fn signer_key_ids(&self) -> &[String] {
        &self.signer_key_ids
    }
}

/// What the shell's adapters verified about where the bundle came from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerifiedImportProvenance {
    storage_adapters: Vec<String>,
    anchor_adapters: Vec<String>,
    receipt_refs: Vec<String>,
}

impl VerifiedImportProvenance {
    pub fn new(
        storage_adapters: Vec<String>,
        anchor_adapters: Vec<String>,
        receipt_refs: Vec<String>,
    ) -> Result<Self> {
        require_texts("storage_adapters", &storage_adapters)?;
        require_texts("anchor_adapters", &anchor_adapters)?;
        require_ref_list("receipt_refs", &receipt_refs)?;
        Ok(Self {
            storage_adapters,
            anchor_adapters,
            receipt_refs,
        })
    }

    #[must_use]
    pub fn storage_adapters(&self) -> &[String] {
        &self.storage_adapters
    }

    #[must_use]
    pub fn anchor_adapters(&self) -> &[String] {
        &self.anchor_adapters
    }

    #[must_use]
    pub fn receipt_refs(&self) -> &[String] {
        &self.receipt_refs
    }
}

/// The settings of a [`TrustPolicy`]. The defaults are strict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyFields {
    pub require_signatures: bool,
    pub require_bundle_root_match: bool,
    pub expected_bundle_root: Option<String>,
    pub expected_previous_bundle_refs: Option<Vec<String>>,
    pub trusted_signers: Vec<TrustedSigner>,
    pub minimum_signatures: BigInt,
    pub accept_adapters: Vec<String>,
    pub require_anchors: Vec<String>,
    pub trusted_verifiers: Vec<TrustedVerifierV1>,
    pub accept_verifier_versions: Vec<String>,
    pub accept_receipt_policy_hashes: Vec<String>,
    pub accept_toolchain_hashes: Vec<String>,
    pub truth_mode: ImportTruthMode,
}

impl Default for PolicyFields {
    fn default() -> Self {
        Self {
            require_signatures: true,
            require_bundle_root_match: true,
            expected_bundle_root: None,
            expected_previous_bundle_refs: None,
            trusted_signers: Vec::new(),
            minimum_signatures: 1.into(),
            accept_adapters: Vec::new(),
            require_anchors: Vec::new(),
            trusted_verifiers: Vec::new(),
            accept_verifier_versions: Vec::new(),
            accept_receipt_policy_hashes: Vec::new(),
            accept_toolchain_hashes: Vec::new(),
            truth_mode: ImportTruthMode::Quarantined,
        }
    }
}

/// The local, closed authority policy for one import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustPolicy(PolicyFields);

impl TrustPolicy {
    pub fn new(fields: PolicyFields) -> Result<Self> {
        if let Some(root) = &fields.expected_bundle_root {
            require_ref("expected_bundle_root", root)?;
        }
        if let Some(refs) = &fields.expected_previous_bundle_refs {
            if !refs.iter().all(|value| is_ref(value)) {
                return Err(Error::wrong_type(
                    "expected_previous_bundle_refs must contain sha256 refs",
                ));
            }
            require_sorted("expected_previous_bundle_refs", refs)?;
        }
        require_sorted_keys("trusted_signers", &signer_ids(&fields))?;
        if !fields.minimum_signatures.is_positive() {
            return Err(Error::value(
                "minimum_signatures must be a positive integer",
            ));
        }
        require_texts("accept_adapters", &fields.accept_adapters)?;
        require_texts("require_anchors", &fields.require_anchors)?;
        require_sorted_keys("trusted_verifiers", &verifier_ids(&fields))?;
        require_texts("accept_verifier_versions", &fields.accept_verifier_versions)?;
        require_ref_list(
            "accept_receipt_policy_hashes",
            &fields.accept_receipt_policy_hashes,
        )?;
        require_ref_list("accept_toolchain_hashes", &fields.accept_toolchain_hashes)?;
        if fields.truth_mode == ImportTruthMode::TrustedReceipt {
            require_receipt_lists(&fields)?;
        }
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &PolicyFields {
        &self.0
    }

    #[must_use]
    pub fn hash(&self) -> String {
        let policy = &self.0;
        exact_hash(
            BUNDLE_IMPORT_POLICY_DOMAIN,
            &object! {
                "require_signatures" => policy.require_signatures,
                "require_bundle_root_match" => policy.require_bundle_root_match,
                "expected_bundle_root" => policy.expected_bundle_root.as_ref(),
                "expected_previous_bundle_refs" => policy.expected_previous_bundle_refs.clone(),
                "trusted_signer_ids" => signer_ids(policy),
                "minimum_signatures" => policy.minimum_signatures.clone(),
                "accept_adapters" => policy.accept_adapters.clone(),
                "require_anchors" => policy.require_anchors.clone(),
                "truth_mode" => policy.truth_mode,
                "trusted_verifier_ids" => verifier_ids(policy),
                "accept_verifier_versions" => policy.accept_verifier_versions.clone(),
                "accept_receipt_policy_hashes" => policy.accept_receipt_policy_hashes.clone(),
                "accept_toolchain_hashes" => policy.accept_toolchain_hashes.clone(),
            },
        )
    }
}

fn signer_ids(policy: &PolicyFields) -> Vec<String> {
    let signers = policy.trusted_signers.iter();
    signers.map(|signer| signer.key_id.clone()).collect()
}

fn verifier_ids(policy: &PolicyFields) -> Vec<String> {
    let verifiers = policy.trusted_verifiers.iter();
    verifiers.map(|key| key.key_id().to_owned()).collect()
}

fn require_sorted_keys(field: &str, key_ids: &[String]) -> Result<()> {
    if is_sorted_unique(key_ids) {
        return Ok(());
    }
    Err(Error::value(format!(
        "{field} must be sorted and unique by key_id"
    )))
}

/// An import that brings truth with it needs an explicit list for every part of a receipt.
fn require_receipt_lists(policy: &PolicyFields) -> Result<()> {
    for (given, needed) in [
        (policy.require_signatures, "signatures"),
        (!policy.trusted_verifiers.is_empty(), "trusted_verifiers"),
        (
            !policy.accept_verifier_versions.is_empty(),
            "accepted verifier versions",
        ),
        (
            !policy.accept_receipt_policy_hashes.is_empty(),
            "accepted receipt policy hashes",
        ),
        (
            !policy.accept_toolchain_hashes.is_empty(),
            "accepted toolchain hashes",
        ),
    ] {
        if !given {
            return Err(Error::value(format!(
                "trusted_receipt truth mode requires {needed}"
            )));
        }
    }
    Ok(())
}

/// The next state of an admitted import.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportPlan {
    pub bundle_root: String,
    pub evidence_root: String,
    pub policy_hash: String,
    pub policy_version: String,
    pub authority_scope: ImportAuthorityScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportAdmissionReceipt {
    pub bundle_root: String,
    pub unsigned_bundle_root: String,
    pub policy_hash: String,
    pub signer_key_ids: Vec<String>,
    pub provenance_receipt_refs: Vec<String>,
    pub truth_mode: ImportTruthMode,
}

pub type ImportAdmissionDecision = Decision<ImportPlan, Infallible, ImportAdmissionReceipt>;

/// One canonical bundle, and what the shell established about it.
#[derive(Debug, Clone, Copy)]
pub struct BundleImport<'a> {
    pub bundle_root: &'a str,
    pub unsigned_bundle_root: &'a str,
    pub content_root: &'a str,
    pub authenticated_signatures: &'a AuthenticatedBundleSignatures,
    pub previous_bundle_refs: &'a [String],
    pub provenance: &'a VerifiedImportProvenance,
}

pub fn admit_bundle_import(
    bundle: &BundleImport<'_>,
    policy: &TrustPolicy,
) -> ImportAdmissionDecision {
    check_form(bundle)?;
    check_roots(bundle, &policy.0)?;
    check_signers(bundle.authenticated_signatures, &policy.0)?;
    check_provenance(bundle.provenance, &policy.0)?;

    let policy_hash = policy.hash();
    let (authority_scope, version) = match policy.0.truth_mode {
        ImportTruthMode::TrustedReceipt => {
            (ImportAuthorityScope::TrustedReceipt, "trusted-receipt")
        }
        ImportTruthMode::Quarantined => (ImportAuthorityScope::Quarantined, "quarantined"),
    };
    Ok(Committed {
        next_state: ImportPlan {
            bundle_root: bundle.bundle_root.to_owned(),
            evidence_root: bundle.bundle_root.to_owned(),
            policy_hash: policy_hash.clone(),
            policy_version: format!("popperpad-import-policy/v2/{version}/{policy_hash}"),
            authority_scope,
        },
        effects: Vec::new(),
        receipt: ImportAdmissionReceipt {
            bundle_root: bundle.bundle_root.to_owned(),
            unsigned_bundle_root: bundle.unsigned_bundle_root.to_owned(),
            policy_hash,
            signer_key_ids: bundle.authenticated_signatures.signer_key_ids.clone(),
            provenance_receipt_refs: bundle.provenance.receipt_refs.clone(),
            truth_mode: policy.0.truth_mode,
        },
        failure: None,
    })
}

type Checked = std::result::Result<(), Reject>;

fn check_form(bundle: &BundleImport<'_>) -> Checked {
    for (code, field, root) in [
        ("INVALID_BUNDLE_ROOT", "bundle_root", bundle.bundle_root),
        (
            "INVALID_UNSIGNED_BUNDLE_ROOT",
            "unsigned_bundle_root",
            bundle.unsigned_bundle_root,
        ),
        ("INVALID_CONTENT_ROOT", "content_root", bundle.content_root),
    ] {
        if !is_ref(root) {
            return Err(Reject::new(code).with(field, root));
        }
    }
    let previous = bundle.previous_bundle_refs;
    let refused = |reason: &str| Reject::new("INVALID_PREVIOUS_BUNDLE_REFS").with("reason", reason);
    if !previous.iter().all(|value| is_ref(value)) {
        return Err(refused("must contain sha256 refs"));
    }
    if !is_sorted_unique(previous) {
        return Err(refused("not sorted unique"));
    }
    Ok(())
}

fn check_roots(bundle: &BundleImport<'_>, policy: &PolicyFields) -> Checked {
    if policy.require_bundle_root_match {
        let Some(expected) = &policy.expected_bundle_root else {
            return Err(Reject::new("EXPECTED_BUNDLE_ROOT_REQUIRED")
                .with("reason", "policy requires an independently obtained root"));
        };
        if expected != bundle.bundle_root {
            return Err(Reject::new("BUNDLE_ROOT_MISMATCH")
                .with("expected", expected)
                .with("actual", bundle.bundle_root));
        }
    }
    let signed_root = &bundle.authenticated_signatures.unsigned_bundle_root;
    if signed_root != bundle.unsigned_bundle_root {
        return Err(Reject::new("SIGNATURE_ROOT_MISMATCH")
            .with("expected", bundle.unsigned_bundle_root)
            .with("actual", signed_root));
    }
    match &policy.expected_previous_bundle_refs {
        Some(expected) if expected != bundle.previous_bundle_refs => {
            Err(Reject::new("REPLAY_PREDECESSOR_MISMATCH")
                .with("expected", expected.clone())
                .with("actual", bundle.previous_bundle_refs.to_vec()))
        }
        _ => Ok(()),
    }
}

fn check_signers(signatures: &AuthenticatedBundleSignatures, policy: &PolicyFields) -> Checked {
    let signers = &signatures.signer_key_ids;
    let unknown = missing(signers, &signer_ids(policy));
    if !unknown.is_empty() {
        return Err(Reject::new("UNKNOWN_SIGNER").with("key_ids", unknown));
    }
    let admitted = signers.len();
    if policy.require_signatures && BigInt::from(admitted) < policy.minimum_signatures {
        return Err(Reject::new("SIGNATURE_THRESHOLD_NOT_MET")
            .with("required", policy.minimum_signatures.clone())
            .with("admitted", admitted));
    }
    Ok(())
}

fn check_provenance(provenance: &VerifiedImportProvenance, policy: &PolicyFields) -> Checked {
    let accepted = &policy.accept_adapters;
    if !accepted.is_empty() {
        if provenance.storage_adapters.is_empty() {
            return Err(Reject::new("ACCEPTED_ADAPTER_REQUIRED").with("accepted", accepted.clone()));
        }
        let unaccepted = missing(&provenance.storage_adapters, accepted);
        if !unaccepted.is_empty() {
            return Err(Reject::new("UNACCEPTED_ADAPTER").with("adapters", unaccepted));
        }
    }
    let absent = missing(&policy.require_anchors, &provenance.anchor_adapters);
    if !absent.is_empty() {
        return Err(Reject::new("REQUIRED_ANCHOR_MISSING").with("anchors", absent));
    }
    Ok(())
}

/// The values that are not in the other list.
fn missing(values: &[String], list: &[String]) -> Vec<String> {
    let absent = values.iter().filter(|value| !list.contains(value));
    absent.cloned().collect()
}
