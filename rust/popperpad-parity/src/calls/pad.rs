//! A pad in a folder, used step by step. Each answer comes with what the step left in the folder.

use super::experiment_plan::show_plan;
use super::graph::{show_provenance, show_status};
use crate::arguments::{flag, integer, list, map, optional_text, texts};
use crate::{bytes, rejected, text, Answer};
use popperpad::outbox::{Handler, Outbox};
use popperpad::pad::{Added, Commit, Pad, Published};
use popperpad_core::commit::{CommitHeader, Payload};
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_core::outbox::{CommittedEffect, DeliveryAttempt};
use popperpad_core::{codec, object, Error, Json, Result};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    assert_eq!(call, "run", "no such call: pad.{call}");
    let folder = tempfile::Builder::new()
        .prefix("popperpad-parity-")
        .tempdir()
        .expect("a temporary folder");
    let root = fs::canonicalize(folder.path()).expect("the folder");
    let mut session = Session::new(root);
    let steps = list(&arguments[0]).iter().map(|step| {
        let step = list(step);
        session.shown_step(text(&step[0]), &step[1..])
    });
    Ok(steps.collect::<Vec<_>>().into())
}

struct Session {
    root: PathBuf,
    ticks: Rc<Cell<u64>>,
    files: String,
    pad: Pad,
}

/// A second passes every time that someone asks, so that the answers show who asks and how often.
fn tick(ticks: &Cell<u64>) -> String {
    ticks.set(ticks.get() + 1);
    let (minutes, seconds) = (ticks.get() / 60, ticks.get() % 60);
    format!("2026-01-01T00:{minutes:02}:{seconds:02}Z")
}

fn open(root: &Path, ticks: &Rc<Cell<u64>>) -> Pad {
    let ticks = Rc::clone(ticks);
    Pad::with_clock(&root.join("pad"), Box::new(move || tick(&ticks))).expect("a pad")
}

impl Session {
    fn new(root: PathBuf) -> Self {
        let ticks = Rc::default();
        Self {
            pad: open(&root, &ticks),
            files: String::new(),
            ticks,
            root,
        }
    }

    fn shown_step(&mut self, name: &str, arguments: &[Json]) -> Json {
        let answer = crate::shown(self.step(name, arguments));
        let root = self.root.to_str().expect("a plain path");
        let shown = dumps(&answer, Layout::Line).expect("an answer is JSON");
        let answer = loads(&shown.replace(root, "PAD")).expect("still JSON");
        let mut shown = map(&answer).clone();
        let files = self.digest();
        if files != self.files {
            shown.insert("files".to_owned(), files.as_str().into());
            self.files = files;
        }
        Json::Object(shown)
    }

    /// A digest of every name, mode and content. Temporary files would show too.
    fn digest(&self) -> String {
        let mut found = Vec::new();
        let mut paths = below(&self.root);
        paths.sort();
        for path in paths {
            let name = path.strip_prefix(&self.root).expect("a path in the folder");
            let name = name.to_str().expect("a plain path");
            if path.is_symlink() {
                let target = fs::read_link(&path).expect("a link");
                let target = target
                    .strip_prefix(&self.root)
                    .expect("a link in the folder");
                found.extend(format!("{name} -> {}\n", target.display()).bytes());
            } else if path.is_dir() {
                found.extend(format!("{name}/\n").bytes());
            } else {
                let data = fs::read(&path).expect("a file");
                let mode = fs::metadata(&path).expect("a file").permissions().mode() & 0o777;
                found.extend(format!("{name} {mode:o} {}\n", data.len()).bytes());
                found.extend(data);
            }
        }
        codec::sha256_bytes(&found)["sha256:".len()..].to_owned()
    }

