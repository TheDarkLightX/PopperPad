use super::verifier::shown_verifier;
use crate::arguments::{flag, list, map, optional_text, texts};
use crate::{bytes, rejected, text, Answer};
use popperpad_core::imports::{
    admit_bundle_import, bundle_signature_message, bundle_signer_ref,
    AuthenticatedBundleSignatures, BundleImport, BundleSignature, ImportAdmissionReceipt,
    ImportPlan, ImportTruthMode, PolicyFields, SignatureAlgorithm, TrustPolicy, TrustedSigner,
    VerifiedImportProvenance,
};
use popperpad_core::verifier_receipts::{
    verifier_key_ref, ReceiptSignatureAlgorithm, TrustedVerifierV1,
};
use popperpad_core::{object, Error, Json};

const ED25519: SignatureAlgorithm = SignatureAlgorithm::Ed25519;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    let first_text = || text(first).to_owned();
    Ok(match call {
        "bundle_signer_ref" => bundle_signer_ref(ED25519, &bytes(first))?.into(),
        "bundle_signature_message" => hex::encode(bundle_signature_message(text(first))?).into(),
        "trusted_signer" => {
            let key = bytes(&arguments[1]);
            shown_signer(&TrustedSigner::new(first_text(), ED25519, &key)?)
        }
        "bundle_signature" => {
            let signed = BundleSignature::new(first_text(), ED25519, &bytes(&arguments[1]))?;
            object! {
                "key_id" => signed.key_id(),
                "algorithm" => signed.algorithm(),
                "signature" => hex::encode(signed.signature()),
            }
        }
        "authenticated_bundle_signatures" => {
            let signatures = signatures(first)?;
            object! {
                "unsigned_bundle_root" => signatures.unsigned_bundle_root(),
                "signer_key_ids" => signatures.signer_key_ids().to_vec(),
            }
        }
        "verified_import_provenance" => {
            let provenance = provenance(first)?;
            object! {
                "storage_adapters" => provenance.storage_adapters().to_vec(),
                "anchor_adapters" => provenance.anchor_adapters().to_vec(),
                "receipt_refs" => provenance.receipt_refs().to_vec(),
            }
        }
        "trust_policy" => {
            let policy = policy(first)?;
            vec![shown_policy(policy.fields()), policy.hash().into()].into()
        }
        "admit_bundle_import" => admit(first, &arguments[1])?,
        _ => panic!("no such call: imports.{call}"),
    })
}

fn admit(bundle: &Json, given: &Json) -> Answer {
    let fields = map(bundle);
    let signatures = signatures(&fields["authenticated_signatures"])?;
    let provenance = provenance(&fields["provenance"])?;
    let import = BundleImport {
        bundle_root: text(&fields["bundle_root"]),
        unsigned_bundle_root: text(&fields["unsigned_bundle_root"]),
        content_root: text(&fields["content_root"]),
        authenticated_signatures: &signatures,
        previous_bundle_refs: &texts::<Vec<_>>(&fields["previous_bundle_refs"]),
        provenance: &provenance,
    };
    let decision = admit_bundle_import(&import, &policy(given)?);
    Ok(decision.map_or_else(rejected, |admitted| {
        object! {
            "next_state" => shown_plan(&admitted.next_state),
            "effects" => Vec::<Json>::new(),
            "receipt" => shown_admission(&admitted.receipt),
        }
    }))
}

fn signatures(value: &Json) -> Result<AuthenticatedBundleSignatures, Error> {
    let fields = map(value);
    let root = text(&fields["unsigned_bundle_root"]).to_owned();
    AuthenticatedBundleSignatures::new(root, texts(&fields["signer_key_ids"]))
}

fn provenance(value: &Json) -> Result<VerifiedImportProvenance, Error> {
    if map(value).is_empty() {
        return Ok(VerifiedImportProvenance::default());
    }
    let [storage, anchors, receipts] =
        ["storage_adapters", "anchor_adapters", "receipt_refs"].map(|name| &map(value)[name]);
    VerifiedImportProvenance::new(texts(storage), texts(anchors), texts(receipts))
}

