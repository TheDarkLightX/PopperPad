//! From a pad into a bundle, and from a bundle into a pad.

use super::bundle::{
    load_bundle_dir, require_only_bundle_files, Content, LoadedBundle, Manifest, Payloads,
    Signature, MAX_TOTAL_PAYLOAD_BYTES,
};
use super::import_auth::authenticate_bundle_signatures;
use super::{Status, VerificationCheck, VerificationReport};
use crate::keys::SigningKey;
use crate::market_book::{Market, RecordedMarket};
use crate::pad::Pad;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::codec::sha256_bytes;
use popperpad_core::commit::{CommitHeader, Payload};
use popperpad_core::error::require;
use popperpad_core::imports::{
    admit_bundle_import, bundle_signature_message, bundle_signer_ref, BundleImport,
    ImportTruthMode, SignatureAlgorithm, TrustPolicy, VerifiedImportProvenance,
};
use popperpad_core::json::loads_utf8;
use popperpad_core::schemas::SCHEMA_EDGE_V1;
use popperpad_core::validate::validate_object;
use popperpad_core::{Error, Json, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What an export takes from a pad, and what it leaves out although it belongs to that.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub object_refs: BTreeSet<String>,
    pub blob_refs: BTreeSet<String>,
    pub events_left_out: BTreeSet<String>,
    pub evidence_left_out: BTreeSet<String>,
}

/// Everything in the pad except market events that do not count.
pub fn whole_pad(pad: &mut Pad) -> Result<Selection> {
    let market = Market::new(pad).recorded()?;
    let mut chosen = Selection::default();
    for (reference, schema) in &market.schemas {
        let into = if !market.counts(reference)? {
            &mut chosen.events_left_out
        } else if schema.is_empty() {
            &mut chosen.blob_refs
        } else {
            &mut chosen.object_refs
        };
        into.insert(reference.clone());
    }
    Ok(chosen)
}

/// The objects and blobs that a reader needs to check `roots`.
///
/// That is everything that the roots refer to, directly or through other objects. For each claim among the roots it is
/// also the evidence for and against it, and for each bounty the events that count. An event that does not count is
/// left out unless it is one of the roots, even if something else names it: a pad that recorded it first would read
/// another history. Evidence about a claim that is no root is left out too, unless something names it: nobody asked to
/// share that.
pub fn related_refs(pad: &mut Pad, roots: &[String]) -> Result<Selection> {
    let market = Market::new(pad).recorded()?;
    let findings = findings(pad, &market)?;
    let wanted: BTreeSet<&String> = roots.iter().collect();
    for reference in &wanted {
        let schema = market.schemas.get(*reference);
        require(
            schema.is_some_and(|schema| !schema.is_empty()),
            &format!("{reference} is not an object in this pad"),
        )?;
        if let Some(reason) = market.unreadable.get(*reference) {
            return Err(Error::validation(format!("{reference}: {reason}")));
        }
    }

    let mut chosen = Selection::default();
    let (mut events, mut evidence) = (BTreeSet::new(), BTreeSet::new());
    let mut todo: Vec<String> = wanted.iter().copied().cloned().collect();
    while let Some(reference) = todo.pop() {
        if !chosen.object_refs.insert(reference.clone()) {
            continue;
        }
        let found = findings.get(&reference).into_iter().flatten().cloned();
        if wanted.contains(&reference) {
            todo.extend(found.clone());
        }
        evidence.extend(found);
        if market.bounties.contains_key(&reference) {
            let all = market.events.get(&reference).into_iter().flatten();
            events.extend(all.map(|event| event.event_ref.clone()));
            todo.extend(market.history(&reference)?.applied.iter().cloned());
        }
        for text in texts_in(&pad.get_object(&reference)?) {
            match market.schemas.get(text) {
                None => {}
                Some(schema) if schema.is_empty() => _ = chosen.blob_refs.insert(text.to_owned()),
                Some(_) if market.counts(text)? => todo.push(text.to_owned()),
                Some(_) => _ = events.insert(text.to_owned()),
            }
        }
    }
    let left_out = |all: BTreeSet<String>| all.difference(&chosen.object_refs).cloned().collect();
    Ok(Selection {
        events_left_out: left_out(events),
        evidence_left_out: left_out(evidence),
        ..chosen
    })
}

/// The edges for and against each claim, in the order of the log.
fn findings(pad: &Pad, market: &RecordedMarket) -> Result<BTreeMap<String, Vec<String>>> {
    let mut findings: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let edges = market.schemas.iter();
    for (reference, _) in edges.filter(|(_, schema)| *schema == SCHEMA_EDGE_V1) {
        let edge = pad.get_object(reference)?;
        let field = |name: &str| {
            let missing = || Error::new("KeyError", format!("'{name}'"));
            edge.get(name).ok_or_else(missing)
        };
        if matches!(field("edge_type")?.as_str(), Some("supports" | "refutes")) {
            let claim = popperpad_core::pyrepr::to_str(field("to_ref")?);
            findings.entry(claim).or_default().push(reference.clone());
        }
    }
    Ok(findings)
}

