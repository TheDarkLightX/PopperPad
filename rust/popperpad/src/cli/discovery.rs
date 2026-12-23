//! Commands that bring in what others have found, for triage only.

use super::{is_standard, path, plain, Shell};
use crate::files;
use crate::pad::{Commit, Pad};
use clap::Subcommand;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::codec::sha256_bytes;
use popperpad_core::discovery::literature::{
    build_batch_object, build_failure_object, normalize_literature_export, LiteratureBatch,
    MAX_EXPORT_BYTES,
};
use popperpad_core::{object, Error, Json, Result};
use std::borrow::Cow;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Import citracer or MOSAIC JSON as triage-only literature data
    LiteratureImport {
        #[arg(long, value_parser = ["citracer", "mosaic"])]
        provider: String,
        /// Provider JSON export path, or '-' for stdin
        #[arg(long, value_parser = path())]
        input: PathBuf,
    },
}

pub fn run(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    match command {
        Command::LiteratureImport { provider, input } => {
            import_literature(&provider, &input, pad, shell)
        }
    }
}

fn import_literature(provider: &str, input: &Path, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let name = if is_standard(input) {
        "stdin.json".into()
    } else {
        last_part(input)
    };
    let read =
        read_export(input, shell).and_then(|raw| normalize_literature_export(raw, provider, &name));
    match read {
        Ok(batch) => {
            let shown = store_batch(batch, pad)?;
            shell.print(&shown, 0)
        }
        Err(error) => {
            let (code, detail) = adapter_failure(error, "LiteratureAdapterError")?;
            let failure = build_failure_object(provider, &name, &code, &detail);
            let committed = pad.commit(Commit {
                objects: vec![failure],
                policy_version: "popperpad-literature-import-policy/v1".to_owned(),
                ..Commit::default()
            })?;
            let shown = object! {
                "ok" => false,
                "provider" => provider,
                "authority" => "triage_only",
                "status" => "UNKNOWN",
                "failure_ref" => &committed.object_refs[0],
                "commit_root" => committed.commit_root,
                "error" => object! {"code" => code, "detail" => detail},
            };
            shell.print(&shown, 2)
        }
    }
}

/// The last part of a path, as Python's `Path(path).name`. It can be `..`.
fn last_part(path: &Path) -> Cow<'_, str> {
    match path.components().next_back() {
        Some(part @ (Component::Normal(_) | Component::ParentDir)) => {
            part.as_os_str().to_string_lossy()
        }
        _ => "".into(),
    }
}

/// The code and the detail of an adapter's error. Any other error is passed on.
fn adapter_failure(error: Error, class: &str) -> Result<(String, String)> {
    match error.message.split_once(": ") {
        Some((code, detail)) if error.class == class => Ok((code.to_owned(), detail.to_owned())),
        _ => Err(error),
    }
}

/// The export's bytes, but not many more than are allowed.
fn read_export(input: &Path, shell: &mut Shell) -> Result<Vec<u8>> {
    if is_standard(input) {
        return super::read_all(&mut shell.input.take(MAX_EXPORT_BYTES as u64 + 1));
    }
    let refused = |message: String| Error::new("LiteratureAdapterError", message);
    let path = plain(input);
    let unreadable = |error: std::io::Error| {
        let class = files::os_error(&error, &path).class;
        refused(format!("READ_FAILED: {class}: unable to read input export"))
    };
    if fs::metadata(&path).map_err(unreadable)?.len() > MAX_EXPORT_BYTES as u64 {
        return Err(refused(
            "EXPORT_TOO_LARGE: export exceeds 32 MiB".to_owned(),
        ));
    }
    fs::read(&path).map_err(unreadable)
}

fn store_batch(batch: LiteratureBatch, pad: &mut Pad) -> Result<Json> {
    let candidate_refs = refs_of(&batch.candidates)?;
    let relation_refs = refs_of(&batch.relations)?;
    let summary = build_batch_object(&batch, &candidate_refs, &relation_refs)?;
    let objects = batch.candidates.into_iter().chain(batch.relations);
    let committed = pad.commit(Commit {
        objects: objects.chain([summary]).collect(),
        blobs: vec![(batch.raw_export, "application/json".to_owned())],
        policy_version: "popperpad-literature-import-policy/v1".to_owned(),
        ..Commit::default()
    })?;
    Ok(object! {
        "ok" => true,
        "provider" => batch.provider,
        "authority" => "triage_only",
        "candidate_refs" => candidate_refs,
        "relation_refs" => relation_refs,
        "batch_ref" => committed.object_refs.last().expect("the summary at least"),
        "raw_export_ref" => &committed.blob_refs[0],
        "warnings" => batch.warnings,
        "commit_root" => committed.commit_root,
    })
}

fn refs_of(values: &[Json]) -> Result<Vec<String>> {
    let ref_of = |value| Ok(sha256_bytes(&canonical_json_bytes(value)?));
    values.iter().map(ref_of).collect()
}
