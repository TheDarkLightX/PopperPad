//! Delivery of the effects that commits ask for, each at least once, with a journal of the acknowledgements.

use crate::files;
use crate::log::{folder_of, lock_path, Log};
use popperpad_core::error::require;
use popperpad_core::json::decode_utf8;
use popperpad_core::log::mapping;
use popperpad_core::outbox::{
    append_idempotent, committed_effects, pending_outbox, read_acknowledgements, CommittedEffect,
    DeliveryAcknowledgement, DeliveryAttempt, DeliveryStatus, OutboxSnapshot,
};
use popperpad_core::{Error, Json, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Gets the effect's id and payload, and returns a receipt.
pub type Deliver<'a> = dyn FnMut(&str, &Json) -> Result<Json> + 'a;

/// Delivers effects of one kind.
///
/// `deliver` gets the effect's id and payload, and returns a receipt, which must be a JSON object. It may be called
/// again for an effect that it has delivered, if PopperPad was stopped before it wrote the acknowledgement. The id
/// is then the same, so that the handler can tell.
pub struct Handler<'a> {
    pub handler_id: String,
    pub deliver: Box<Deliver<'a>>,
}

/// The acknowledgements of delivered effects, in a file that grows by whole records.
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    lock_path: PathBuf,
}

impl Journal {
    pub fn new(path: &Path) -> Result<Self> {
        let path = files::resolve(path)?;
        Ok(Self {
            lock_path: lock_path(&path),
            path,
        })
    }

    pub fn init(&self) -> Result<()> {
        files::make_folders(folder_of(&self.path))?;
        files::touch(&self.path)?;
        files::touch(&self.lock_path)
    }

    /// Every acknowledgement, after a check of their chain.
    pub fn acknowledgements(&self) -> Result<Vec<DeliveryAcknowledgement>> {
        read_acknowledgements(decode_utf8(&files::read_if_exists(&self.path)?)?)
    }

    /// The hash of the last acknowledgement, or empty text.
    pub fn head(&self) -> Result<String> {
        let acknowledgements = self.acknowledgements()?;
        let last = acknowledgements.last();
        Ok(last.map_or_else(String::new, |last| last.ack_hash().to_owned()))
    }

    /// Acknowledge an effect, or return the acknowledgement that it has already.
    pub fn append_idempotent(
        &self,
        effect: &CommittedEffect,
        handler_id: &str,
        delivered_at: &str,
        delivery_receipt: &Json,
    ) -> Result<DeliveryAcknowledgement> {
        let folder = folder_of(&self.path);
        files::make_folders(folder)?;
        let _lock = files::lock(&self.lock_path)?;
        let existing = files::read_if_exists(&self.path)?;
        let (acknowledgement, line) = append_idempotent(
            decode_utf8(&existing)?,
            effect,
            handler_id,
            delivered_at,
            mapping(delivery_receipt)?,
        )?;
        if let Some(line) = line {
            files::replace(&self.path, &[&existing, &line])?;
            files::sync_folder(folder);
        }
        Ok(acknowledgement)
    }
}

/// The effects in a log and their acknowledgements in a journal.
#[derive(Debug)]
pub struct Outbox<'log> {
    log: &'log Log,
    pub journal: Journal,
}

impl<'log> Outbox<'log> {
    pub fn new(log: &'log Log, journal_path: &Path) -> Result<Self> {
        let journal = Journal::new(journal_path)?;
        Ok(Self { log, journal })
    }

    pub fn committed_effects(&self) -> Result<Vec<CommittedEffect>> {
        let log = self.log.read()?;
        log.verify()?;
        committed_effects(log.raw_records())
    }

    /// The effects without an acknowledgement, by effect id. This checks the log and the journal.
    pub fn pending(&self) -> Result<Vec<CommittedEffect>> {
        let snapshot = OutboxSnapshot {
            effects: self.committed_effects()?,
            acknowledgements: self.journal.acknowledgements()?,
        };
        pending_outbox(&snapshot).map_err(|reject| Error::validation(reject.to_string()))
    }

    /// Try to deliver each pending effect once. `handlers` has a handler for each kind of effect.
    pub fn deliver_pending(
        &self,
        handlers: &mut BTreeMap<String, Handler<'_>>,
        now: &dyn Fn() -> String,
    ) -> Result<Vec<DeliveryAttempt>> {
        self.pending()?
            .iter()
            .map(|effect| {
                let (status, acknowledgement_hash, error) = match handlers.get_mut(effect.kind()) {
                    None => (
                        DeliveryStatus::MissingHandler,
                        String::new(),
                        format!("no handler registered for {}", effect.kind()),
                    ),
                    Some(handler) => match self.deliver(effect, handler, now) {
                        Ok(acknowledgement) => (
                            DeliveryStatus::Delivered,
                            acknowledgement.ack_hash().to_owned(),
                            String::new(),
                        ),
                        Err(error) => (
                            DeliveryStatus::Failed,
                            String::new(),
                            format!("{}: {error}", error.class),
                        ),
                    },
                };
                DeliveryAttempt::new(
                    effect.effect_id().to_owned(),
                    status,
                    acknowledgement_hash,
                    error,
                )
            })
            .collect()
    }

    fn deliver(
        &self,
        effect: &CommittedEffect,
        handler: &mut Handler<'_>,
        now: &dyn Fn() -> String,
    ) -> Result<DeliveryAcknowledgement> {
        let receipt = (handler.deliver)(effect.effect_id(), effect.payload().as_json())?;
        require(
            receipt.as_object().is_some(),
            "delivery handler must return an object receipt",
        )?;
        self.journal
            .append_idempotent(effect, &handler.handler_id, &now(), &receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::steps_of;
    use popperpad_core::values::FrozenDict;
    use popperpad_core::Map;

    #[test]
    fn an_acknowledgement_is_synced_once() {
        let folder = tempfile::tempdir().expect("a folder");
        let journal = Journal::new(&folder.path().join("acks/journal.jsonl")).expect("a journal");
        let hash = |digit: &str| format!("sha256:{}", digit.repeat(64));
        let payload = FrozenDict::new(&Map::new()).expect("an empty object");
        let effect = CommittedEffect::new(hash("a"), hash("b"), "note".to_owned(), payload);
        let effect = effect.expect("a sound effect");
        let receipt = Json::Object(Map::new());
        let acknowledge = || {
            let done = journal.append_idempotent(&effect, "handler", "t", &receipt);
            drop(done.expect("an acknowledgement"));
        };
        assert_eq!(steps_of(acknowledge), ["write journal.jsonl", "sync acks"]);
        assert!(steps_of(acknowledge).is_empty());
    }
}