/// The settings that are not given keep their defaults.
fn policy(given: &Json) -> Result<TrustPolicy, Error> {
    let mut fields = PolicyFields::default();
    for (name, value) in map(given) {
        match name.as_str() {
            "require_signatures" => fields.require_signatures = flag(value),
            "require_bundle_root_match" => fields.require_bundle_root_match = flag(value),
            "expected_bundle_root" => {
                fields.expected_bundle_root = optional_text(value).map(str::to_owned);
            }
            "expected_previous_bundle_refs" => {
                fields.expected_previous_bundle_refs = (!value.is_null()).then(|| texts(value));
            }
            "trusted_signers" => fields.trusted_signers = trusted(value, signer)?,
            "minimum_signatures" => {
                fields.minimum_signatures = value.as_int().expect("an integer").clone();
            }
            "accept_adapters" => fields.accept_adapters = texts(value),
            "require_anchors" => fields.require_anchors = texts(value),
            "trusted_verifiers" => fields.trusted_verifiers = trusted(value, verifier)?,
            "accept_verifier_versions" => fields.accept_verifier_versions = texts(value),
            "accept_receipt_policy_hashes" => fields.accept_receipt_policy_hashes = texts(value),
            "accept_toolchain_hashes" => fields.accept_toolchain_hashes = texts(value),
            "truth_mode" => {
                fields.truth_mode = ImportTruthMode::parse(text(value)).expect("a truth mode");
            }
            _ => panic!("no such setting: {name}"),
        }
    }
    TrustPolicy::new(fields)
}

fn trusted<T>(keys: &Json, make: fn(&[u8]) -> Result<T, Error>) -> Result<Vec<T>, Error> {
    list(keys).iter().map(|key| make(&bytes(key))).collect()
}

fn signer(key: &[u8]) -> Result<TrustedSigner, Error> {
    TrustedSigner::new(bundle_signer_ref(ED25519, key)?, ED25519, key)
}

fn verifier(key: &[u8]) -> Result<TrustedVerifierV1, Error> {
    let algorithm = ReceiptSignatureAlgorithm::Ed25519;
    TrustedVerifierV1::new(verifier_key_ref(algorithm, key)?, algorithm, key)
}

fn shown_signer(signer: &TrustedSigner) -> Json {
    object! {
        "key_id" => signer.key_id(),
        "algorithm" => signer.algorithm(),
        "public_key" => hex::encode(signer.public_key()),
    }
}

fn shown_policy(policy: &PolicyFields) -> Json {
    let signers = policy.trusted_signers.iter().map(shown_signer);
    let verifiers = policy.trusted_verifiers.iter().map(shown_verifier);
    object! {
        "require_signatures" => policy.require_signatures,
        "require_bundle_root_match" => policy.require_bundle_root_match,
        "expected_bundle_root" => policy.expected_bundle_root.as_ref(),
        "expected_previous_bundle_refs" => policy.expected_previous_bundle_refs.clone(),
        "trusted_signers" => signers.collect::<Vec<_>>(),
        "minimum_signatures" => policy.minimum_signatures.clone(),
        "accept_adapters" => policy.accept_adapters.clone(),
        "require_anchors" => policy.require_anchors.clone(),
        "trusted_verifiers" => verifiers.collect::<Vec<_>>(),
        "accept_verifier_versions" => policy.accept_verifier_versions.clone(),
        "accept_receipt_policy_hashes" => policy.accept_receipt_policy_hashes.clone(),
        "accept_toolchain_hashes" => policy.accept_toolchain_hashes.clone(),
        "truth_mode" => policy.truth_mode,
    }
}

fn shown_plan(plan: &ImportPlan) -> Json {
    object! {
        "bundle_root" => &plan.bundle_root,
        "evidence_root" => &plan.evidence_root,
        "policy_hash" => &plan.policy_hash,
        "policy_version" => &plan.policy_version,
        "authority_scope" => plan.authority_scope,
    }
}

fn shown_admission(receipt: &ImportAdmissionReceipt) -> Json {
    object! {
        "bundle_root" => &receipt.bundle_root,
        "unsigned_bundle_root" => &receipt.unsigned_bundle_root,
        "policy_hash" => &receipt.policy_hash,
        "signer_key_ids" => receipt.signer_key_ids.clone(),
        "provenance_receipt_refs" => receipt.provenance_receipt_refs.clone(),
        "truth_mode" => receipt.truth_mode,
    }
}
