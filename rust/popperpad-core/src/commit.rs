//! Commits: the payloads, effects, receipt and log record that are published together or not at all.
//!
//! Every hash in a record is derived from the other fields, so a record is valid exactly when deriving it again
//! gives the same record.

use crate::codec::{canonical_hash, canonical_json_bytes, sha256_bytes};
use crate::error::{Error, Result};
use crate::json::{Json, Map, MAX_INT_DIGITS};
use crate::object;
use crate::refs::{closed_text, is_ref};
use crate::result::Reject;
use crate::schemas::LOG_SCHEMA_V1;
use crate::values::{freeze_json, FrozenDict};
use num_bigint::Sign;
use std::collections::BTreeSet;

pub const LOG_SCHEMA_V2: &str = "popperpad/log_record/v2";

const RECORD_FIELDS: &[&str] = &[
    "schema",
    "op",
    "created_at",
    "prev_record_hash",
    "commit_root",
    "objects",
    "blobs",
    "outbox",
    "receipt",
    "record_hash",
];
const RECEIPT_FIELDS: &[&str] = &[
    "version",
    "pre_state_root",
    "command_hash",
    "evidence_root",
    "policy_version",
    "core_version",
    "replay_id",
    "next_state_root",
    "effect_plan_hash",
];

closed_text!(
    /// New commits have a V2 receipt, whose command also binds the time, the evidence and the effects. Logs of
    /// existing pads hold V1 receipts.
    ReceiptVersion { V1 = "popperpad/receipt/v1", V2 = "popperpad/receipt/v2" }
);

impl ReceiptVersion {
    fn hash(self, domain: &str, value: &Json) -> Result<String> {
        let version = match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        };
        canonical_hash(&format!("{domain}/{version}"), value)
    }
}