    fn step(&mut self, name: &str, given: &[Json]) -> Answer {
        let pad = &mut self.pad;
        let path = |given: &Json| self.root.join(text(given));
        Ok(match name {
            "open" => {
                *pad = open(&self.root, &self.ticks);
                Json::Null
            }
            "init" => pad.init().map(|()| Json::Null)?,
            "put_object" => show_added(pad.put_object(&given[0])?),
            "put_blob" => show_added(pad.put_blob(bytes(&given[0]), text(&given[1]))?),
            "commit" => show_published(pad.commit(commit(&given[0]))?),
            "commit_prevalidated" => {
                let mut header = CommitHeader::new("", "");
                header.policy_version = "popperpad-import-policy/v1".to_owned();
                let [objects, blobs] =
                    ["prevalidated", "blobs"].map(|name| payloads(&given[0], name));
                show_published(pad.commit_prevalidated(header, objects, blobs)?)
            }
            "store" => pad.store.put_json(&given[0])?.reference.into(),
            "get_object" => pad.get_object(text(&given[0]))?,
            "get_blob" => hex::encode(pad.get_blob(text(&given[0]))?).into(),
            "by_schema" => {
                let found = pad.objects_by_schema(text(&given[0]))?.into_iter();
                let shown = found.map(|(reference, value)| vec![reference.into(), value].into());
                shown.collect::<Vec<Json>>().into()
            }
            "status" => show_status(pad.status(text(&given[0]), optional_text(&given[1]))?),
            "provenance" => {
                show_provenance(pad.provenance(text(&given[0]), optional_text(&given[1]))?)
            }
            "plan" => plan(pad, given)?,
            "paths" => {
                let depth = integer(&given[2]).try_into().expect("a small depth");
                let (from, to) = (text(&given[0]), text(&given[1]));
                pad.transfer_paths(from, to, depth, flag(&given[3]))?.into()
            }
            "checkpoint" => show_added(pad.checkpoint()?),
            "head" => pad.log.head()?.into(),
            "stats" => {
                let tip = pad.log.read()?.stats()?;
                vec![tip.head.into(), Json::from(tip.count)].into()
            }
            "verify" => pad.log.verify().map(|()| Json::Null)?,
            "records" => {
                let log = pad.log.read()?;
                log.records().collect::<Result<Vec<_>>>()?.into()
            }
            "pending" => {
                let pending = self.outbox()?.pending()?;
                let ids: Vec<&str> = pending.iter().map(CommittedEffect::effect_id).collect();
                ids.into()
            }
            "deliver" => self.deliver(&given[0])?,
            "write" => {
                let path = path(&given[0]);
                fs::create_dir_all(path.parent().expect("a folder")).expect("a new folder");
                fs::write(path, bytes(&given[1])).map_err(|_| unexpected(name))?;
                Json::Null
            }
            "add_bytes" => {
                let path = path(&given[0]);
                let opened = OpenOptions::new().append(true).create(true).open(&path);
                let mut file = opened.map_err(|error| popperpad::files::os_error(&error, &path))?;
                file.write_all(&bytes(&given[1])).expect("a written file");
                Json::Null
            }
            "remove" => {
                let path = path(&given[0]);
                if path.is_dir() {
                    fs::remove_dir_all(path).expect("a removed folder");
                } else {
                    _ = fs::remove_file(path);
                }
                Json::Null
            }
            "replace" => {
                let path = path(&given[0]);
                let content = fs::read_to_string(&path).expect("a text file");
                fs::write(path, content.replace(text(&given[1]), text(&given[2])))
                    .expect("a written file");
                Json::Null
            }
            "link" => {
                let link = path(&given[0]);
                fs::create_dir_all(link.parent().expect("a folder")).expect("a new folder");
                std::os::unix::fs::symlink(path(&given[1]), link).expect("a new link");
                Json::Null
            }
            "nested_blob" => {
                let levels = integer(&given[0]).try_into().expect("a small number");
                let data = [b"[".repeat(levels), b"]".repeat(levels)].concat();
                let added = pad.put_blob(data, "application/octet-stream")?;
                added.reference.into()
            }
            "make_folder" => {
                popperpad::files::make_folders(&path(&given[0]))?;
                Json::Null
            }
            _ => panic!("no such step: {name}"),
        })
    }

