//! Post signed market events to a pad, and read every bounty back from its log.

use crate::keys::SigningKey;
use crate::pad::{Commit, Pad};
use indexmap::IndexMap;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::codec::sha256_bytes;
use popperpad_core::error::require;
use popperpad_core::log::mapping;
use popperpad_core::market_events::{
    apply_market_event, event_json, event_signing_bytes, parse_bounty, parse_market_event,
    replay_bounty, verdict_signing_bytes, verdict_statement, Bounty, BountyHistory, EventAction,
    MarketEvent, RecordedEvent,
};
use popperpad_core::pyrepr::to_str;
use popperpad_core::result::Reject;
use popperpad_core::schemas::{
    SCHEMA_CONTEXT_V1, SCHEMA_EVIDENCE_V1, SCHEMA_HYPOTHESIS_V1, SCHEMA_MARKET_BOUNTY_V1,
    SCHEMA_MARKET_EVENT_V1, SCHEMA_RECIPE_V1,
};
use popperpad_core::{object, utc, Error, Json, Result};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

/// The market objects in a pad's log.
#[derive(Debug, Default)]
pub struct RecordedMarket {
    /// In the order of the log.
    pub bounties: IndexMap<String, RecordedBounty>,
    /// The events of each bounty, in the order of the log. The pad may not have the bounty.
    pub events: BTreeMap<String, Vec<RecordedEvent>>,
    /// The bounty that each event names.
    pub bounty_of: BTreeMap<String, String>,
    /// Market objects that this version does not accept, and why.
    pub unreadable: BTreeMap<String, String>,
    /// The schema of everything stored in the pad, empty for a blob. In the order of the log.
    pub schemas: IndexMap<String, String>,
}

#[derive(Debug)]
pub struct RecordedBounty {
    pub bounty: Bounty,
    /// Replayed when someone asks for it.
    history: OnceCell<BountyHistory>,
}

impl RecordedMarket {
    /// Every ref must be stored in this pad, and be an object of `schema` if one is given.
    pub fn require<'a>(
        &self,
        refs: impl IntoIterator<Item = &'a String>,
        schema: Option<&str>,
    ) -> Result<()> {
        for reference in refs {
            let Some(stored) = self.schemas.get(reference) else {
                return Err(Error::validation(format!("{reference} is not in this pad")));
            };
            if let Some(schema) = schema.filter(|schema| stored != schema) {
                return Err(Error::validation(format!(
                    "{reference} is not a {schema} object"
                )));
            }
        }
        Ok(())
    }

    pub fn history(&self, bounty_ref: &str) -> Result<&BountyHistory> {
        if let Some(reason) = self.unreadable.get(bounty_ref) {
            return Err(Error::validation(format!("{bounty_ref}: {reason}")));
        }
        let Some(RecordedBounty { bounty, history }) = self.bounties.get(bounty_ref) else {
            return Err(Error::validation(format!(
                "no bounty {bounty_ref} in this pad"
            )));
        };
        let replay = || replay_bounty(bounty_ref, bounty.clone(), self.events_of(bounty_ref));
        Ok(history.get_or_init(replay))
    }

    fn events_of(&self, bounty_ref: &str) -> &[RecordedEvent] {
        self.events.get(bounty_ref).map_or(&[], Vec::as_slice)
    }

    /// Whether the object says something here. An event that is no part of its bounty's history does not, nor does a
    /// market object that nobody can read. In another pad, such an event could count.
    pub fn counts(&self, reference: &str) -> Result<bool> {
        let Some(bounty_ref) = self.bounty_of.get(reference) else {
            return Ok(!self.unreadable.contains_key(reference));
        };
        if !self.bounties.contains_key(bounty_ref) {
            return Ok(false);
        }
        let applied = &self.history(bounty_ref)?.applied;
        Ok(applied.iter().any(|event_ref| event_ref == reference))
    }

    /// Events that lost to an earlier one, or that wait for one this pad does not have.
    pub fn untried(&self, bounty_ref: &str) -> Result<Vec<&str>> {
        let history = self.history(bounty_ref)?;
        let refused = history.refused.iter().map(|refused| &refused.event_ref);
        let mut seen: BTreeSet<&String> = history.applied.iter().chain(refused).collect();
        let events = self.events_of(bounty_ref).iter().map(|it| &it.event_ref);
        Ok(events
            .filter(|&event_ref| seen.insert(event_ref))
            .map(String::as_str)
            .collect())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostedEvent {
    pub event_ref: String,
    pub record_hash: String,
    /// The bounty's history with the event.
    pub history: BountyHistory,
    /// Why the event ended in a failure that the rules record, if it did.
    pub failure_code: Option<String>,
}

/// The bounties recorded in one pad.
pub struct Market<'a> {
    pub pad: &'a mut Pad,
}