/// What a commit's import policy says about who vouches for its objects.
#[must_use]
pub fn logical_authority_scope(policy_version: &str) -> Option<&'static str> {
    let policy = policy_version.strip_prefix("popperpad-import-policy/")?;
    Some(if policy.starts_with("v2/trusted-receipt/") {
        "import_trusted_receipt"
    } else {
        "import_quarantined"
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectWrite {
    reference: String,
    schema: String,
    payload: Vec<u8>,
}

impl ObjectWrite {
    pub fn new(reference: String, schema: String, payload: Vec<u8>) -> Result<Self> {
        require_ref("ref", Some(&reference))?;
        require_string("schema", Some(&schema))?;
        Ok(Self {
            reference,
            schema,
            payload,
        })
    }

    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    #[must_use]
    pub fn schema(&self) -> &str {
        &self.schema
    }

    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    fn row(&self) -> Json {
        object! {"ref" => &self.reference, "schema" => &self.schema, "bytes" => self.payload.len()}
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobWrite {
    reference: String,
    media_type: String,
    payload: Vec<u8>,
}

impl BlobWrite {
    pub fn new(reference: String, media_type: String, payload: Vec<u8>) -> Result<Self> {
        require_ref("ref", Some(&reference))?;
        require_string("media_type", Some(&media_type))?;
        Ok(Self {
            reference,
            media_type,
            payload,
        })
    }

    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    #[must_use]
    pub fn media_type(&self) -> &str {
        &self.media_type
    }

    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    fn row(&self) -> Json {
        object! {"ref" => &self.reference, "media_type" => &self.media_type, "bytes" => self.payload.len()}
    }
}

/// An effect for the shell to deliver after the commit. Its identity makes a repeated delivery recognisable.
#[derive(Debug, Clone, PartialEq)]
pub struct OutboxEffect {
    effect_id: String,
    kind: String,
    payload: FrozenDict,
}

impl OutboxEffect {
    pub fn new(effect_id: String, kind: String, payload: FrozenDict) -> Result<Self> {
        require_ref("effect_id", Some(&effect_id))?;
        require_string("kind", Some(&kind))?;
        Ok(Self {
            effect_id,
            kind,
            payload,
        })
    }

    #[must_use]
    pub fn effect_id(&self) -> &str {
        &self.effect_id
    }

    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    #[must_use]
    pub fn payload(&self) -> &FrozenDict {
        &self.payload
    }

    fn row(&self) -> Json {
        object! {"effect_id" => &self.effect_id, "kind" => &self.kind, "payload" => &self.payload}
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiptDraft {
    version: String,
    pre_state_root: String,
    command_hash: String,
    evidence_root: String,
    policy_version: String,
    core_version: String,
    replay_id: String,
    next_state_root: String,
    effect_plan_hash: String,
}

impl ReceiptDraft {
    /// Python's `ReceiptDraft(**value)`.
    pub fn from_json(value: &Json) -> Result<Self> {
        let field = |name: &str| value.get(name).and_then(Json::as_str);
        let filled = |name: &str| require_string(name, field(name)).map(str::to_owned);
        let text = |name: &str| {
            field(name)
                .map(str::to_owned)
                .ok_or_else(|| Error::wrong_type(format!("{name} must be a string")))
        };
        Ok(Self {
            version: filled("version")?,
            command_hash: filled("command_hash")?,
            policy_version: filled("policy_version")?,
            core_version: filled("core_version")?,
            replay_id: filled("replay_id")?,
            next_state_root: filled("next_state_root")?,
            effect_plan_hash: filled("effect_plan_hash")?,
            pre_state_root: text("pre_state_root")?,
            evidence_root: text("evidence_root")?,
        })
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "version" => &self.version,
            "pre_state_root" => &self.pre_state_root,
            "command_hash" => &self.command_hash,
            "evidence_root" => &self.evidence_root,
            "policy_version" => &self.policy_version,
            "core_version" => &self.core_version,
            "replay_id" => &self.replay_id,
            "next_state_root" => &self.next_state_root,
            "effect_plan_hash" => &self.effect_plan_hash,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommitBundle {
    expected_head: String,
    commit_root: String,
    record_hash: String,
    objects: Vec<ObjectWrite>,
    blobs: Vec<BlobWrite>,
    outbox: Vec<OutboxEffect>,
    receipt: ReceiptDraft,
    record: FrozenDict,
}

impl CommitBundle {
    /// A bundle whose parts need not fit together. [`validate_commit_bundle`] says whether they do.
    #[allow(clippy::too_many_arguments)] // one for each field of the reference
    pub fn new(
        expected_head: String,
        commit_root: String,
        record_hash: String,
        objects: Vec<ObjectWrite>,
        blobs: Vec<BlobWrite>,
        outbox: Vec<OutboxEffect>,
        receipt: ReceiptDraft,
        record: FrozenDict,
    ) -> Result<Self> {
        require_ref("commit_root", Some(&commit_root))?;
        require_ref("record_hash", Some(&record_hash))?;
        Ok(Self {
            expected_head,
            commit_root,
            record_hash,
            objects,
            blobs,
            outbox,
            receipt,
            record,
        })
    }

    #[must_use]
    pub fn expected_head(&self) -> &str {
        &self.expected_head
    }

    #[must_use]
    pub fn commit_root(&self) -> &str {
        &self.commit_root
    }

    #[must_use]
    pub fn record_hash(&self) -> &str {
        &self.record_hash
    }

    #[must_use]
    pub fn objects(&self) -> &[ObjectWrite] {
        &self.objects
    }

    #[must_use]
    pub fn blobs(&self) -> &[BlobWrite] {
        &self.blobs
    }

    #[must_use]
    pub fn outbox(&self) -> &[OutboxEffect] {
        &self.outbox
    }

    #[must_use]
    pub fn receipt(&self) -> &ReceiptDraft {
        &self.receipt
    }

    #[must_use]
    pub fn record(&self) -> &FrozenDict {
        &self.record
    }

    /// The commit as the index reads it, see [`LogicalCommit`]. Only a record without `created_at` has no answer.
    pub fn logical_records(&self) -> Result<Vec<Json>> {
        if self.objects.is_empty() && self.blobs.is_empty() {
            return Ok(Vec::new());
        }
        let created_at = self
            .record
            .get("created_at")
            .ok_or_else(|| Error::new("KeyError", "'created_at'"))?;
        let commit = LogicalCommit {
            created_at: created_at.clone(),
            record_hash: self.record_hash.clone(),
            authority_scope: logical_authority_scope(&self.receipt.policy_version),
        };
        let objects = self
            .objects
            .iter()
            .map(|item| commit.add_object(&item.reference, &item.schema));
        let blobs = self
            .blobs
            .iter()
            .map(|item| commit.add_blob(&item.reference, &item.media_type));
        Ok(objects.chain(blobs).collect())
    }
}

/// What the `add_object` and `add_blob` records of one commit have in common. Logs of the first format hold such
/// records themselves, and the index and the doctor read only them.
pub(crate) struct LogicalCommit {
    pub created_at: Json,
    pub record_hash: String,
    pub authority_scope: Option<&'static str>,
}

impl LogicalCommit {
    pub fn add_object(&self, reference: &str, schema: &str) -> Json {
        let mut record = Map::from([
            ("schema".to_owned(), LOG_SCHEMA_V1.into()),
            ("op".to_owned(), "add_object".into()),
            ("created_at".to_owned(), self.created_at.clone()),
            ("obj_ref".to_owned(), reference.into()),
            ("obj_schema".to_owned(), schema.into()),
            (
                "commit_record_hash".to_owned(),
                self.record_hash.as_str().into(),
            ),
        ]);
        if let Some(scope) = self.authority_scope {
            record.insert("authority_scope".to_owned(), scope.into());
        }
        Json::Object(record)
    }

    pub fn add_blob(&self, reference: &str, media_type: &str) -> Json {
        object! {
            "schema" => LOG_SCHEMA_V1,
            "op" => "add_blob",
            "created_at" => self.created_at.clone(),
            "blob_ref" => reference,
            "media_type" => media_type,
            "commit_record_hash" => &self.record_hash,
        }
    }
}

/// A log record of a commit whose hashes were all derived again.
#[derive(Debug, Clone, PartialEq)]
pub struct ValidatedCommitRecord {
    expected_head: String,
    receipt_version: ReceiptVersion,
    record_hash: String,
    record: FrozenDict,
}

impl ValidatedCommitRecord {
    #[must_use]
    pub fn expected_head(&self) -> &str {
        &self.expected_head
    }

    #[must_use]
    pub fn receipt_version(&self) -> ReceiptVersion {
        self.receipt_version
    }

    #[must_use]
    pub fn record_hash(&self) -> &str {
        &self.record_hash
    }

    #[must_use]
    pub fn record(&self) -> &FrozenDict {
        &self.record
    }
}

pub(crate) fn reject(code: &str, reason: impl Into<String>) -> Reject {
    Reject::new(code).with("reason", reason.into())
}

pub(crate) fn require_string<'a>(name: &str, text: Option<&'a str>) -> Result<&'a str> {
    text.filter(|text| !text.is_empty())
        .ok_or_else(|| Error::wrong_type(format!("{name} must be a non-empty string")))
}

fn require_ref<'a>(name: &str, text: Option<&'a str>) -> Result<&'a str> {
    text.filter(|text| is_ref(text))
        .ok_or_else(|| Error::wrong_type(format!("{name} must be a sha256 ref")))
}

/// A reference, or empty text for the state before the first commit.
pub(crate) fn is_root(text: &str) -> bool {
    text.is_empty() || is_ref(text)
}

/// The text that `value in {...}` looks for. Python cannot look for a value that has no hash.
pub(crate) fn hashable_text(value: &Json) -> Result<Option<&str>> {
    match value {
        Json::Array(_) | Json::Object(_) => Err(Error::wrong_type(format!(
            "unhashable type: '{}'",
            value.type_name()
        ))),
        _ => Ok(value.as_str()),
    }
}

/// The fields of a commit that are plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitHeader {
    pub expected_head: String,
    pub created_at: String,
    pub evidence_root: String,
    pub policy_version: String,
    pub core_version: String,
}

impl CommitHeader {
    /// A header without evidence and with the versions that [`plan_commit`] has by default.
    #[must_use]
    pub fn new(expected_head: impl Into<String>, created_at: impl Into<String>) -> Self {
        Self {
            expected_head: expected_head.into(),
            created_at: created_at.into(),
            evidence_root: String::new(),
            policy_version: "popperpad-policy/v1".to_owned(),
            core_version: "popperpad-core/v1".to_owned(),
        }
    }

    /// The same with the policy that [`plan_prevalidated_commit`] has by default.
    #[must_use]
    pub fn for_import(expected_head: impl Into<String>, created_at: impl Into<String>) -> Self {
        Self {
            policy_version: "popperpad-import-policy/v1".to_owned(),
            ..Self::new(expected_head, created_at)
        }
    }

    fn check(&self) -> Result<(), Reject> {
        let (code, reason) = if !is_root(&self.expected_head) {
            (
                "INVALID_PRE_STATE_ROOT",
                "expected_head must be empty or sha256:<64hex>",
            )
        } else if self.created_at.is_empty() {
            (
                "INVALID_CREATED_AT",
                "created_at must be a non-empty string",
            )
        } else if !is_root(&self.evidence_root) {
            (
                "INVALID_EVIDENCE_ROOT",
                "evidence_root must be empty or sha256:<64hex>",
            )
        } else if self.policy_version.is_empty() {
            (
                "INVALID_POLICY_VERSION",
                "policy_version must be a non-empty string",
            )
        } else if self.core_version.is_empty() {
            (
                "INVALID_CORE_VERSION",
                "core_version must be a non-empty string",
            )
        } else {
            return Ok(());
        };
        Err(reject(code, reason))
    }
}

/// Payload bytes, and their schema or media type.
pub type Payload = (Vec<u8>, String);

/// Plan one commit of objects, blobs and effects.
pub fn plan_commit(
    header: &CommitHeader,
    objects: &[Json],
    blobs: Vec<Payload>,
    outbox: &[(String, Json)],
) -> Result<CommitBundle, Reject> {
    header.check()?;
    let mut refs = BTreeSet::new();
    let mut writes = Vec::with_capacity(objects.len());
    for value in objects {
        let frozen = freeze_payload(value)?;
        let schema = frozen.get("schema").and_then(Json::as_str);
        let schema = require_schema(schema.unwrap_or_default())?;
        let payload = encode_payload(&frozen)?;
        writes.push(ObjectWrite {
            reference: new_ref(&payload, "object", &mut refs)?,
            schema: schema.to_owned(),
            payload,
        });
    }
    finish_plan(header, writes, blobs, outbox, refs)
}

/// Plan one commit of objects whose canonical bytes and schemas the shell has checked. They may be of the first
/// format, which allows numbers that [`plan_commit`] refuses.
pub fn plan_prevalidated_commit(
    header: &CommitHeader,
    objects: Vec<Payload>,
    blobs: Vec<Payload>,
) -> Result<CommitBundle, Reject> {
    header.check()?;
    let mut refs = BTreeSet::new();
    let mut writes = Vec::with_capacity(objects.len());
    for (payload, schema) in objects {
        require_schema(&schema)?;
        writes.push(ObjectWrite {
            reference: new_ref(&payload, "object", &mut refs)?,
            schema,
            payload,
        });
    }
    finish_plan(header, writes, blobs, &[], refs)
}

/// The part that both planners share: `refs` are those of the objects.
fn finish_plan(
    header: &CommitHeader,
    objects: Vec<ObjectWrite>,
    blobs: Vec<Payload>,
    outbox: &[(String, Json)],
    mut refs: BTreeSet<String>,
) -> Result<CommitBundle, Reject> {
    let mut blob_writes = Vec::with_capacity(blobs.len());
    for (payload, media_type) in blobs {
        if media_type.is_empty() {
            return Err(reject(
                "INVALID_MEDIA_TYPE",
                "blob media type must be a non-empty string",
            ));
        }
        blob_writes.push(BlobWrite {
            reference: new_ref(&payload, "object/blob", &mut refs)?,
            media_type,
            payload,
        });
    }
    let mut intents = Vec::with_capacity(outbox.len());
    for (kind, payload) in outbox {
        if kind.is_empty() {
            return Err(reject(
                "INVALID_EFFECT",
                "effect kind must be a non-empty string",
            ));
        }
        let payload = freeze_payload(payload)?;
        check_integers(payload.as_json()).map_err(invalid_object)?;
        intents.push((kind.clone(), payload));
    }

    let object_rows: Vec<Json> = objects.iter().map(ObjectWrite::row).collect();
    let blob_rows: Vec<Json> = blob_writes.iter().map(BlobWrite::row).collect();
    let derived = derive_commit_record(
        ReceiptVersion::V2,
        header,
        &object_rows.into(),
        &blob_rows.into(),
        intents,
    )
    // Only an effect's payload can fail here: it lies a few levels deep in the record.
    .map_err(invalid_object)?;
    Ok(CommitBundle {
        expected_head: header.expected_head.clone(),
        commit_root: derived.receipt.next_state_root.clone(),
        record_hash: derived.record_hash,
        objects,
        blobs: blob_writes,
        outbox: derived.outbox,
        receipt: derived.receipt,
        record: derived.record,
    })
}

fn require_schema(schema: &str) -> Result<&str, Reject> {
    if schema.is_empty() {
        return Err(reject(
            "INVALID_OBJECT_SCHEMA",
            "every object must carry a non-empty schema",
        ));
    }
    Ok(schema)
}

/// The payload's reference, unless the commit writes it already.
fn new_ref(payload: &[u8], kind: &str, refs: &mut BTreeSet<String>) -> Result<String, Reject> {
    let reference = sha256_bytes(payload);
    if !refs.insert(reference.clone()) {
        let reason = format!("duplicate {kind} ref: {reference}");
        return Err(reject("DUPLICATE_WRITE", reason));
    }
    Ok(reference)
}

fn invalid_object(error: Error) -> Reject {
    reject("INVALID_OBJECT", error.message)
}

fn freeze_payload(value: &Json) -> Result<FrozenDict, Reject> {
    match value {
        Json::Object(map) => FrozenDict::new(map).map_err(invalid_object),
        other => {
            freeze_json(other).map_err(invalid_object)?;
            Err(reject("INVALID_OBJECT", "object payload must be a mapping"))
        }
    }
}

fn encode_payload(frozen: &FrozenDict) -> Result<Vec<u8>, Reject> {
    check_integers(frozen.as_json())
        .and_then(|()| canonical_json_bytes(frozen.as_json()))
        .map_err(invalid_object)
}

/// Python refuses to write an integer that it would refuse to read.
pub(crate) fn check_integers(value: &Json) -> Result<()> {
    match value {
        Json::Int(number) => {
            // An integer of so many digits has at least three bits for each.
            let is_long = number.bits() > 3 * MAX_INT_DIGITS as u64
                && number.magnitude().to_string().len() > MAX_INT_DIGITS;
            if is_long {
                return Err(Error::value(format!(
                    "Exceeds the limit ({MAX_INT_DIGITS} digits) for integer string conversion; \
                     use sys.set_int_max_str_digits() to increase the limit"
                )));
            }
            Ok(())
        }
        Json::Array(items) => items.iter().try_for_each(check_integers),
        Json::Object(map) => map.values().try_for_each(check_integers),
        _ => Ok(()),
    }
}

/// Everything in a commit that follows from the rest of it. The receipt's `next_state_root` is the commit root.
struct Derived {
    receipt: ReceiptDraft,
    outbox: Vec<OutboxEffect>,
    record_hash: String,
    record: FrozenDict,
}

fn derive_commit_record(
    version: ReceiptVersion,
    header: &CommitHeader,
    objects: &Json,
    blobs: &Json,
    intents: Vec<(String, FrozenDict)>,
) -> Result<Derived> {
    let command = match version {
        ReceiptVersion::V1 => object! {
            "expected_head" => &header.expected_head,
            "objects" => objects.clone(),
            "blobs" => blobs.clone(),
            "policy_version" => &header.policy_version,
            "core_version" => &header.core_version,
        },
        ReceiptVersion::V2 => {
            let intents: Vec<Json> = intents
                .iter()
                .map(|(kind, payload)| object! {"kind" => kind, "payload" => payload})
                .collect();
            object! {
                "expected_head" => &header.expected_head,
                "created_at" => &header.created_at,
                "evidence_root" => &header.evidence_root,
                "objects" => objects.clone(),
                "blobs" => blobs.clone(),
                "outbox" => intents,
                "policy_version" => &header.policy_version,
                "core_version" => &header.core_version,
            }
        }
    };
    let command_hash = version.hash("commit-command", &command)?;
    let replay =
        object! {"pre_state_root" => &header.expected_head, "command_hash" => &command_hash};
    let replay_id = version.hash("replay-id", &replay)?;
    let outbox: Vec<OutboxEffect> = intents
        .into_iter()
        .enumerate()
        .map(|(index, (kind, payload))| {
            let identity = object! {
                "replay_id" => &replay_id,
                "index" => index,
                "kind" => &kind,
                "payload" => &payload,
            };
            Ok(OutboxEffect {
                effect_id: version.hash("outbox-effect-id", &identity)?,
                kind,
                payload,
            })
        })
        .collect::<Result<_>>()?;
    let effect_rows = Json::from(outbox.iter().map(OutboxEffect::row).collect::<Vec<_>>());
    let effect_plan_hash = version.hash("effect-plan", &effect_rows)?;
    let commit = object! {
        "expected_head" => &header.expected_head,
        "created_at" => &header.created_at,
        "command_hash" => &command_hash,
        "evidence_root" => &header.evidence_root,
        "objects" => objects.clone(),
        "blobs" => blobs.clone(),
        "outbox" => effect_rows.clone(),
        "policy_version" => &header.policy_version,
        "core_version" => &header.core_version,
    };
    let receipt = ReceiptDraft {
        version: version.as_str().to_owned(),
        pre_state_root: header.expected_head.clone(),
        command_hash,
        evidence_root: header.evidence_root.clone(),
        policy_version: header.policy_version.clone(),
        core_version: header.core_version.clone(),
        replay_id,
        next_state_root: version.hash("commit-bundle", &commit)?,
        effect_plan_hash,
    };
    let mut record = Map::from([
        ("schema".to_owned(), LOG_SCHEMA_V2.into()),
        ("op".to_owned(), "commit_bundle".into()),
        ("created_at".to_owned(), header.created_at.as_str().into()),
        (
            "prev_record_hash".to_owned(),
            header.expected_head.as_str().into(),
        ),
        (
            "commit_root".to_owned(),
            receipt.next_state_root.as_str().into(),
        ),
        ("objects".to_owned(), objects.clone()),
        ("blobs".to_owned(), blobs.clone()),
        ("outbox".to_owned(), effect_rows),
        ("receipt".to_owned(), receipt.as_json()),
    ]);
    let record_hash = canonical_hash("log-record/v2", &Json::Object(record.clone()))?;
    record.insert("record_hash".to_owned(), record_hash.as_str().into());
    Ok(Derived {
        receipt,
        outbox,
        record_hash,
        record: FrozenDict::new(&record)?,
    })
}

/// Derive every hash in a record again. Only a log of an existing pad may hold a receipt of the first version.
pub fn validate_commit_record(
    record: &Json,
    allow_legacy_receipt: bool,
) -> Result<ValidatedCommitRecord, Reject> {
    check_record(record, allow_legacy_receipt)
        .map_err(|error| reject("INVALID_COMMIT_RECORD", error.message))
}

fn check_record(record: &Json, allow_legacy_receipt: bool) -> Result<ValidatedCommitRecord> {
    let record = record
        .as_object()
        .ok_or_else(|| Error::value("record must be a mapping"))?;
    let owned = FrozenDict::new(record)?;
    let fields = exact_fields(owned.as_json(), RECORD_FIELDS, "record")?;
    let text = |name: &str| fields[name].as_str();
    if text("schema") != Some(LOG_SCHEMA_V2) || text("op") != Some("commit_bundle") {
        return Err(Error::value("record schema/op is not a v2 commit bundle"));
    }
    let created_at = require_string("created_at", text("created_at"))?;
    let expected_head = text("prev_record_hash")
        .filter(|head| is_root(head))
        .ok_or_else(|| Error::value("prev_record_hash must be empty or a sha256 ref"))?;
    require_ref("commit_root", text("commit_root"))?;
    require_ref("record_hash", text("record_hash"))?;

    let mut refs = check_write_rows(&fields["objects"], "objects", "schema")?;
    refs.extend(check_write_rows(&fields["blobs"], "blobs", "media_type")?);
    if refs.iter().collect::<BTreeSet<_>>().len() != refs.len() {
        return Err(Error::value("object/blob refs must be unique"));
    }
    let intents = parse_outbox_rows(&fields["outbox"])?;

    let receipt = exact_fields(&fields["receipt"], RECEIPT_FIELDS, "receipt")?;
    let version = hashable_text(&receipt["version"])?
        .and_then(ReceiptVersion::parse)
        .ok_or_else(|| Error::value("unsupported receipt version"))?;
    if version == ReceiptVersion::V1 && !allow_legacy_receipt {
        return Err(Error::value(
            "new publication requires popperpad/receipt/v2",
        ));
    }
    let root = |name: &str| {
        receipt[name]
            .as_str()
            .filter(|root| is_root(root))
            .ok_or_else(|| Error::value(format!("receipt {name} is invalid")))
    };
    root("pre_state_root")?;
    let evidence_root = root("evidence_root")?;
    for name in [
        "command_hash",
        "replay_id",
        "next_state_root",
        "effect_plan_hash",
    ] {
        require_ref(&format!("receipt.{name}"), receipt[name].as_str())?;
    }
    let filled = |name: &str| require_string(&format!("receipt.{name}"), receipt[name].as_str());
    let header = CommitHeader {
        expected_head: expected_head.to_owned(),
        created_at: created_at.to_owned(),
        evidence_root: evidence_root.to_owned(),
        policy_version: filled("policy_version")?.to_owned(),
        core_version: filled("core_version")?.to_owned(),
    };

    check_integers(owned.as_json())?;
    let derived = derive_commit_record(
        version,
        &header,
        &fields["objects"],
        &fields["blobs"],
        intents,
    )?;
    if derived.record != owned {
        return Err(Error::value(
            "record fields do not derive from one semantic commit candidate",
        ));
    }
    Ok(ValidatedCommitRecord {
        expected_head: header.expected_head,
        receipt_version: version,
        record_hash: derived.record_hash,
        record: owned,
    })
}

fn exact_fields<'a>(value: &'a Json, expected: &[&str], name: &str) -> Result<&'a Map> {
    let fields = value
        .as_object()
        .ok_or_else(|| Error::value(format!("{name} must be an object")))?;
    if fields.len() != expected.len() || !expected.iter().all(|key| fields.contains_key(*key)) {
        return Err(Error::value(format!(
            "{name} has missing or unknown fields"
        )));
    }
    Ok(fields)
}

fn rows<'a>(value: &'a Json, name: &str) -> Result<&'a [Json]> {
    value
        .as_array()
        .ok_or_else(|| Error::value(format!("{name} must be an array")))
}