    fn outbox(&self) -> Result<Outbox<'_>> {
        Outbox::new(&self.pad.log, &self.root.join("acks/acks.jsonl"))
    }

    /// Each handler has one receipt for every effect of its kind. A receipt that is text is an error instead.
    fn deliver(&self, handlers: &Json) -> Answer {
        let handlers = map(handlers).iter().map(|(kind, given)| {
            let given = list(given);
            let receipt = given[1].clone();
            let deliver = move |effect_id: &str, payload: &Json| match &receipt {
                Json::Str(problem) => Err(Error::value(format!("{problem} {effect_id}"))),
                Json::Object(receipt) => {
                    let mut receipt = receipt.clone();
                    receipt.insert("payload".to_owned(), payload.clone());
                    Ok(Json::Object(receipt))
                }
                other => Ok(other.clone()),
            };
            let handler = Handler {
                handler_id: text(&given[0]).to_owned(),
                deliver: Box::new(deliver),
            };
            (kind.clone(), handler)
        });
        let mut handlers: BTreeMap<String, Handler<'_>> = handlers.collect();
        let now = || tick(&self.ticks);
        let attempts = self.outbox()?.deliver_pending(&mut handlers, &now)?;
        Ok(attempts.iter().map(show_attempt).collect::<Vec<_>>().into())
    }
}

fn unexpected(step: &str) -> Error {
    Error::value(format!("the step {step} failed"))
}

/// Every file and folder in a folder and its folders.
fn below(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).expect("a folder");
    let paths = entries.map(|entry| entry.expect("a folder entry").path());
    paths
        .flat_map(|path| {
            let inside = if path.is_dir() && !path.is_symlink() {
                below(&path)
            } else {
                Vec::new()
            };
            std::iter::once(path).chain(inside)
        })
        .collect()
}

fn payloads(fields: &Json, name: &str) -> Vec<Payload> {
    let given = fields.get(name).map(list).unwrap_or_default().iter();
    let pairs = given.map(|pair| (bytes(&list(pair)[0]), text(&list(pair)[1]).to_owned()));
    pairs.collect()
}

fn commit(fields: &Json) -> Commit {
    let given = |name: &str, usual: String| {
        let value = fields.get(name);
        value.map_or(usual, |value| text(value).to_owned())
    };
    let usual = Commit::default();
    let outbox = fields.get("outbox").map(list).unwrap_or_default().iter();
    Commit {
        objects: fields.get("objects").map(list).unwrap_or_default().to_vec(),
        blobs: payloads(fields, "blobs"),
        outbox: outbox
            .map(|effect| (text(&list(effect)[0]).to_owned(), list(effect)[1].clone()))
            .collect(),
        evidence_root: given("evidence_root", usual.evidence_root),
        policy_version: given("policy_version", usual.policy_version),
        core_version: given("core_version", usual.core_version),
        created_at: given("created_at", usual.created_at),
        expected_head: fields
            .get("expected_head")
            .map(|head| text(head).to_owned()),
    }
}

fn plan(pad: &mut Pad, given: &[Json]) -> Answer {
    let hypotheses: Vec<String> = texts(&given[0]);
    let hypotheses: Vec<&str> = hypotheses.iter().map(String::as_str).collect();
    let costs = map(&given[4]).iter();
    let (pending, plan) = pad.plan_checks(
        &hypotheses,
        optional_text(&given[1]),
        integer(&given[2]),
        integer(&given[3]),
        &costs
            .map(|(recipe, cost)| (recipe.clone(), integer(cost)))
            .collect(),
    )?;
    let plan = plan.map_or(Json::Null, |plan| {
        plan.map(show_plan).unwrap_or_else(rejected)
    });
    Ok(vec![pending.into(), plan].into())
}

fn show_attempt(attempt: &DeliveryAttempt) -> Json {
    object! {
        "effect_id" => attempt.effect_id(),
        "status" => attempt.status().as_str(),
        "acknowledgement_hash" => attempt.acknowledgement_hash(),
        "error" => attempt.error(),
    }
}

fn show_added(added: Added) -> Json {
    object! {"obj_ref" => added.reference, "record_hash" => added.record_hash}
}

fn show_published(published: Published) -> Json {
    object! {
        "commit_root" => published.commit_root,
        "record_hash" => published.record_hash,
        "object_refs" => published.object_refs,
        "blob_refs" => published.blob_refs,
        "effect_ids" => published.effect_ids,
    }
}
