use crate::{decode_hex, fields, sorted_refs, string_ref, verify};
use popperpad_core::{canonical_hash, canonical_json_bytes};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const SCHEMA: &str = "popperpad/verifier-receipt/v1";
const STATEMENT_SCHEMA: &str = "popperpad/verifier-statement/v1";
const STATEMENT_DOMAIN: &[u8] = b"verifier-statement/v1";
const BINDING_REFS: [&str; 3] = ["claim_ref", "recipe_ref", "evidence_ref"];

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReceiptPolicy {
    /// Current local key set. Insertions derive the id from the public key.
    verifier_keys: BTreeMap<String, String>,
    accepted_versions: BTreeSet<String>,
    accepted_policy_hashes: BTreeSet<String>,
    accepted_toolchain_hashes: BTreeSet<String>,
}

impl ReceiptPolicy {
    /// Rotation is a local replacement of authority, independent of citation.
    pub fn replace_key(&mut self, previous: &str, public_key: [u8; 32]) -> String {
        let next = key_id(&hex::encode(public_key)).expect("fixed canonical Ed25519 key data");
        self.verifier_keys.remove(previous);
        self.verifier_keys
            .insert(next.clone(), hex::encode(public_key));
        next
    }
}

fn key_id(public_key_hex: &str) -> Option<String> {
    canonical_hash(
        "verifier-signer-key/v1",
        &json!({"algorithm":"ed25519","public_key_hex": public_key_hex}),
    )
    .ok()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReceiptEvidence {
    pub object_ref: String,
    pub receipt_root: Option<String>,
    pub verifier_key: Option<String>,
    pub source_ref: Option<String>,
    pub kind: &'static str,
    pub verification: &'static str,
    #[serde(skip)]
    pub(crate) invalid: bool,
    pub statement: Value,
}

pub(crate) fn collect_receipts(
    objects: &BTreeMap<&str, Option<Value>>,
    policy: &ReceiptPolicy,
    availability: impl Fn(&str) -> Option<bool>,
) -> BTreeMap<String, Vec<ReceiptEvidence>> {
    let mut result: BTreeMap<String, Vec<ReceiptEvidence>> = BTreeMap::new();
    for (object_ref, object) in objects {
        let Some(object) = object.as_ref().filter(|value| value["schema"] == SCHEMA) else {
            continue;
        };
        let statement = &object["statement"];
        let edge = statement["edge_ref"]
            .as_str()
            .and_then(|reference| objects.get(reference))
            .and_then(Option::as_ref);
        let claimed = string_ref(&statement["claim_ref"]);
        let intended = edge.and_then(|edge| string_ref(&edge["to_ref"]));
        let signature = signature_status(object, policy);
        let required = [
            "claim_ref",
            "recipe_ref",
            "evidence_ref",
            "edge_ref",
            "context_ref",
        ]
        .into_iter()
        .filter_map(|field| string_ref(&statement[field]))
        .chain(
            ["input_roots", "output_roots"]
                .into_iter()
                .flat_map(|field| {
                    statement[field]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(string_ref)
                }),
        );
        let (mut undeclared, mut missing) = (false, false);
        for reference in required {
            match availability(reference) {
                Some(false) => missing = true,
                Some(true) => {}
                None => undeclared = true,
            }
        }
        let verification = match signature {
            Err(reason) => reason,
            Ok(_) if undeclared => "binding_mismatch",
            Ok(_) if missing => "binding_unavailable",
            Ok(state) if edge.is_some_and(|edge| binding_matches(statement, edge, objects)) => {
                state
            }
            Ok(_) => "binding_mismatch",
        };
        let invalid = matches!(
            verification,
            "invalid_receipt" | "invalid_signature" | "binding_mismatch" | "policy_mismatch"
        );
        let invalid =
            invalid || (verification == "untrusted_verifier" && !policy.verifier_keys.is_empty());
        let evidence = ReceiptEvidence {
            object_ref: (*object_ref).to_owned(),
            receipt_root: string_ref(&object["receipt_root"]).map(str::to_owned),
            verifier_key: string_ref(&object["signer_key_id"]).map(str::to_owned),
            source_ref: edge
                .and_then(|value| string_ref(&value["from_ref"]))
                .map(str::to_owned),
            kind: "receipt",
            verification,
            invalid,
            statement: statement.clone(),
        };
        // Report a detached receipt under its own entry as well as any named claim.
        let subjects: BTreeSet<_> = [Some(*object_ref), claimed, intended]
            .into_iter()
            .flatten()
            .collect();
        for reference in subjects {
            result
                .entry(reference.to_owned())
                .or_default()
                .push(evidence.clone());
        }
    }
    result
}

fn signature_status(object: &Value, policy: &ReceiptPolicy) -> Result<&'static str, &'static str> {
    let invalid = "invalid_receipt";
    if !fields(
        object,
        &[
            "schema",
            "receipt_root",
            "algorithm",
            "signer_key_id",
            "signature_hex",
            "statement",
        ],
    ) || object["algorithm"] != "ed25519"
    {
        return Err(invalid);
    }
    let statement = &object["statement"];
    if !fields(
        statement,
        &[
            "schema",
            "claim_ref",
            "context_ref",
            "recipe_ref",
            "evidence_ref",
            "edge_ref",
            "input_roots",
            "verifier_id",
            "verifier_version",
            "result",
            "output_roots",
            "policy_hash",
            "toolchain_hash",
        ],
    ) || statement["schema"] != STATEMENT_SCHEMA
        || [
            "claim_ref",
            "recipe_ref",
            "evidence_ref",
            "edge_ref",
            "verifier_id",
            "policy_hash",
            "toolchain_hash",
        ]
        .iter()
        .any(|field| string_ref(&statement[*field]).is_none())
        || (!statement["context_ref"].is_null() && string_ref(&statement["context_ref"]).is_none())
        || sorted_refs(&statement["input_roots"]).is_none()
        || sorted_refs(&statement["output_roots"]).is_none()
        || statement["verifier_version"]
            .as_str()
            .is_none_or(str::is_empty)
        || !matches!(statement["result"].as_str(), Some("supports" | "refutes"))
    {
        return Err(invalid);
    }
    let signer = string_ref(&object["signer_key_id"]).ok_or(invalid)?;
    let signature = object["signature_hex"]
        .as_str()
        .and_then(decode_hex::<64>)
        .ok_or(invalid)?;
    let mut body = object.clone();
    body.as_object_mut().ok_or(invalid)?.remove("receipt_root");
    if canonical_hash("verifier-receipt/v1", &body).ok().as_deref()
        != string_ref(&object["receipt_root"])
    {
        return Err(invalid);
    }
    let Some(public_key_hex) = policy.verifier_keys.get(signer) else {
        return Ok("untrusted_verifier");
    };
    let public_key = decode_hex::<32>(public_key_hex).ok_or("policy_mismatch")?;
    if key_id(public_key_hex).as_deref() != Some(signer) {
        return Err("policy_mismatch");
    }
    let mut message = b"PopperPad\0".to_vec();
    message.extend_from_slice(&(STATEMENT_DOMAIN.len() as u16).to_be_bytes());
    message.extend_from_slice(STATEMENT_DOMAIN);
    message.extend_from_slice(&canonical_json_bytes(statement).map_err(|_| invalid)?);
    if !verify(&public_key, &signature, &message) {
        return Err("invalid_signature");
    }
    if !statement["verifier_id"]
        .as_str()
        .is_some_and(|key| policy.verifier_keys.contains_key(key))
        || !policy
            .accepted_versions
            .contains(statement["verifier_version"].as_str().ok_or(invalid)?)
        || !policy
            .accepted_policy_hashes
            .contains(string_ref(&statement["policy_hash"]).ok_or(invalid)?)
        || !policy
            .accepted_toolchain_hashes
            .contains(string_ref(&statement["toolchain_hash"]).ok_or(invalid)?)
    {
        return Err("policy_mismatch");
    }
    Ok("verified_signature")
}

fn binding_matches(
    statement: &Value,
    edge: &Value,
    objects: &BTreeMap<&str, Option<Value>>,
) -> bool {
    if edge["schema"] != "popperpad/edge/v1"
        || edge["edge_type"] != statement["result"]
        || edge["to_ref"] != statement["claim_ref"]
        || edge["context_ref"] != statement["context_ref"]
        || BINDING_REFS
            .iter()
            .any(|field| string_ref(&statement[*field]).is_none())
    {
        return false;
    }
    let Some(evidence_ref) = string_ref(&statement["evidence_ref"]) else {
        return false;
    };
    let Some(inputs) = sorted_refs(&edge["evidence_refs"]) else {
        return false;
    };
    if inputs
        .binary_search_by(|value| value.as_str().cmp(evidence_ref))
        .is_err()
    {
        return false;
    }
    let Some(Some(evidence)) = objects.get(evidence_ref) else {
        return false;
    };
    if evidence["schema"] != "popperpad/evidence/v1"
        || evidence["result"]["status"] != "pass"
        || evidence["context_ref"] != statement["context_ref"]
        || evidence["recipe_ref"] != statement["recipe_ref"]
        || evidence["subject_refs"] != statement["input_roots"]
        || !evidence["subject_refs"]
            .as_array()
            .is_some_and(|refs| refs.contains(&statement["claim_ref"]))
    {
        return false;
    }
    let Some(items) = evidence["outputs"]
        .as_array()
        .or_else(|| evidence.get("outputs").is_none().then_some(&EMPTY))
    else {
        return false;
    };
    let mut outputs = BTreeSet::new();
    for item in items {
        let Some(reference) = string_ref(&item["ref"]) else {
            return false;
        };
        if !outputs.insert(reference) {
            return false;
        }
    }
    for field in ["stdout_ref", "stderr_ref"] {
        if !evidence[field].is_null() && evidence[field] != "" {
            let Some(reference) = string_ref(&evidence[field]) else {
                return false;
            };
            if !outputs.insert(reference) {
                return false;
            }
        }
    }
    json!(outputs) == statement["output_roots"]
}

static EMPTY: Vec<Value> = Vec::new();
