//! Recipes that are run. `tools/rust_parity/modules/runner.py` says what an answer leaves out.

use crate::arguments::{list, map, optional_text};
use crate::{bytes, text, Answer};
use popperpad::cas::Store;
use popperpad::pad::{Commit, Pad};
use popperpad::{engine, files, runner};
use popperpad_core::check::RunIntent;
use popperpad_core::evidence::CapturedOutput;
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_core::{object, Error, Json, Map, Result};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(call: &str, given: &[Json]) -> Answer {
    match call {
        "recipe" => recipe(&given[0], list(&given[1]), map(&given[2])),
        "check" => check(
            &given[0],
            text(&given[1]),
            optional_text(&given[2]),
            list(&given[3]),
        ),
        _ => panic!("no such call: runner.{call}"),
    }
}

/// The text with `WORK` for the folder of each run.
fn without_folders(text: &str) -> String {
    const NAME: &str = "/popperpad_recipe_";
    let mut shown = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(NAME) {
        let before = rest[..at].rfind(['\'', '"', ' ', ':', '=', '\n']);
        let before = before.map_or(0, |before| before + 1);
        let start = rest[before..at].find('/').expect("a whole path");
        shown.push_str(&rest[..before + start]);
        shown.push_str("WORK");
        rest = &rest[at + NAME.len() + 8..];
    }
    shown + rest
}

fn shown(value: &Json) -> Json {
    let text = dumps(value, Layout::Line).expect("an answer is JSON");
    loads(&without_folders(&text)).expect("still JSON")
}

fn shown_bytes(data: &[u8]) -> String {
    let text: String = data.iter().map(|byte| char::from(*byte)).collect();
    let shown = without_folders(&text);
    hex::encode(shown.chars().map(|one| one as u8).collect::<Vec<_>>())
}

fn shown_program(name: &str, found: &Json) -> Json {
    let (Some(hash), Some(path)) = (found.get("sha256"), found.get("path")) else {
        return found.clone();
    };
    let folders = std::env::var_os("PATH").expect("a path for programs");
    let expected = files::which(name, &folders).map(|path| files::resolve(&path));
    let expected = expected.and_then(Result::ok);
    let path = Path::new(text(path));
    let known = path == Path::new(name) || expected.as_deref() == Some(path);
    let right = files::sha256_of(path).is_ok_and(|right| right == text(hash));
    let path = path.to_str().expect("a plain path");
    object! {"path" => if known { true.into() } else { Json::from(path) }, "sha256" => right}
}

fn shown_toolchain(toolchain: &Json) -> Json {
    let programs = map(toolchain.get("executables").expect("the programs")).iter();
    let programs = programs.map(|(name, found)| (name.clone(), shown_program(name, found)));
    Json::Object(programs.collect())
}

fn recipe(given: &Json, blobs: &[Json], bindings: &Map) -> Answer {
    let folder = tempfile::tempdir().expect("a folder");
    let root = folder.path().canonicalize().expect("a folder").join("cas");
    let root_shown = root.to_str().expect("a plain path");
    let mut store = Store::new(&root).expect("a store");
    for blob in blobs {
        store.put(&bytes(blob)).expect("a stored blob");
    }
    let bindings: BTreeMap<_, _> = bindings
        .iter()
        .map(|(name, reference)| (name.clone(), text(reference).to_owned()))
        .collect();
    let result = runner::run_recipe(&mut store, given, &bindings, None).map_err(|error| {
        let text = without_folders(&error.message).replace(root_shown, "CAS");
        Error::new(error.class, text)
    })?;
    let read = |reference: &str| match reference {
        "" => String::new(),
        reference => shown_bytes(&store.get(reference).expect("a stored blob")),
    };
    let output = |output: &CapturedOutput| {
        let mut shown = map(&output.as_json()).clone();
        shown.insert("ref".to_owned(), read(&output.fields().blob_ref).into());
        Json::Object(shown)
    };
    let answer = shown(&object! {
        "status" => result.status,
        "reason" => &result.reason,
        "exit_code" => result.exit_code,
        "stdout_ref" => read(&result.stdout_ref),
        "stderr_ref" => read(&result.stderr_ref),
        "outputs" => result.outputs.iter().map(output).collect::<Vec<_>>(),
        "toolchain" => shown_toolchain(&Json::Object(result.toolchain.clone())),
        "argv" => result.argv.clone(),
        "stdout_truncated" => result.stdout_truncated,
        "stderr_truncated" => result.stderr_truncated,
    });
    let text = dumps(&answer, Layout::Line).expect("an answer is JSON");
    loads(&text.replace(root_shown, "CAS"))
}