/// Every text in a value, apart from the names of fields. The last ones come first.
fn texts_in(value: &Json) -> impl Iterator<Item = &str> {
    let mut todo = vec![value];
    std::iter::from_fn(move || loop {
        match todo.pop()? {
            Json::Str(text) => return Some(text.as_str()),
            Json::Array(items) => todo.extend(items),
            Json::Object(map) => todo.extend(map.values()),
            _ => {}
        }
    })
}

/// A bundle that is not written yet.
#[derive(Debug)]
pub struct Gathered {
    pub manifest: Manifest,
    pub objects: Payloads,
    pub blobs: Payloads,
}

/// Read what was chosen from the pad.
pub fn gather_from_pad(
    pad: &Pad,
    chosen: &Selection,
    entry_refs: &[String],
    bundle_id: &str,
    previous_bundle_refs: &[String],
) -> Result<Gathered> {
    let mut room = MAX_TOTAL_PAYLOAD_BYTES;
    let mut take = |payload: Vec<u8>| -> Result<Vec<u8>> {
        let left = room.checked_sub(payload.len() as u64);
        room = left.ok_or_else(|| Error::validation("bundle payloads exceed total byte limit"))?;
        Ok(payload)
    };
    let (mut objects, mut blobs) = (Payloads::new(), Payloads::new());
    for reference in &chosen.object_refs {
        let payload = canonical_json_bytes(&pad.get_object(reference)?)?;
        objects.insert(reference.clone(), take(payload)?);
    }
    for reference in &chosen.blob_refs {
        blobs.insert(reference.clone(), take(pad.get_blob(reference)?)?);
    }
    let sorted = |refs: &[String]| {
        let refs: BTreeSet<&String> = refs.iter().collect();
        refs.into_iter().cloned().collect()
    };
    let content = Content {
        object_refs: chosen.object_refs.iter().cloned().collect(),
        blob_refs: chosen.blob_refs.iter().cloned().collect(),
        entry_refs: if entry_refs.is_empty() {
            chosen.object_refs.iter().cloned().collect()
        } else {
            sorted(entry_refs)
        },
        previous_bundle_refs: sorted(previous_bundle_refs),
    };
    Ok(Gathered {
        manifest: Manifest::new(bundle_id, content, &pad.now())?,
        objects,
        blobs,
    })
}

/// Sign the manifest as it is. Its time is part of that.
pub fn sign_bundle(manifest: &mut Manifest, key: &SigningKey) -> Result<()> {
    let message = bundle_signature_message(&manifest.unsigned_root()?)?;
    manifest.add_signature(Signature {
        key_id: bundle_signer_ref(SignatureAlgorithm::Ed25519, key.public_key())?,
        signature: key.sign(&message),
    });
    Ok(())
}

/// Check a bundle before it is shared, also that nothing else is in its folder.
pub fn prepare_directory(folder: &Path) -> Result<LoadedBundle> {
    let loaded = load_bundle_dir(folder)?;
    require_only_bundle_files(folder, &loaded.manifest)?;
    Ok(loaded)
}

fn shown(error: &Error) -> String {
    format!("{}: {}", error.class, error.message)
}

/// Check a bundle that anybody can have made.
pub fn verify_bundle(folder: &Path) -> Result<VerificationReport> {
    let loaded = match prepare_directory(folder) {
        Ok(loaded) => loaded,
        Err(error) => {
            return Ok(VerificationReport {
                bundle_root: String::new(),
                checks: vec![VerificationCheck::failed("load", shown(&error))],
            });
        }
    };
    let detail = match loaded.manifest.signatures()?.len() {
        0 => "none".to_owned(),
        count => {
            format!("{count} not checked: an import checks them against the keys you trust")
        }
    };
    let mut checks = established();
    checks.push(VerificationCheck::new("signatures", Status::Skip, detail));
    Ok(VerificationReport {
        bundle_root: loaded.manifest.root()?,
        checks,
    })
}

/// What [`load_bundle_dir`] has checked.
fn established() -> Vec<VerificationCheck> {
    let names = [
        "object_hashes",
        "blob_hashes",
        "manifest_canonical",
        "content_root",
    ];
    names.map(VerificationCheck::passed).to_vec()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub is_imported: bool,
    /// Empty if the bundle could not be read.
    pub bundle_root: String,
    pub object_refs: Vec<String>,
    pub blob_refs: Vec<String>,
    pub checks: Vec<VerificationCheck>,
}

impl ImportReport {
    fn rejected(
        bundle_root: String,
        mut checks: Vec<VerificationCheck>,
        name: &'static str,
        detail: String,
    ) -> Self {
        checks.push(VerificationCheck::failed(name, detail));
        Self {
            is_imported: false,
            bundle_root,
            object_refs: Vec::new(),
            blob_refs: Vec::new(),
            checks,
        }
    }
}

