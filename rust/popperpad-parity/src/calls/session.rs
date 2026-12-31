//! A log and an acknowledgement journal, changed step by step: the shell's part of the work, in memory.

use super::commit::plan;
use crate::{bytes, text, Answer};
use popperpad_core::commit::CommitBundle;
use popperpad_core::json::{decode_utf8, Map};
use popperpad_core::log::{self, Append, VerifiedLog};
use popperpad_core::outbox::{
    append_idempotent, committed_effects, pending_outbox, read_acknowledgements, CommittedEffect,
    OutboxSnapshot,
};
use popperpad_core::{codec, object, Error, Json, Result};

#[derive(Default)]
struct Session {
    log: Vec<u8>,
    journal: Vec<u8>,
    known: VerifiedLog,
    planned: Option<CommitBundle>,
}

pub fn run(steps: &Json) -> Json {
    let mut session = Session::default();
    let answers: Vec<Json> = steps
        .as_array()
        .expect("a list of steps")
        .iter()
        .map(|step| {
            let step = step.as_array().expect("a step is an array");
            crate::shown(session.step(text(&step[0]), &step[1..]))
        })
        .collect();
    answers.into()
}

/// The head of a log, from as few of its last bytes as the shell has to read.
pub fn read_head(log: &[u8]) -> Result<String> {
    let mut length = 4096;
    loop {
        let start = log.len().saturating_sub(length);
        if let Some(line) = log::last_line(&log[start..], start == 0) {
            return log::head(line);
        }
        length *= 2;
    }
}

fn digest(data: &[u8]) -> String {
    codec::sha256_bytes(data)["sha256:".len()..].to_owned()
}

fn replace_first(data: &mut Vec<u8>, old: &str, new: &str) {
    let found = (0..=data.len()).find(|start| data[*start..].starts_with(old.as_bytes()));
    if let Some(start) = found {
        data.splice(start..start + old.len(), new.bytes());
    }
}

fn fields(value: &Json) -> &Map {
    value.as_object().expect("an object argument")
}

impl Session {
    fn step(&mut self, name: &str, arguments: &[Json]) -> Answer {
        match name {
            "append" => {
                let append = log::append(&self.known, self.log.clone(), fields(&arguments[0]))?;
                Ok(self.write_line(append))
            }
            "commit" => {
                let mut request = fields(&arguments[0]).clone();
                request.insert("expected_head".to_owned(), self.head()?.into());
                self.planned = Some(plan(&Json::Object(request)).expect("a request that is valid"));
                self.publish(None)
            }
            "publish" => self.publish(arguments.first().and_then(Json::as_str)),
            "acknowledge" => self.acknowledge(arguments),
            "replace" => {
                let file = self.file(text(&arguments[0]));
                replace_first(file, text(&arguments[1]), text(&arguments[2]));
                Ok(digest(file).into())
            }
            "add_bytes" => {
                let file = self.file(text(&arguments[0]));
                file.extend(bytes(&arguments[1]));
                Ok(digest(file).into())
            }
            "swap_lines" => {
                let file = self.file(text(&arguments[0]));
                let lines: Vec<&[u8]> = file.split_inclusive(|byte| *byte == b'\n').collect();
                *file = lines.into_iter().rev().flatten().copied().collect();
                Ok(digest(file).into())
            }
            "reopen" => {
                self.known = VerifiedLog::default();
                Ok(Json::Null)
            }
            "head" => self.head().map(Json::from),
            "verify" => log::verify(decode_utf8(&self.log)?).map(|_| Json::Null),
            "journal_head" => {
                let acknowledgements = read_acknowledgements(decode_utf8(&self.journal)?)?;
                Ok(acknowledgements
                    .last()
                    .map_or("", |last| last.ack_hash())
                    .into())
            }
            "pending" => self.pending(),
            _ => panic!("no such step: {name}"),
        }
    }

    fn file(&mut self, name: &str) -> &mut Vec<u8> {
        match name {
            "log" => &mut self.log,
            _ => &mut self.journal,
        }
    }

    fn head(&self) -> Result<String> {
        read_head(&self.log)
    }

    fn write_line(&mut self, append: Append) -> Json {
        self.log.extend(append.line);
        self.known = append.verified;
        let tip = self.known.tip();
        vec![
            append.record_hash.into(),
            digest(&self.log).into(),
            self.known.data().len().into(),
            tip.count.into(),
            Json::from(&tip.head),
        ]
        .into()
    }

    fn publish(&mut self, expected_head: Option<&str>) -> Answer {
        let Some(planned) = &self.planned else {
            return Ok(Json::Array(Vec::new()));
        };
        let expected_head = expected_head.unwrap_or(planned.expected_head());
        let append = log::append_prepared(&self.known, self.log.clone(), planned, expected_head)?;
        Ok(self.write_line(append))
    }

    fn effects(&self) -> Result<Vec<CommittedEffect>> {
        let text = decode_utf8(&self.log)?;
        log::verify(text)?;
        committed_effects(log::raw_records(text))
    }

    fn acknowledge(&mut self, arguments: &[Json]) -> Answer {
        let index = arguments[0].as_u64().expect("an index") as usize;
        let effects = self.effects()?;
        let Some(effect) = effects.get(index) else {
            return Ok(Json::Array(Vec::new()));
        };
        let (acknowledgement, line) = append_idempotent(
            decode_utf8(&self.journal)?,
            effect,
            text(&arguments[1]),
            text(&arguments[2]),
            fields(&arguments[3]),
        )?;
        if let Some(line) = line {
            self.journal.extend(line);
        }
        Ok(vec![acknowledgement.ack_hash().to_owned(), digest(&self.journal)].into())
    }

    fn pending(&self) -> Answer {
        let snapshot = OutboxSnapshot {
            effects: self.effects()?,
            acknowledgements: read_acknowledgements(decode_utf8(&self.journal)?)?,
        };
        let pending =
            pending_outbox(&snapshot).map_err(|reject| Error::validation(reject.to_string()))?;
        let ids: Vec<&str> = pending.iter().map(CommittedEffect::effect_id).collect();
        Ok(ids.into())
    }
}

/// The records before the first problem, and the problem.
pub fn until_error(records: impl Iterator<Item = Result<Json>>) -> Json {
    let mut found = Vec::new();
    for record in records {
        match record {
            Ok(record) => found.push(record),
            Err(error) => {
                return object! {"records" => found, "error" => crate::failure(error)};
            }
        }
    }
    object! {"records" => found, "error" => Json::Null}
}