/// The refs of the rows of `objects` or `blobs`, whose `kind` is a schema or a media type.
fn check_write_rows<'a>(value: &'a Json, name: &str, kind: &str) -> Result<Vec<&'a str>> {
    let mut refs = Vec::new();
    for (index, row) in rows(value, name)?.iter().enumerate() {
        let place = format!("{name}[{index}]");
        let row = exact_fields(row, &["ref", kind, "bytes"], &place)?;
        refs.push(require_ref(&format!("{place}.ref"), row["ref"].as_str())?);
        require_string(&format!("{place}.{kind}"), row[kind].as_str())?;
        let size = row["bytes"].as_int();
        if size.is_none_or(|size| size.sign() == Sign::Minus) {
            return Err(Error::value(format!(
                "{place}.bytes must be a non-negative integer"
            )));
        }
    }
    Ok(refs)
}

fn parse_outbox_rows(value: &Json) -> Result<Vec<(String, FrozenDict)>> {
    let mut intents = Vec::new();
    for (index, row) in rows(value, "outbox")?.iter().enumerate() {
        let place = format!("outbox[{index}]");
        let row = exact_fields(row, &["effect_id", "kind", "payload"], &place)?;
        require_ref(&format!("{place}.effect_id"), row["effect_id"].as_str())?;
        let kind = require_string(&format!("{place}.kind"), row["kind"].as_str())?;
        let payload = freeze_payload(&row["payload"])
            .map_err(|_| Error::value(format!("{place}.payload must be an integer-only object")))?;
        intents.push((kind.to_owned(), payload));
    }
    Ok(intents)
}