impl<'a> Market<'a> {
    pub fn new(pad: &'a mut Pad) -> Self {
        Self { pad }
    }

    /// Record a bounty and its first event together, so that an unsigned offer is never published.
    ///
    /// `now` is the time that the event claims, the current time if it is missing.
    pub fn open(
        &mut self,
        terms: &Json,
        key: &SigningKey,
        now: Option<u64>,
    ) -> Result<PostedEvent> {
        let head = self.pad.log.head()?;
        let bounty = parse_bounty(terms).map_err(refused)?;
        let recorded = self.recorded()?;
        recorded.require([&bounty.terms.claim_ref], Some(SCHEMA_HYPOTHESIS_V1))?;
        recorded.require(&bounty.terms.accepted_recipe_refs, Some(SCHEMA_RECIPE_V1))?;
        recorded.require(&bounty.terms.context_ref, Some(SCHEMA_CONTEXT_V1))?;
        let bounty_ref = ref_of(terms)?;
        let known = recorded.bounties.contains_key(&bounty_ref);
        let history = if known {
            recorded.history(&bounty_ref)?.clone()
        } else {
            replay_bounty(&bounty_ref, bounty, &[])
        };
        require(
            history.applied.is_empty(),
            &format!("bounty {bounty_ref} is already open in this pad"),
        )?;
        let new_bounty = (!known).then(|| terms.clone());
        self.post_next(history, EventAction::Open, key, now, head, new_bounty)
    }

    /// Sign `action` as the bounty's next event and record it if the rules accept it.
    ///
    /// A verdict's receipt is signed here too, whatever signature `action` has for it.
    pub fn post(
        &mut self,
        bounty_ref: &str,
        action: EventAction,
        key: &SigningKey,
        now: Option<u64>,
    ) -> Result<PostedEvent> {
        let head = self.pad.log.head()?;
        let recorded = self.recorded()?;
        if let EventAction::Submit { evidence_refs, .. }
        | EventAction::Challenge { evidence_refs, .. } = &action
        {
            recorded.require(evidence_refs, Some(SCHEMA_EVIDENCE_V1))?;
        }
        if let EventAction::Submit { artifact_refs, .. } = &action {
            recorded.require(artifact_refs, None)?;
        }
        let history = recorded.history(bounty_ref)?.clone();
        self.post_next(history, action, key, now, head, None)
    }

    fn post_next(
        &mut self,
        history: BountyHistory,
        mut action: EventAction,
        key: &SigningKey,
        now: Option<u64>,
        expected_head: String,
        new_bounty: Option<Json>,
    ) -> Result<PostedEvent> {
        let book = &history.book;
        if let EventAction::Judge {
            verdict,
            receipt_signature,
        } = &mut action
        {
            let statement = verdict_statement(book, verdict)
                .ok_or_else(|| Error::validation("the bounty has no such entry"))?;
            *receipt_signature = key.sign(&verdict_signing_bytes(&statement));
        }
        // The event and the record that dates it read the clock once, so it cannot step back between them.
        let created_at = self.pad.now();
        let recorded_at = epoch_seconds(&created_at);
        let occurred_at = now.map_or(recorded_at, i128::from);
        require(
            occurred_at <= recorded_at,
            "NOT_YET_HAPPENED: this pad's clock has not reached the event's time",
        )?;
        let occurred_at = u64::try_from(occurred_at).map_err(|_| {
            Error::validation("INVALID_EVENT: occurred_at must be a time in whole seconds")
        })?;
        let unsigned = MarketEvent {
            bounty_ref: book.bounty_ref.clone(),
            previous_ref: book.head_ref.clone(),
            occurred_at,
            action,
            signer_key: *key.public_key(),
        };
        let raw = event_json(&unsigned, &key.sign(&event_signing_bytes(&unsigned)));
        let event = parse_market_event(&raw).map_err(refused)?;
        let event_ref = ref_of(&raw)?;
        let decided = apply_market_event(book, &event_ref, &event).map_err(refused)?;
        let effects = decided.effects.iter().map(|effect| {
            let mut payload = object! {
                "asset" => &book.bounty.asset,
                "bounty_ref" => &book.bounty_ref,
                "event_ref" => &event_ref,
            };
            if let (Json::Object(payload), Json::Object(effect)) = (&mut payload, effect.as_json())
            {
                payload.extend(effect);
            }
            ("market_effect".to_owned(), payload)
        });
        let committed = self.pad.commit(Commit {
            objects: new_bounty.into_iter().chain([raw]).collect(),
            outbox: effects.collect(),
            created_at,
            policy_version: "popperpad-market-policy/v1".to_owned(),
            expected_head: Some(expected_head),
            ..Commit::default()
        })?;
        let mut applied = history.applied;
        applied.push(event_ref.clone());
        Ok(PostedEvent {
            event_ref,
            record_hash: committed.record_hash,
            history: BountyHistory {
                book: decided.next_state,
                applied,
                refused: history.refused,
            },
            failure_code: decided.failure.map(|failure| failure.code),
        })
    }

