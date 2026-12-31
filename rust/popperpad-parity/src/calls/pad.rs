//! A pad in a folder, used step by step. Each answer comes with what the step left in the folder.

use super::experiment_plan::show_plan;
use super::graph::{show_provenance, show_status};
use super::market_book;
use super::node::Node;
use crate::arguments::{flag, integer, list, map, optional_text, texts};
use crate::{bytes, rejected, text, Answer};
use popperpad::cli;
use popperpad::cli::importer::{self, Import};
use popperpad::fetch::Page;
use popperpad::outbox::{Handler, Outbox};
use popperpad::pad::{Added, Commit, Pad, Published};
use popperpad::rich::Screen;
use popperpad_core::commit::{CommitHeader, Payload};
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_core::outbox::{CommittedEffect, DeliveryAttempt};
use popperpad_core::{codec, object, Error, Json, Map, Result};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    assert_eq!(call, "run", "no such call: pad.{call}");
    Ok(run_steps(&arguments[0]))
}

pub(super) fn run_steps(steps: &Json) -> Json {
    let folder = tempfile::Builder::new()
        .prefix("popperpad-parity-")
        .tempdir()
        .expect("a temporary folder");
    let root = fs::canonicalize(folder.path()).expect("the folder");
    let mut session = Session::new(root);
    let steps = list(steps).iter().map(|step| {
        let step = list(step);
        session.shown_step(text(&step[0]), &step[1..])
    });
    steps.collect::<Vec<_>>().into()
}

struct Session {
    root: PathBuf,
    time: Rc<Time>,
    files: String,
    pad: Pad,
    screen: Screen,
    /// What the next page is, and which pages were asked for.
    page: Json,
    asked: RefCell<Vec<Json>>,
}

/// A second passes every time that someone asks, so that the answers show who asks and how often.
#[derive(Default)]
struct Time {
    ticks: Cell<u64>,
    /// What someone else stores in the pad when the time is asked next.
    visit: RefCell<Vec<u8>>,
}

/// The screen with these variables in the environment.
fn screen(variables: &Json) -> Screen {
    let usual = |name: &str| (name == "COLUMNS").then(|| "80".to_owned());
    let given = |name: &str| variables.get(name).map(|value| text(value).to_owned());
    let given = |name: &str| given(name).or_else(|| usual(name));
    Screen::new(given, false, None)
}

fn tick(time: &Rc<Time>, root: &Path) -> String {
    time.ticks.set(time.ticks.get() + 1);
    let visit = time.visit.take();
    if !visit.is_empty() {
        // The pad can be damaged.
        let _ = open(root, time).put_blob(visit, "application/octet-stream");
    }
    let (minutes, seconds) = (time.ticks.get() / 60, time.ticks.get() % 60);
    format!("2026-01-01T00:{minutes:02}:{seconds:02}Z")
}

fn open(root: &Path, time: &Rc<Time>) -> Pad {
    let (time, folder) = (Rc::clone(time), root.to_owned());
    let clock = move || tick(&time, &folder);
    Pad::with_clock(&root.join("pad"), Box::new(clock)).expect("a pad")
}

