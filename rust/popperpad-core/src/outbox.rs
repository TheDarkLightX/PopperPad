//! Delivery of committed effects: which ones wait, and the chain of acknowledgements for the ones that arrived.

use crate::canonical::canonical_json_bytes;
use crate::codec::canonical_hash;
use crate::commit::{check_integers, is_root, reject, require_string, LOG_SCHEMA_V2};
use crate::error::{require, Error, Result};
use crate::json::{loads, Json, Map};
use crate::log::{lines, mapping, strip};
use crate::pyrepr::to_str;
use crate::refs::{closed_text, is_ref};
use crate::result::Reject;
use crate::values::FrozenDict;
use std::collections::{BTreeMap, BTreeSet};

/// An effect of a published commit.
#[derive(Debug, Clone, PartialEq)]
pub struct CommittedEffect {
    effect_id: String,
    commit_record_hash: String,
    kind: String,
    payload: FrozenDict,
}

impl CommittedEffect {
    pub fn new(
        effect_id: String,
        commit_record_hash: String,
        kind: String,
        payload: FrozenDict,
    ) -> Result<Self> {
        require_string("effect_id", Some(&effect_id))?;
        require_string("commit_record_hash", Some(&commit_record_hash))?;
        require_string("kind", Some(&kind))?;
        Ok(Self {
            effect_id,
            commit_record_hash,
            kind,
            payload,
        })
    }

    #[must_use]
    pub fn effect_id(&self) -> &str {
        &self.effect_id
    }

    #[must_use]
    pub fn commit_record_hash(&self) -> &str {
        &self.commit_record_hash
    }

    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    #[must_use]
    pub fn payload(&self) -> &FrozenDict {
        &self.payload
    }

    fn check_refs(&self) -> Result<(), Reject> {
        if !is_ref(&self.effect_id) {
            return Err(reject("INVALID_EFFECT_ID", &self.effect_id));
        }
        if !is_ref(&self.commit_record_hash) {
            return Err(reject(
                "INVALID_COMMIT_RECORD_HASH",
                &self.commit_record_hash,
            ));
        }
        Ok(())
    }
}

/// The record that an effect was delivered, bound to the acknowledgement before it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryAcknowledgement {
    effect_id: String,
    commit_record_hash: String,
    handler_id: String,
    delivered_at: String,
    delivery_receipt: FrozenDict,
    previous_ack_hash: String,
    ack_hash: String,
}

impl DeliveryAcknowledgement {
    pub fn new(
        effect_id: String,
        commit_record_hash: String,
        handler_id: String,
        delivered_at: String,
        delivery_receipt: FrozenDict,
        previous_ack_hash: String,
        ack_hash: String,
    ) -> Result<Self> {
        require_string("effect_id", Some(&effect_id))?;
        require_string("commit_record_hash", Some(&commit_record_hash))?;
        require_string("handler_id", Some(&handler_id))?;
        require_string("delivered_at", Some(&delivered_at))?;
        require_string("ack_hash", Some(&ack_hash))?;
        Ok(Self {
            effect_id,
            commit_record_hash,
            handler_id,
            delivered_at,
            delivery_receipt,
            previous_ack_hash,
            ack_hash,
        })
    }

    #[must_use]
    pub fn effect_id(&self) -> &str {
        &self.effect_id
    }

    #[must_use]
    pub fn commit_record_hash(&self) -> &str {
        &self.commit_record_hash
    }

    #[must_use]
    pub fn handler_id(&self) -> &str {
        &self.handler_id
    }

    #[must_use]
    pub fn delivered_at(&self) -> &str {
        &self.delivered_at
    }

    #[must_use]
    pub fn delivery_receipt(&self) -> &FrozenDict {
        &self.delivery_receipt
    }

    #[must_use]
    pub fn previous_ack_hash(&self) -> &str {
        &self.previous_ack_hash
    }

    #[must_use]
    pub fn ack_hash(&self) -> &str {
        &self.ack_hash
    }