fn check(objects: &Json, hypothesis: &str, context: Option<&str>, modes: &[Json]) -> Answer {
    let folder = tempfile::tempdir().expect("a folder");
    let ticks = Cell::new(0);
    let clock = move || {
        let second = ticks.replace(ticks.get() + 1);
        format!("2026-01-01T00:00:{second:02}Z")
    };
    let mut pad = Pad::with_clock(&folder.path().join("pad"), Box::new(clock))?;
    pad.commit(Commit {
        objects: list(objects).to_vec(),
        ..Commit::default()
    })?;
    let mut answers = Vec::new();
    for mode in modes {
        let intent = RunIntent::parse(text(mode)).expect("a mode");
        let root = pad.root().to_string_lossy().into_owned();
        let answer = checked(&mut pad, hypothesis, context, intent);
        answers.push(answer.map_err(|error| {
            let text = error.message.replace(&root, "PAD");
            Error::new(error.class, text)
        })?);
    }
    Ok(answers.into())
}

fn checked(pad: &mut Pad, hypothesis: &str, context: Option<&str>, intent: RunIntent) -> Answer {
    let records = |pad: &Pad| pad.log.read()?.records().collect::<Result<Vec<Json>>>();
    let before = records(pad)?.len();
    let done = engine::run_hypothesis(pad, hypothesis, context, intent)?;
    let records = records(pad)?.split_off(before);
    let field = |record: &Json, name: &str| text(record.get(name).expect("a field")).to_owned();
    let mut names = Vec::new();
    let mut added: Vec<Json> = Vec::new();
    for record in &records {
        if field(record, "op") == "add_blob" {
            let data = pad.get_blob(&field(record, "blob_ref"))?;
            added.push(vec![field(record, "media_type"), shown_bytes(&data)].into());
            continue;
        }
        let reference = field(record, "obj_ref");
        let value = pad.get_object(&reference)?;
        let schema = field(&value, "schema");
        names.push((reference, format!("{schema} {}", names.len())));
        let mut value = map(&value).clone();
        if value.shift_remove("duration_ms").is_some() {
            let toolchain = shown_toolchain(value.get("toolchain").expect("the programs"));
            value.insert("toolchain".to_owned(), toolchain);
        }
        added.push(Json::Object(value));
    }
    if !records.is_empty() {
        assert_eq!(done.record_hash, pad.log.head()?);
    }
    let raw = pad.log.read()?.raw_records().last().expect("a record")?;
    let receipt = raw.get("receipt");
    let times = records.iter().map(|record| field(record, "created_at"));
    let answer = shown(&object! {
        "ok" => done.ok(),
        "verdict" => done.verdict,
        "evidence_refs" => done.evidence_refs.clone(),
        "edge_refs" => done.edge_refs.clone(),
        "added" => added,
        "times" => times.collect::<Vec<_>>(),
        "policy" => receipt.and_then(|receipt| receipt.get("policy_version")).cloned(),
        "status" => pad.status(hypothesis, context)?.state,
    });
    let mut text = dumps(&answer, Layout::Line).expect("an answer is JSON");
    names.push((pad.root().to_string_lossy().into(), "PAD".to_owned()));
    for (reference, name) in names {
        text = text.replace(&reference, &name);
    }
    loads(&text)
}