impl Session {
    fn new(root: PathBuf) -> Self {
        let time = Rc::default();
        Self {
            pad: open(&root, &time),
            files: String::new(),
            screen: screen(&Json::Null),
            page: Json::Null,
            asked: RefCell::default(),
            time,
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
                *pad = open(&self.root, &self.time);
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
                let coalesce = given.get(2).is_some_and(flag);
                let found = pad.provenance(text(&given[0]), optional_text(&given[1]), coalesce);
                show_provenance(found?)
            }
            "plan" => plan(pad, given)?,
            "paths" => {
                let depth = integer(&given[2]).try_into().expect("a small depth");
                let (from, to) = (text(&given[0]), text(&given[1]));
                pad.transfer_paths(from, to, depth, flag(&given[3]))?.into()
            }
            "checkpoint" => show_added(pad.checkpoint()?),
            "doctor" => {
                let report = pad.doctor();
                let report = if flag(&given[0]) {
                    report.require_ok()?
                } else {
                    report
                };
                report.as_json()
            }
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
            "add_padding" => {
                let opened = OpenOptions::new().append(true).open(path(&given[0]));
                let size = integer(&given[1]).try_into().expect("a small number");
                let written = opened.and_then(|mut file| file.write_all(&b" ".repeat(size)));
                written.expect("a longer file");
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
            "visitor" => {
                self.time.visit.replace(bytes(&given[0]));
                Json::Null
            }
            "append" => pad.log.append(map(&given[0]))?.into(),
            "command" => self.command("popperpad", texts(&given[0]), &bytes(&given[1]))?,
            "screen" => {
                self.screen = screen(&given[0]);
                Json::Null
            }
            "page" => {
                self.page = given[0].clone();
                Json::Null
            }
            "asked" => self.asked.take().into(),
            "ask_node" => {
                let node = Node::start(list(&given[1]));
                let arguments: Vec<String> = texts(&given[0]);
                let arguments = arguments
                    .iter()
                    .map(|given| given.replace("HOST", node.address()));
                let shown = self.command("popperpad", arguments.collect(), &[]);
                let (address, requests) = node.stop();
                let shown = dumps(&shown?, Layout::Line)?.replace(&address, "HOST");
                let shown = without_random_letters(&shown);
                vec![loads(&shown)?, requests].into()
            }
            "importer" => self.command("popperpad-literature-importer", texts(&given[0]), &[])?,
            _ => market_book::step(pad, name, given)?,
        })
    }

    /// What a program does with these arguments and this input. Every command starts at a new minute.
    fn command(&self, program: &str, arguments: Vec<String>, mut input: &[u8]) -> Answer {
        self.time.ticks.set((self.time.ticks.get() / 60 + 1) * 60);
        let root = self.root.to_str().expect("a plain path");
        let arguments = arguments
            .into_iter()
            .map(|given| given.replace("PAD", root));
        let arguments = std::iter::once(program.to_owned()).chain(arguments);
        let mut arguments = arguments.map(OsString::from);
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        let (time, root) = (Rc::clone(&self.time), self.root.clone());
        let mut shell = cli::Shell {
            input: &mut input,
            output: &mut output,
            errors: &mut errors,
            clock: Rc::new(move || tick(&time, &root)),
            screen: self.screen,
            fetch: &|page| self.fetch(page),
        };
        let read = if program == "popperpad" {
            cli::Arguments::read(&mut arguments).map(|given| cli::run(given, &mut shell))
        } else {
            Import::read(&mut arguments).map(|given| importer::run(given, &mut shell))
        };
        let code = match read {
            Ok(code) => code?,
            Err(error) => return Ok(error.exit_code().into()),
        };
        let shown = [output, errors].map(|data| match String::from_utf8(data) {
            Ok(text) => Json::from(text),
            Err(error) => object! {"hex" => hex::encode(error.into_bytes())},
        });
        let [output, errors] = shown;
        Ok(vec![Json::from(u64::from(code)), output, errors].into())
    }

    /// Give the page that a step has set, and note what was asked.
    fn fetch(&self, page: &Page) -> Result<(u16, Vec<u8>)> {
        let headers = page.headers.iter();
        let headers = headers.map(|(name, value)| (name.to_lowercase(), Json::from(*value)));
        self.asked.borrow_mut().push(object! {
            "url" => page.url,
            "headers" => headers.collect::<Map>(),
            "seconds" => page.silence.as_secs(),
        });
        match &self.page {
            Json::Null => Err(Error::new("OSError", "no network")),
            Json::Str(problem) => Err(Error::new("BadStatusLine", problem)),
            answer => {
                let answer = list(answer);
                let status = answer[0].as_u64().and_then(|status| status.try_into().ok());
                let mut body = bytes(&answer[1]);
                body.extend(b" ".repeat(answer[2].as_u64().map_or(0, |count| count as usize)));
                body.truncate(page.limit as usize);
                Ok((status.expect("a status"), body))
            }
        }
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
        let now = || tick(&self.time, &self.root);
        let attempts = self.outbox()?.deliver_pending(&mut handlers, &now)?;
        Ok(attempts.iter().map(show_attempt).collect::<Vec<_>>().into())
    }
}

/// The name of a temporary folder has eight letters that differ from run to run.
fn without_random_letters(shown: &str) -> String {
    let mut parts = shown.split("popperpad_ipfs_");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |shown, part| {
        shown + "popperpad_ipfs_" + part.get(8..).unwrap_or_default()
    })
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