    /// The part that `ack_hash` covers.
    fn core_fields(&self) -> Map {
        Map::from([
            ("schema".to_owned(), "popperpad/outbox-ack/v1".into()),
            ("effect_id".to_owned(), self.effect_id.as_str().into()),
            (
                "commit_record_hash".to_owned(),
                self.commit_record_hash.as_str().into(),
            ),
            ("handler_id".to_owned(), self.handler_id.as_str().into()),
            ("delivered_at".to_owned(), self.delivered_at.as_str().into()),
            (
                "delivery_receipt".to_owned(),
                (&self.delivery_receipt).into(),
            ),
            (
                "previous_ack_hash".to_owned(),
                self.previous_ack_hash.as_str().into(),
            ),
        ])
    }

    fn expected_hash(&self) -> Result<String> {
        canonical_hash("outbox-ack/v1", &Json::Object(self.core_fields()))
    }

    /// The journal's line. It nests one level deeper than the receipt, so not every receipt fits.
    pub fn as_json(&self) -> Result<FrozenDict> {
        let mut fields = self.core_fields();
        fields.insert("ack_hash".to_owned(), self.ack_hash.as_str().into());
        FrozenDict::new(&fields)
    }
}

/// Everything the log commits and the journal acknowledges.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutboxSnapshot {
    pub effects: Vec<CommittedEffect>,
    pub acknowledgements: Vec<DeliveryAcknowledgement>,
}

closed_text!(DeliveryStatus {
    Delivered = "delivered",
    Failed = "failed",
    MissingHandler = "missing_handler",
    AlreadyDelivered = "already_delivered",
});

/// What became of one effect in one run of deliveries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryAttempt {
    effect_id: String,
    status: DeliveryStatus,
    acknowledgement_hash: String,
    error: String,
}

impl DeliveryAttempt {
    pub fn new(
        effect_id: String,
        status: DeliveryStatus,
        acknowledgement_hash: String,
        error: String,
    ) -> Result<Self> {
        require_string("effect_id", Some(&effect_id))?;
        Ok(Self {
            effect_id,
            status,
            acknowledgement_hash,
            error,
        })
    }

    #[must_use]
    pub fn effect_id(&self) -> &str {
        &self.effect_id
    }

    #[must_use]
    pub fn status(&self) -> DeliveryStatus {
        self.status
    }

    #[must_use]
    pub fn acknowledgement_hash(&self) -> &str {
        &self.acknowledgement_hash
    }

    #[must_use]
    pub fn error(&self) -> &str {
        &self.error
    }
}

/// The committed effects without an acknowledgement, by effect id.
///
/// The same effect may be there twice, so that importing the same history again changes nothing. Two effects or two
/// acknowledgements that share an id and differ are refused.
pub fn pending_outbox(snapshot: &OutboxSnapshot) -> Result<Vec<CommittedEffect>, Reject> {
    let mut effects = BTreeMap::new();
    for effect in &snapshot.effects {
        effect.check_refs()?;
        let previous = effects.insert(&effect.effect_id, effect);
        if previous.is_some_and(|previous| previous != effect) {
            return Err(reject("CONFLICTING_EFFECT_ID", &effect.effect_id));
        }
    }
    let mut acknowledged = BTreeMap::new();
    for acknowledgement in &snapshot.acknowledgements {
        let effect_id = &acknowledgement.effect_id;
        if !is_ref(effect_id) {
            return Err(reject("INVALID_ACK_EFFECT_ID", effect_id));
        }
        let effect = effects
            .get(effect_id)
            .ok_or_else(|| reject("ACK_FOR_UNKNOWN_EFFECT", effect_id))?;
        if acknowledgement.commit_record_hash != effect.commit_record_hash {
            return Err(reject("ACK_COMMIT_MISMATCH", effect_id));
        }
        let previous = acknowledged.insert(effect_id, acknowledgement);
        if previous.is_some_and(|previous| previous != acknowledgement) {
            return Err(reject("CONFLICTING_ACK", effect_id));
        }
    }
    effects.retain(|effect_id, _| !acknowledged.contains_key(effect_id));
    Ok(effects.into_values().cloned().collect())
}

