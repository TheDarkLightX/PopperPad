//! Signed statements of verifiers about one truth edge, and which of them an importer admits.

use crate::codec::{canonical_json_bytes, domain_frame};
use crate::ed25519_keys::require_holder;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::object;
use crate::pyrepr::repr;
use crate::refs::{closed_text, is_ref};
use crate::result::{Committed, Decision, Reject};
use crate::verifier::{exact_hash, public_key_bytes, public_key_ref, signature_bytes};
use std::convert::Infallible;

const STATEMENT_SCHEMA: &str = "popperpad/verifier-statement/v1";
const RECEIPT_SCHEMA: &str = "popperpad/verifier-receipt/v1";
const VERIFIER_KEY_DOMAIN: &str = "verifier-signer-key/v1";
const STATEMENT_DOMAIN: &str = "verifier-statement/v1";
const RECEIPT_DOMAIN: &str = "verifier-receipt/v1";
const STATEMENT_FIELDS: [&str; 13] = [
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
];
const RECEIPT_FIELDS: [&str; 6] = [
    "schema",
    "receipt_root",
    "algorithm",
    "signer_key_id",
    "signature_hex",
    "statement",
];

closed_text!(VerifierResult { Supports = "supports", Refutes = "refutes" });
closed_text!(ReceiptSignatureAlgorithm { Ed25519 = "ed25519" });

pub(crate) fn require_ref(field: &str, value: &str) -> Result<()> {
    if is_ref(value) {
        return Ok(());
    }
    Err(Error::value(format!(
        "{field} must be a lowercase sha256 ref"
    )))
}

pub(crate) fn require_ref_list(field: &str, values: &[String]) -> Result<()> {
    if !values.iter().all(|value| is_ref(value)) {
        return Err(Error::wrong_type(format!(
            "{field} must be a tuple of sha256 refs"
        )));
    }
    require_sorted(field, values)
}

pub(crate) fn require_sorted(field: &str, values: &[String]) -> Result<()> {
    if is_sorted_unique(values) {
        return Ok(());
    }
    Err(Error::value(format!("{field} must be sorted and unique")))
}

pub(crate) fn is_sorted_unique(values: &[String]) -> bool {
    values.windows(2).all(|pair| pair[0] < pair[1])
}

