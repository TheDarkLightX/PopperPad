use crate::receipt::{collect_receipts, ReceiptEvidence, ReceiptPolicy};
use crate::science;
use crate::{canonical_object, decide, decode_hex, fields, is_ref, sorted_refs, string_ref};
use crate::{Checks, Decision, Reason};
use popperpad_core::{canonical_hash, sha256_bytes};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

// Bounds carried verbatim from the pinned Python bundle codec.
pub const MAX_MANIFEST_BYTES: usize = 1_048_576;
pub const MAX_PAYLOAD_BYTES: usize = 67_108_864;
const MAX_TOTAL_PAYLOAD_BYTES: usize = 268_435_456;
const MAX_BUNDLE_REFS: usize = 100_000;
const MANIFEST_SCHEMA: &str = "popperpad/bundle/manifest/v1";
const REF_LISTS: [&str; 4] = [
    "object_refs",
    "blob_refs",
    "entry_refs",
    "previous_bundle_refs",
];
const FIELDS: [&str; 12] = [
    "schema",
    "bundle_id",
    "created_at",
    "producer",
    "root_hash",
    "object_refs",
    "blob_refs",
    "entry_refs",
    "previous_bundle_refs",
    "signatures",
    "storage_hints",
    "anchor_hints",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Citation {
    pub content_root: String,
    pub bundle_root: String,
    pub unsigned_bundle_root: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Claim {
    pub claim_ref: String,
    #[serde(flatten)]
    pub decision: Decision,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub receipts: Vec<ReceiptEvidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct ReadReport {
    pub citation: Option<Citation>,
    pub envelope: Decision,
    pub claims: Vec<Claim>,
    pub missing: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acquisition {
    Stored,
    AlreadyPresent,
    Undeclared,
    ByteMismatch,
    TooLarge,
}

pub struct Bundle {
    citation: Citation,
    objects: Vec<String>,
    blobs: Vec<String>,
    entries: Vec<String>,
    cache: BTreeMap<String, Vec<u8>>,
    bytes: usize,
    over_budget: bool,
}

impl Bundle {
    pub fn import(raw: &[u8], expected: Option<&str>) -> Result<Self, Reason> {
        if raw.len() > MAX_MANIFEST_BYTES {
            return Err(Reason::ByteIntegrity);
        }
        let manifest = canonical_object(raw).ok_or(Reason::ByteIntegrity)?;
        validate_manifest(&manifest)?;
        let [objects, blobs, entries, previous] = REF_LISTS
            .map(|key| sorted_refs(&manifest[key]).filter(|refs| refs.len() <= MAX_BUNDLE_REFS));
        let (Some(objects), Some(blobs), Some(entries), Some(previous)) =
            (objects, blobs, entries, previous)
        else {
            return Err(Reason::ByteIntegrity);
        };
        if entries
            .iter()
            .any(|reference| objects.binary_search(reference).is_err())
            || blobs
                .iter()
                .any(|reference| objects.binary_search(reference).is_ok())
        {
            return Err(Reason::ByteIntegrity);
        }
        let content = json!({
            "object_refs": objects, "blob_refs": blobs, "entry_refs": entries,
            "previous_bundle_refs": previous,
        });
        let hash = |domain: &str, value: &Value| {
            canonical_hash(domain, value).map_err(|_| Reason::ByteIntegrity)
        };
        let content_root = hash("bundle-content/v1", &content)?;
        let bundle_root = hash("bundle-manifest/v1", &manifest)?;
        if string_ref(&manifest["root_hash"]) != Some(content_root.as_str())
            || expected.is_some_and(|reference| reference != bundle_root)
        {
            return Err(Reason::ByteIntegrity);
        }
        let mut unsigned = manifest;
        unsigned["signatures"] = json!([]);
        let unsigned_bundle_root = hash("bundle-manifest-unsigned/v1", &unsigned)?;
        Ok(Self {
            citation: Citation {
                content_root,
                bundle_root,
                unsigned_bundle_root,
            },
            objects,
            blobs,
            entries,
            cache: BTreeMap::new(),
            bytes: 0,
            over_budget: false,
        })
    }

    pub fn citation(&self) -> &Citation {
        &self.citation
    }

    pub fn payloads(&self) -> impl Iterator<Item = (&str, bool)> {
        self.objects
            .iter()
            .map(|r| (r.as_str(), true))
            .chain(self.blobs.iter().map(|r| (r.as_str(), false)))
    }

    fn declares(&self, reference: &str) -> bool {
        let contains = |list: &[String]| {
            list.binary_search_by(|id| id.as_str().cmp(reference))
                .is_ok()
        };
        contains(&self.objects) || contains(&self.blobs)
    }

    fn invalid_snapshot(&self) -> ReadReport {
        let mut report = refused_report();
        report.citation = Some(self.citation.clone());
        report.claims = self
            .entries
            .iter()
            .map(|reference| Claim {
                claim_ref: reference.clone(),
                decision: report.envelope,
                receipts: vec![],
                outcome: None,
            })
            .collect();
        report
    }

    /// A mirror response cannot invalidate bytes already verified for this reference.
    pub fn fetch(&mut self, reference: &str, bytes: Vec<u8>) -> Acquisition {
        if !self.declares(reference) {
            return Acquisition::Undeclared;
        }
        if sha256_bytes(&bytes) != reference {
            return Acquisition::ByteMismatch;
        }
        if self.cache.contains_key(reference) {
            return Acquisition::AlreadyPresent;
        }
        if self.over_budget
            || bytes.len() > MAX_PAYLOAD_BYTES
            || bytes.len() > MAX_TOTAL_PAYLOAD_BYTES - self.bytes
        {
            self.over_budget = true;
            self.cache.clear();
            self.bytes = 0;
            return Acquisition::TooLarge;
        }
        self.bytes += bytes.len();
        self.cache.insert(reference.to_owned(), bytes);
        Acquisition::Stored
    }

    pub fn check(
        &self,
        offers: &BTreeMap<String, Vec<Value>>,
        policy: &ReceiptPolicy,
    ) -> ReadReport {
        self.check_local(offers, policy, |_, _| Ok(None))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn check_with_lean(
        &self,
        offers: &BTreeMap<String, Vec<Value>>,
        policy: &ReceiptPolicy,
        replay: &crate::LeanReplay,
        terms: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> ReadReport {
        self.check_local(offers, policy, |reference, spec| {
            if let Some(terms) = terms.get(reference) {
                replay.check(spec, terms)
            } else {
                Ok(None)
            }
        })
    }

    fn check_local(
        &self,
        offers: &BTreeMap<String, Vec<Value>>,
        policy: &ReceiptPolicy,
        lean: impl Fn(&str, &Value) -> Result<Option<Value>, Reason>,
    ) -> ReadReport {
        if self.over_budget {
            return self.invalid_snapshot();
        }
        let missing: Vec<String> = self
            .payloads()
            .filter(|(reference, _)| !self.cache.contains_key(*reference))
            .map(|(reference, _)| reference.to_owned())
            .collect();
        let envelope = decide(Checks {
            available: missing.is_empty(),
            replayed: missing.is_empty(),
            ..Checks::default()
        });
        let objects: BTreeMap<_, _> = self
            .objects
            .iter()
            .filter_map(|reference| {
                let bytes = self.cache.get(reference)?;
                let parsed = crate::parse_json::<Value>(bytes).ok().and_then(|value| {
                    if !value.is_object() {
                        return None;
                    }
                    if (value["format"] == science::MANIFEST_FORMAT
                        || value["schema"] == "popperpad/verifier-receipt/v1")
                        && popperpad_core::canonical_json_bytes(&value)
                            .ok()?
                            .as_slice()
                            != bytes
                    {
                        return None;
                    }
                    Some(value)
                });
                Some((reference.as_str(), parsed))
            })
            .collect();
        let receipts = collect_receipts(&objects, policy, |reference| {
            if self.cache.contains_key(reference) {
                Some(true)
            } else if self.declares(reference) {
                Some(false)
            } else {
                None
            }
        });
        let mut claims = Vec::new();
        for reference in &self.objects {
            let object = objects.get(reference.as_str());
            let science = matches!(object, Some(Some(value))
                if value["format"] == science::MANIFEST_FORMAT);
            if self.entries.binary_search(reference).is_err() && !science {
                continue;
            }
            let claim_receipts = receipts
                .get(reference.as_str())
                .cloned()
                .unwrap_or_default();
            let mut checks = Checks {
                available: missing.is_empty(),
                receipt: claim_receipts.iter().all(|item| !item.invalid),
                ..Checks::default()
            };
            let mut outcome = None;
            match object {
                Some(None) => checks.integrity = false,
                Some(Some(value)) if science => {
                    let checked =
                        science::check(reference, value, offers.get(reference).map(Vec::as_slice));
                    let checked = checked.and_then(|result| {
                        if result.is_none()
                            && missing.is_empty()
                            && value["checker"] == "popperpad/lean-term-replay/1"
                        {
                            lean(reference, &value["spec"])
                        } else {
                            Ok(result)
                        }
                    });
                    match checked {
                        Ok(result) => {
                            outcome = result;
                            checks.replayed = outcome.is_some();
                        }
                        Err(reason) => checks.record_failure(reason),
                    }
                }
                _ => {}
            }
            let decision = decide(checks);
            if decision.status != crate::Status::Exact {
                outcome = None;
            }
            claims.push(Claim {
                claim_ref: reference.clone(),
                decision,
                receipts: claim_receipts,
                outcome,
            });
        }
        ReadReport {
            citation: Some(self.citation.clone()),
            envelope,
            claims,
            missing,
        }
    }
}

fn validate_manifest(value: &Value) -> Result<(), Reason> {
    let nonempty = |key: &str| value[key].as_str().is_some_and(|text| !text.is_empty());
    let mapping_list = |key: &str| {
        value[key]
            .as_array()
            .is_some_and(|rows| rows.iter().all(Value::is_object))
    };
    let valid_signatures = value["signatures"].as_array().is_some_and(|rows| {
        rows.iter().all(|row| {
            fields(row, &["algorithm", "key_id", "signature_hex"])
                && row["algorithm"] == "ed25519"
                && string_ref(&row["key_id"]).is_some()
                && row["signature_hex"]
                    .as_str()
                    .and_then(decode_hex::<64>)
                    .is_some()
        }) && rows
            .windows(2)
            .all(|pair| pair[0]["key_id"].as_str() < pair[1]["key_id"].as_str())
    });
    if fields(value, &FIELDS)
        && value["schema"] == MANIFEST_SCHEMA
        && nonempty("bundle_id")
        && nonempty("created_at")
        && value["producer"].is_object()
        && mapping_list("storage_hints")
        && mapping_list("anchor_hints")
        && valid_signatures
    {
        Ok(())
    } else {
        Err(Reason::ByteIntegrity)
    }
}

/// JSON request wrapper for callers that supply bytes without a filesystem.
/// The bundle and science wire formats remain the existing ones.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReadRequest {
    pub manifest_hex: String,
    pub expected_bundle_root: Option<String>,
    pub payloads: BTreeMap<String, String>,
    pub offers: BTreeMap<String, Vec<Value>>,
    pub receipt_policy: ReceiptPolicy,
}

pub fn inspect(request: ReadRequest) -> ReadReport {
    let parsed = (request.manifest_hex.len() <= 2 * MAX_MANIFEST_BYTES)
        .then(|| hex::decode(request.manifest_hex).ok())
        .flatten()
        .ok_or(Reason::ByteIntegrity)
        .and_then(|bytes| Bundle::import(&bytes, request.expected_bundle_root.as_deref()));
    let Ok(mut bundle) = parsed else {
        return refused_report();
    };
    for (reference, encoded) in request.payloads {
        if !is_ref(&reference) || !bundle.declares(&reference) {
            continue;
        }
        if encoded.len() > 2 * MAX_PAYLOAD_BYTES {
            return bundle.invalid_snapshot();
        }
        let Ok(bytes) = hex::decode(encoded) else {
            return bundle.invalid_snapshot();
        };
        if bundle.fetch(&reference, bytes) != Acquisition::Stored {
            return bundle.invalid_snapshot();
        }
    }
    bundle.check(&request.offers, &request.receipt_policy)
}

pub(crate) fn refused_report() -> ReadReport {
    ReadReport {
        citation: None,
        envelope: decide(Checks {
            integrity: false,
            ..Checks::default()
        }),
        claims: vec![],
        missing: vec![],
    }
}