/// Bind the receipt of a delivery to its effect and to the last acknowledgement. The outer error is for a receipt
/// that nests as deep as a value may, so that an acknowledgement cannot hold it.
pub fn plan_acknowledgement(
    effect: &CommittedEffect,
    handler_id: &str,
    delivered_at: &str,
    delivery_receipt: FrozenDict,
    previous_ack_hash: &str,
) -> Result<Result<DeliveryAcknowledgement, Reject>> {
    if let Err(reject) = check_delivery(effect, handler_id, delivered_at, previous_ack_hash) {
        return Ok(Err(reject));
    }
    let mut acknowledgement = DeliveryAcknowledgement {
        effect_id: effect.effect_id.clone(),
        commit_record_hash: effect.commit_record_hash.clone(),
        handler_id: handler_id.to_owned(),
        delivered_at: delivered_at.to_owned(),
        delivery_receipt,
        previous_ack_hash: previous_ack_hash.to_owned(),
        ack_hash: String::new(),
    };
    acknowledgement.ack_hash = acknowledgement.expected_hash()?;
    Ok(Ok(acknowledgement))
}

fn check_delivery(
    effect: &CommittedEffect,
    handler_id: &str,
    delivered_at: &str,
    previous_ack_hash: &str,
) -> Result<(), Reject> {
    effect.check_refs()?;
    if handler_id.is_empty() {
        return Err(reject("INVALID_HANDLER_ID", "handler_id must be non-empty"));
    }
    if delivered_at.is_empty() {
        return Err(reject(
            "INVALID_DELIVERED_AT",
            "delivered_at must be non-empty",
        ));
    }
    if !is_root(previous_ack_hash) {
        return Err(reject("INVALID_ACK_HEAD", previous_ack_hash));
    }
    Ok(())
}

/// Check that each acknowledgement holds its own hash and the one before it, and that no effect has two. The outer
/// error is the one of [`plan_acknowledgement`].
pub fn verify_ack_chain(
    acknowledgements: &[DeliveryAcknowledgement],
) -> Result<Result<(), Reject>> {
    let mut previous = "";
    let mut effects = BTreeSet::new();
    for (index, acknowledgement) in acknowledgements.iter().enumerate() {
        if acknowledgement.previous_ack_hash != previous {
            let place = format!("index={index}");
            return Ok(Err(reject("ACK_CHAIN_PREDECESSOR_MISMATCH", place)));
        }
        if acknowledgement.ack_hash != acknowledgement.expected_hash()? {
            return Ok(Err(reject("ACK_HASH_MISMATCH", &acknowledgement.effect_id)));
        }
        if !effects.insert(&acknowledgement.effect_id) {
            return Ok(Err(reject("CONFLICTING_ACK", &acknowledgement.effect_id)));
        }
        previous = &acknowledgement.ack_hash;
    }
    Ok(Ok(()))
}

/// The acknowledgements in a journal file's text, after a check of their chain.
pub fn read_acknowledgements(journal: &str) -> Result<Vec<DeliveryAcknowledgement>> {
    let mut acknowledgements = Vec::new();
    for (index, line) in lines(journal).enumerate() {
        if strip(&line).is_empty() {
            continue;
        }
        let raw = loads(&line).map_err(|error| match error.class {
            "JSONDecodeError" => Error::validation(format!(
                "outbox acknowledgement corruption at line {}: {error}",
                index + 1
            )),
            _ => error,
        })?;
        let fields = raw
            .as_object()
            .ok_or_else(|| Error::validation("outbox acknowledgement must be an object"))?;
        acknowledgements.push(parse_ack(fields)?);
    }
    verify_ack_chain(&acknowledgements)?.map_err(refused)?;
    Ok(acknowledgements)
}