pub fn verifier_key_ref(_: ReceiptSignatureAlgorithm, public_key: &[u8]) -> Result<String> {
    Ok(public_key_ref(
        VERIFIER_KEY_DOMAIN,
        &public_key_bytes(public_key)?,
    ))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedVerifierV1 {
    key_id: String,
    algorithm: ReceiptSignatureAlgorithm,
    public_key: [u8; 32],
}

impl TrustedVerifierV1 {
    pub fn new(
        key_id: String,
        algorithm: ReceiptSignatureAlgorithm,
        public_key: &[u8],
    ) -> Result<Self> {
        let public_key = public_key_bytes(public_key)?;
        if key_id != public_key_ref(VERIFIER_KEY_DOMAIN, &public_key) {
            return Err(Error::value(
                "key_id does not identify the supplied verifier key",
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
    pub const fn algorithm(&self) -> ReceiptSignatureAlgorithm {
        self.algorithm
    }

    #[must_use]
    pub const fn public_key(&self) -> &[u8; 32] {
        &self.public_key
    }
}

/// The truth edge that a statement is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingFields {
    pub claim_ref: String,
    pub context_ref: Option<String>,
    pub recipe_ref: String,
    pub evidence_ref: String,
    pub edge_ref: String,
    pub input_roots: Vec<String>,
    pub result: VerifierResult,
    pub output_roots: Vec<String>,
}

impl BindingFields {
    /// The statement checks refs of its own before the context.
    fn check(&self, statement_refs: &[(&str, &String)]) -> Result<()> {
        let refs = [
            ("claim_ref", &self.claim_ref),
            ("recipe_ref", &self.recipe_ref),
            ("evidence_ref", &self.evidence_ref),
            ("edge_ref", &self.edge_ref),
        ];
        for (field, value) in refs.iter().chain(statement_refs) {
            require_ref(field, value)?;
        }
        if let Some(context_ref) = &self.context_ref {
            require_ref("context_ref", context_ref)?;
        }
        require_ref_list("input_roots", &self.input_roots)?;
        require_ref_list("output_roots", &self.output_roots)
    }
}

/// [`BindingFields`] with valid refs, taken from an edge and its evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruthReceiptBinding(BindingFields);

impl TruthReceiptBinding {
    pub fn new(fields: BindingFields) -> Result<Self> {
        fields.check(&[])?;
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &BindingFields {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementFields {
    pub binding: BindingFields,
    pub verifier_id: String,
    pub verifier_version: String,
    pub policy_hash: String,
    pub toolchain_hash: String,
}

/// [`StatementFields`] with valid refs and a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifierStatementV1(StatementFields);

impl VerifierStatementV1 {
    pub fn new(fields: StatementFields) -> Result<Self> {
        fields.binding.check(&[
            ("verifier_id", &fields.verifier_id),
            ("policy_hash", &fields.policy_hash),
            ("toolchain_hash", &fields.toolchain_hash),
        ])?;
        if fields.verifier_version.is_empty() {
            return Err(Error::wrong_type(
                "verifier_version must be a non-empty string",
            ));
        }
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &StatementFields {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifierReceiptV1 {
    statement: VerifierStatementV1,
    signer_key_id: String,
    algorithm: ReceiptSignatureAlgorithm,
    signature: [u8; 64],
}

impl VerifierReceiptV1 {
    pub fn new(
        statement: VerifierStatementV1,
        signer_key_id: String,
        algorithm: ReceiptSignatureAlgorithm,
        signature: &[u8],
    ) -> Result<Self> {
        require_ref("signer_key_id", &signer_key_id)?;
        if signer_key_id != statement.0.verifier_id {
            return Err(Error::value(
                "signer_key_id must equal statement verifier_id",
            ));
        }
        Ok(Self {
            statement,
            signer_key_id,
            algorithm,
            signature: signature_bytes(signature)?,
        })
    }

    #[must_use]
    pub const fn statement(&self) -> &VerifierStatementV1 {
        &self.statement
    }

    #[must_use]
    pub fn signer_key_id(&self) -> &str {
        &self.signer_key_id
    }

    #[must_use]
    pub const fn algorithm(&self) -> ReceiptSignatureAlgorithm {
        self.algorithm
    }

    #[must_use]
    pub const fn signature(&self) -> &[u8; 64] {
        &self.signature
    }
}

/// A receipt whose signature the shell has verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedVerifierReceiptV1 {
    receipt: VerifierReceiptV1,
    receipt_root: String,
}

impl AuthenticatedVerifierReceiptV1 {
    pub fn new(receipt: VerifierReceiptV1, receipt_root: String) -> Result<Self> {
        require_ref("receipt_root", &receipt_root)?;
        if receipt_root != verifier_receipt_root(&receipt) {
            return Err(Error::value("receipt_root does not identify receipt"));
        }
        Ok(Self {
            receipt,
            receipt_root,
        })
    }

    #[must_use]
    pub const fn receipt(&self) -> &VerifierReceiptV1 {
        &self.receipt
    }

    #[must_use]
    pub fn receipt_root(&self) -> &str {
        &self.receipt_root
    }
}

#[must_use]
pub fn verifier_statement_json(statement: &VerifierStatementV1) -> Json {
    let statement = &statement.0;
    let binding = &statement.binding;
    object! {
        "claim_ref" => &binding.claim_ref,
        "context_ref" => binding.context_ref.as_ref(),
        "edge_ref" => &binding.edge_ref,
        "evidence_ref" => &binding.evidence_ref,
        "input_roots" => binding.input_roots.clone(),
        "output_roots" => binding.output_roots.clone(),
        "policy_hash" => &statement.policy_hash,
        "recipe_ref" => &binding.recipe_ref,
        "result" => binding.result,
        "schema" => STATEMENT_SCHEMA,
        "toolchain_hash" => &statement.toolchain_hash,
        "verifier_id" => &statement.verifier_id,
        "verifier_version" => &statement.verifier_version,
    }
}

/// The bytes a verifier signs.
#[must_use]
pub fn verifier_statement_signing_bytes(statement: &VerifierStatementV1) -> Vec<u8> {
    canonical_json_bytes(&verifier_statement_json(statement))
        .and_then(|encoded| domain_frame(STATEMENT_DOMAIN, &encoded))
        .expect("a valid domain, and a statement without floats")
}

fn receipt_body(receipt: &VerifierReceiptV1) -> Json {
    object! {
        "algorithm" => receipt.algorithm,
        "schema" => RECEIPT_SCHEMA,
        "signature_hex" => hex::encode(receipt.signature),
        "signer_key_id" => &receipt.signer_key_id,
        "statement" => verifier_statement_json(&receipt.statement),
    }
}

#[must_use]
pub fn verifier_receipt_root(receipt: &VerifierReceiptV1) -> String {
    exact_hash(RECEIPT_DOMAIN, &receipt_body(receipt))
}

#[must_use]
pub fn verifier_receipt_object(receipt: &VerifierReceiptV1) -> Json {
    let mut object = receipt_body(receipt);
    if let Json::Object(fields) = &mut object {
        let root = verifier_receipt_root(receipt);
        fields.insert("receipt_root".to_owned(), root.into());
        fields.sort_unstable_keys();
    }
    object
}

pub fn parse_verifier_receipt_object(raw: &Json) -> std::result::Result<VerifierReceiptV1, Reject> {
    read_receipt(raw)
        .map_err(|error| Reject::new("INVALID_VERIFIER_RECEIPT").with("reason", error.message))
}

fn read_receipt(raw: &Json) -> Result<VerifierReceiptV1> {
    let raw = exact_object("receipt", raw, &RECEIPT_FIELDS)?;
    let statement = exact_object("receipt statement", &raw["statement"], &STATEMENT_FIELDS)?;
    for (value, supported, part) in [
        (&statement["schema"], STATEMENT_SCHEMA, "statement schema"),
        (&raw["schema"], RECEIPT_SCHEMA, "receipt schema"),
        (&raw["algorithm"], "ed25519", "receipt algorithm"),
    ] {
        if value.as_str() != Some(supported) {
            return Err(Error::value(format!("unsupported verifier {part}")));
        }
    }
    let signature = read_signature(&raw["signature_hex"])?;
    let receipt = VerifierReceiptV1::new(
        read_statement(statement)?,
        text(&raw["signer_key_id"]),
        ReceiptSignatureAlgorithm::Ed25519,
        &signature,
    )?;
    if raw["receipt_root"].as_str() != Some(&verifier_receipt_root(&receipt)) {
        return Err(Error::value("receipt_root mismatch"));
    }
    Ok(receipt)
}

fn read_statement(raw: &Map) -> Result<VerifierStatementV1> {
    let input_roots = texts("input_roots", &raw["input_roots"])?;
    let result = raw["result"]
        .as_str()
        .and_then(VerifierResult::parse)
        .ok_or_else(|| {
            let shown = repr(&raw["result"]);
            Error::value(format!("{shown} is not a valid VerifierResult"))
        })?;
    let output_roots = texts("output_roots", &raw["output_roots"])?;
    let context_ref = &raw["context_ref"];
    VerifierStatementV1::new(StatementFields {
        binding: BindingFields {
            claim_ref: text(&raw["claim_ref"]),
            context_ref: (!context_ref.is_null()).then(|| text(context_ref)),
            recipe_ref: text(&raw["recipe_ref"]),
            evidence_ref: text(&raw["evidence_ref"]),
            edge_ref: text(&raw["edge_ref"]),
            input_roots,
            result,
            output_roots,
        },
        verifier_id: text(&raw["verifier_id"]),
        verifier_version: text(&raw["verifier_version"]),
        policy_hash: text(&raw["policy_hash"]),
        toolchain_hash: text(&raw["toolchain_hash"]),
    })
}

fn exact_object<'a>(what: &str, value: &'a Json, fields: &[&str]) -> Result<&'a Map> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::wrong_type(format!("{what} must be an owned object")))?;
    if object.len() == fields.len() && fields.iter().all(|field| object.contains_key(*field)) {
        return Ok(object);
    }
    Err(Error::value(format!(
        "{what} has unknown or missing fields"
    )))
}

/// A value that is not text becomes an empty text, which every field refuses with the same words.
fn text(value: &Json) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn texts(field: &str, value: &Json) -> Result<Vec<String>> {
    let items = value
        .as_array()
        .ok_or_else(|| Error::wrong_type(format!("{field} must be an array")))?;
    Ok(items.iter().map(text).collect())
}

fn read_signature(value: &Json) -> Result<Vec<u8>> {
    value
        .as_str()
        .filter(|text| text.chars().count() == 128 && text.to_lowercase() == *text)
        .ok_or_else(|| Error::value("signature_hex must be lowercase 64-byte hex"))
        .and_then(from_hex)
}

/// Python's `bytes.fromhex`. It skips white space between two bytes, so a signature can turn out too short.
fn from_hex(text: &str) -> Result<Vec<u8>> {
    let refused = |at| {
        Error::value(format!(
            "non-hexadecimal number found in fromhex() arg at position {at}"
        ))
    };
    if let Some(at) = text.chars().position(|character| !character.is_ascii()) {
        return Err(refused(at));
    }
    let mut digits = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(byte) = text.as_bytes().get(at) {
        if matches!(byte, b' ' | b'\t'..=b'\r') {
            at += 1;
            continue;
        }
        for at in [at, at + 1] {
            match text.as_bytes().get(at) {
                Some(digit) if digit.is_ascii_hexdigit() => digits.push(char::from(*digit)),
                _ => return Err(refused(at)),
            }
        }
        at += 2;
    }
    Ok(hex::decode(digits).expect("pairs of hexadecimal digits"))
}

/// The lists an importer's policy allows.
#[derive(Debug, Clone, Copy)]
pub struct AcceptedReceipts<'a> {
    pub verifier_ids: &'a [String],
    pub verifier_versions: &'a [String],
    pub policy_hashes: &'a [String],
    pub toolchain_hashes: &'a [String],
}

pub type VerifierReceiptDecision =
    Decision<VerifierStatementV1, Infallible, AuthenticatedVerifierReceiptV1>;

/// Admits a receipt that the policy accepts for exactly this truth edge.
pub fn admit_authenticated_verifier_receipt(
    authenticated: &AuthenticatedVerifierReceiptV1,
    binding: &TruthReceiptBinding,
    accepted: &AcceptedReceipts<'_>,
) -> VerifierReceiptDecision {
    let statement = authenticated.receipt.statement.fields();
    for (code, field, value, accepted) in [
        (
            "UNTRUSTED_VERIFIER",
            "verifier_id",
            &statement.verifier_id,
            accepted.verifier_ids,
        ),
        (
            "UNACCEPTED_VERIFIER_VERSION",
            "verifier_version",
            &statement.verifier_version,
            accepted.verifier_versions,
        ),
        (
            "RECEIPT_POLICY_MISMATCH",
            "policy_hash",
            &statement.policy_hash,
            accepted.policy_hashes,
        ),
        (
            "TOOLCHAIN_MISMATCH",
            "toolchain_hash",
            &statement.toolchain_hash,
            accepted.toolchain_hashes,
        ),
    ] {
        if !accepted.contains(value) {
            return Err(Reject::new(code).with(field, value));
        }
    }
    if statement.binding != binding.0 {
        return Err(Reject::new("REPLAY_BINDING_MISMATCH")
            .with("receipt_root", &authenticated.receipt_root));
    }
    Ok(Committed {
        next_state: authenticated.receipt.statement.clone(),
        effects: Vec::new(),
        receipt: authenticated.clone(),
        failure: None,
    })
}