    /// Read the log and check it. Replaying a bounty waits until its history is asked for.
    pub fn recorded(&self) -> Result<RecordedMarket> {
        let mut found = RecordedMarket::default();
        let log = self.pad.log.read()?;
        log.verify()?;
        for record in log.records() {
            let record = record?;
            let record = mapping(&record)?;
            let object_ref = record.get("obj_ref").filter(|value| value.is_truthy());
            let stored_ref = object_ref.or_else(|| record.get("blob_ref"));
            let Some(reference) = stored_ref.and_then(Json::as_str) else {
                continue;
            };
            let schema = record.get("obj_schema").map_or_else(String::new, to_str);
            // The same bytes can be recorded both as a blob and as an object.
            let known = found.schemas.entry(reference.to_owned()).or_default();
            if !schema.is_empty() {
                known.clone_from(&schema);
            }
            let is_bounty = schema == SCHEMA_MARKET_BOUNTY_V1;
            if !is_bounty && schema != SCHEMA_MARKET_EVENT_V1 {
                continue;
            }
            let raw = self
                .pad
                .get_object(reference)
                .map_err(|error| damaged(reference, error))?;
            let reference = reference.to_owned();
            let parsed = if is_bounty {
                parse_bounty(&raw).map(|bounty| found.add_bounty(reference.clone(), bounty))
            } else {
                let recorded_at =
                    epoch_seconds(&record.get("created_at").map_or_else(String::new, to_str));
                parse_market_event(&raw)
                    .map(|event| found.add_event(reference.clone(), event, recorded_at))
            };
            if let Err(reject) = parsed {
                found.unreadable.insert(reference, reject.reason());
            }
        }
        Ok(found)
    }
}

impl RecordedMarket {
    fn add_bounty(&mut self, bounty_ref: String, bounty: Bounty) {
        let history = OnceCell::new();
        self.bounties
            .insert(bounty_ref, RecordedBounty { bounty, history });
    }

    /// An event recorded again later is a new chance for it to count: a pad whose clock was behind would otherwise
    /// ignore an imported event for good.
    fn add_event(&mut self, event_ref: String, event: MarketEvent, recorded_at: i128) {
        let bounty_ref = event.bounty_ref.clone();
        self.bounty_of.insert(event_ref.clone(), bounty_ref.clone());
        self.events
            .entry(bounty_ref)
            .or_default()
            .push(RecordedEvent {
                event_ref,
                event,
                recorded_at,
            });
    }
}

/// A log record's time. One that cannot be read is before every event, so none of them count.
fn epoch_seconds(created_at: &str) -> i128 {
    utc::seconds_of(created_at).unwrap_or(-1).into()
}

fn ref_of(value: &Json) -> Result<String> {
    canonical_json_bytes(value).map(|data| sha256_bytes(&data))
}

fn refused(reject: Reject) -> Error {
    Error::validation(reject.reason())
}

fn damaged(reference: &str, error: Error) -> Error {
    if error.is_os_error() || error.is_value_error() {
        Error::validation(format!(
            "{reference} is damaged, so no bounty here can be trusted: {error}"
        ))
    } else {
        error
    }
}