/// Check a bundle's record, and that its payloads and fields are the ones the record speaks of.
pub fn validate_commit_bundle(bundle: &CommitBundle) -> Result<ValidatedCommitRecord, Reject> {
    let validated = validate_commit_record(bundle.record.as_json(), false)?;
    let objects = bundle.objects.iter().map(|o| (&o.reference, &o.payload));
    let blobs = bundle.blobs.iter().map(|b| (&b.reference, &b.payload));
    if objects
        .chain(blobs)
        .any(|(reference, payload)| sha256_bytes(payload) != *reference)
    {
        return Err(reject(
            "INVALID_COMMIT_BUNDLE",
            "payload bytes do not match their refs",
        ));
    }
    let object_rows: Vec<Json> = bundle.objects.iter().map(ObjectWrite::row).collect();
    let blob_rows: Vec<Json> = bundle.blobs.iter().map(BlobWrite::row).collect();
    let effect_rows: Vec<Json> = bundle.outbox.iter().map(OutboxEffect::row).collect();
    let is_same = [
        ("prev_record_hash", Json::from(&bundle.expected_head)),
        ("commit_root", Json::from(&bundle.commit_root)),
        ("record_hash", Json::from(&bundle.record_hash)),
        ("receipt", bundle.receipt.as_json()),
        ("objects", object_rows.into()),
        ("blobs", blob_rows.into()),
        ("outbox", effect_rows.into()),
    ]
    .iter()
    .all(|(name, value)| {
        let recorded = validated.record.get(name);
        recorded.is_some_and(|recorded| recorded.py_eq(value))
    });
    if !is_same {
        return Err(reject(
            "INVALID_COMMIT_BUNDLE",
            "bundle fields differ from the validated record",
        ));
    }
    Ok(validated)
}