/// Add a bundle to a pad in one commit, if the policy lets it in.
///
/// A policy that also takes over what a bundle proves is refused: this version cannot check verifier receipts.
pub fn import_bundle(folder: &Path, pad: &mut Pad, policy: &TrustPolicy) -> Result<ImportReport> {
    let loaded = match load_bundle_dir(folder) {
        Ok(loaded) => loaded,
        Err(error) => {
            let error = shown(&error);
            return Ok(ImportReport::rejected(
                String::new(),
                Vec::new(),
                "load",
                error,
            ));
        }
    };
    let mut checks = established();
    let manifest = &loaded.manifest;
    let root = manifest.root()?;
    let unsigned_root = manifest.unsigned_root()?;
    let signatures = manifest.signatures()?;
    let authenticated = match authenticate_bundle_signatures(&unsigned_root, &signatures, policy)? {
        Ok(authenticated) => authenticated,
        Err(reject) => {
            let name = "signature_authentication";
            return Ok(ImportReport::rejected(
                root,
                checks,
                name,
                reject.to_string(),
            ));
        }
    };
    let import = BundleImport {
        bundle_root: &root,
        unsigned_bundle_root: &unsigned_root,
        content_root: manifest.root_hash(),
        authenticated_signatures: &authenticated,
        previous_bundle_refs: &manifest.content.previous_bundle_refs,
        provenance: &VerifiedImportProvenance::default(),
    };
    let admitted = match admit_bundle_import(&import, policy) {
        Ok(admitted) => admitted,
        Err(reject) => {
            let name = "import_admission";
            return Ok(ImportReport::rejected(
                root,
                checks,
                name,
                reject.to_string(),
            ));
        }
    };
    let signers = admitted.receipt.signer_key_ids.len();
    checks.extend([
        VerificationCheck::passed("independent_bundle_root"),
        VerificationCheck::new(
            "signature_authentication",
            Status::Pass,
            format!("{signers} admitted signer(s)"),
        ),
        VerificationCheck::passed("adapter_policy"),
        VerificationCheck::passed("anchor_policy"),
        VerificationCheck::new(
            "truth_activation",
            Status::Pass,
            admitted.receipt.truth_mode.as_str(),
        ),
    ]);
    let objects = match checked_objects(&loaded) {
        Ok(objects) => objects,
        Err(error) => {
            return Ok(ImportReport::rejected(
                root,
                checks,
                "preflight",
                shown(&error),
            ));
        }
    };
    if policy.fields().truth_mode != ImportTruthMode::Quarantined {
        let detail = "this version does not check verifier receipts".to_owned();
        return Ok(ImportReport::rejected(
            root,
            checks,
            "verifier_receipts",
            detail,
        ));
    }
    checks.push(VerificationCheck::new(
        "verifier_receipts",
        Status::Pass,
        "0 admitted receipt(s)",
    ));
    let mut header = CommitHeader::new("", pad.now());
    header.evidence_root = admitted.next_state.evidence_root;
    header.policy_version = admitted.next_state.policy_version;
    header.core_version = "popperpad-core/v1".to_owned();
    let blobs = loaded.blobs.into_values();
    let blobs = blobs.map(|payload| (payload, "application/octet-stream".to_owned()));
    let content = loaded.manifest.content;
    let committed = pad.commit_prevalidated(header, objects, blobs.collect());
    let committed = committed.and_then(|committed| {
        require(
            committed.object_refs == content.object_refs,
            "atomic import object refs differ from manifest",
        )?;
        require(
            committed.blob_refs == content.blob_refs,
            "atomic import blob refs differ from manifest",
        )
    });
    if let Err(error) = committed {
        return Ok(ImportReport::rejected(
            root,
            checks,
            "atomic_commit",
            shown(&error),
        ));
    }
    checks.push(VerificationCheck::passed("atomic_commit"));
    Ok(ImportReport {
        is_imported: true,
        bundle_root: root,
        object_refs: content.object_refs,
        blob_refs: content.blob_refs,
        checks,
    })
}

/// The bytes and the schema of each object, once all of them are valid.
fn checked_objects(loaded: &LoadedBundle) -> Result<Vec<Payload>> {
    let check = |(reference, payload): (&String, &Vec<u8>)| {
        require(
            sha256_bytes(payload) == *reference,
            &format!("object payload hash mismatch for {reference}"),
        )?;
        let parsed = loads_utf8(payload)?;
        require(
            parsed.as_object().is_some(),
            &format!("object payload is not a mapping: {reference}"),
        )?;
        validate_object(&parsed)?;
        require(
            canonical_json_bytes(&parsed)? == *payload,
            &format!("object payload is not canonical: {reference}"),
        )?;
        let schema = parsed.get("schema").and_then(Json::as_str);
        let schema = schema.filter(|schema| !schema.is_empty());
        let invalid = || Error::validation(format!("object schema is invalid: {reference}"));
        Ok((payload.clone(), schema.ok_or_else(invalid)?.to_owned()))
    };
    loaded.objects.iter().map(check).collect()
}