fn parse_ack(raw: &Map) -> Result<DeliveryAcknowledgement> {
    let receipt = object_or_empty(
        raw.get("delivery_receipt"),
        "outbox acknowledgement receipt must be an object",
    )?;
    DeliveryAcknowledgement::new(
        text(raw, "effect_id"),
        text(raw, "commit_record_hash"),
        text(raw, "handler_id"),
        text(raw, "delivered_at"),
        receipt,
        text(raw, "previous_ack_hash"),
        text(raw, "ack_hash"),
    )
}

/// Python's `str(raw.get(name, ""))`.
fn text(raw: &Map, name: &str) -> String {
    raw.get(name).map_or_else(String::new, to_str)
}

fn object_or_empty(value: Option<&Json>, problem: &str) -> Result<FrozenDict> {
    match value {
        None => FrozenDict::new(&Map::new()),
        Some(Json::Object(map)) => FrozenDict::new(map),
        Some(_) => Err(Error::validation(problem)),
    }
}

fn refused(reject: Reject) -> Error {
    Error::validation(reject.to_string())
}

/// Acknowledge an effect in a journal, unless it has its acknowledgement already. The shell writes the returned
/// line, if there is one, after the journal's bytes.
pub fn append_idempotent(
    journal: &str,
    effect: &CommittedEffect,
    handler_id: &str,
    delivered_at: &str,
    delivery_receipt: &Map,
) -> Result<(DeliveryAcknowledgement, Option<Vec<u8>>)> {
    let mut acknowledgements = read_acknowledgements(journal)?;
    let existing = acknowledgements
        .iter()
        .position(|acknowledgement| acknowledgement.effect_id == effect.effect_id);
    if let Some(index) = existing {
        let acknowledgement = acknowledgements.swap_remove(index);
        require(
            acknowledgement.commit_record_hash == effect.commit_record_hash,
            "existing acknowledgement is bound to another commit",
        )?;
        return Ok((acknowledgement, None));
    }
    let previous = acknowledgements
        .last()
        .map_or("", |last| last.ack_hash.as_str());
    let planned = plan_acknowledgement(
        effect,
        handler_id,
        delivered_at,
        FrozenDict::new(delivery_receipt)?,
        previous,
    )?
    .map_err(refused)?;
    check_integers(planned.delivery_receipt.as_json())?;
    require(
        journal.is_empty() || journal.ends_with('\n'),
        "acknowledgement journal is truncated",
    )?;
    let line = canonical_json_bytes(planned.as_json()?.as_json())?;
    Ok((planned, Some(line)))
}

/// The effects of every commit in a log's records. The log has to be verified before.
pub fn committed_effects(
    records: impl IntoIterator<Item = Result<Json>>,
) -> Result<Vec<CommittedEffect>> {
    let mut effects = Vec::new();
    for record in records {
        let record = record?;
        let fields = mapping(&record)?;
        let is =
            |name: &str, expected: &str| fields.get(name).and_then(Json::as_str) == Some(expected);
        if is("schema", LOG_SCHEMA_V2) && is("op", "commit_bundle") {
            effects.extend(effects_of_commit(fields)?);
        }
    }
    Ok(effects)
}

fn effects_of_commit(record: &Map) -> Result<Vec<CommittedEffect>> {
    let record_hash = text(record, "record_hash");
    require(
        is_ref(&record_hash),
        "commit record has invalid record_hash",
    )?;
    let Some(rows) = record.get("outbox").filter(|rows| rows.is_truthy()) else {
        return Ok(Vec::new());
    };
    rows.as_array()
        .ok_or_else(|| Error::validation("commit outbox must be an array"))?
        .iter()
        .map(|row| {
            let row = row
                .as_object()
                .ok_or_else(|| Error::validation("committed outbox effect must be an object"))?;
            let payload = object_or_empty(
                row.get("payload"),
                "committed outbox payload must be an object",
            )?;
            CommittedEffect::new(
                text(row, "effect_id"),
                record_hash.clone(),
                text(row, "kind"),
                payload,
            )
        })
        .collect()
}
