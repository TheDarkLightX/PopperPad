//! Commands that bring in what others have found, for triage only.

use super::{integer, is_standard, path, plain, Shell};
use crate::fetch::Page;
use crate::files;
use crate::pad::{Commit, Pad, Published};
use clap::{Args, Subcommand};
use num_bigint::BigInt;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::codec::sha256_bytes;
use popperpad_core::discovery::kurate::{
    self, KurateBatch, KurateRequest, KURATE_BASE_URL, KURATE_MAX_RESPONSE_BYTES, KURATE_PROVIDER,
};
use popperpad_core::discovery::literature::{
    build_batch_object, build_failure_object, normalize_literature_export, LiteratureBatch,
    MAX_EXPORT_BYTES,
};
use popperpad_core::{object, Error, Json, Map, Result};
use std::borrow::Cow;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Store bounded Kurate search results as triage-only data
    KurateDiscover(Search),
    /// Import citracer or MOSAIC JSON as triage-only literature data
    LiteratureImport {
        #[arg(long, value_parser = ["citracer", "mosaic"])]
        provider: String,
        /// Provider JSON export path, or '-' for stdin
        #[arg(long, value_parser = path())]
        input: PathBuf,
    },
}

#[derive(Debug, Args)]
pub struct Search {
    /// Optional bounded paper search
    #[arg(long, default_value = "")]
    search: String,
    /// Kurate category; repeatable
    #[arg(long)]
    category: Vec<String>,
    /// Kurate date-range identifier
    #[arg(long, default_value = "all")]
    date_range: String,
    /// Kurate metric or published
    #[arg(long, default_value = "score")]
    sort_key: String,
    #[arg(long, default_value = "desc", value_parser = ["asc", "desc"])]
    sort_dir: String,
    /// Rows to request, from 1 through 40
    #[arg(long, default_value = "10", value_parser = integer)]
    limit: BigInt,
    #[arg(long, default_value = "0", value_parser = integer)]
    offset: BigInt,
    #[arg(long, default_value = "20", value_parser = integer)]
    timeout_seconds: BigInt,
}

pub fn run(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    match command {
        Command::KurateDiscover(search) => discover(&search, pad, shell),
        Command::LiteratureImport { provider, input } => {
            import_literature(&provider, &input, pad, shell)
        }
    }
}

/// Ask Kurate, and store what it says or why it could not be used.
fn discover(search: &Search, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let request = object! {
        "search" => &search.search,
        "categories" => search.category.clone(),
        "date_range" => &search.date_range,
        "sort_key" => &search.sort_key,
        "sort_dir" => &search.sort_dir,
        "limit" => Json::Int(search.limit.clone()),
        "offset" => Json::Int(search.offset.clone()),
    };
    let request = request.as_object().expect("an object").clone();
    match ask_kurate(&request, &search.timeout_seconds, shell) {
        Ok(batch) => {
            let shown = store_search(&batch, pad)?;
            shell.print(&shown, 0)
        }
        Err(error) => {
            let (code, detail) = adapter_failure(error, "KurateAdapterError")?;
            let failure = kurate::build_failure_object(request, &code, &detail);
            let committed = commit_found(vec![failure], Vec::new(), pad)?;
            let shown = object! {
                "ok" => false,
                "provider" => KURATE_PROVIDER,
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

fn ask_kurate(request: &Map, timeout: &BigInt, shell: &Shell) -> Result<KurateBatch> {
    // No number outside its range is allowed, and zero is outside too.
    let timeout = timeout.try_into().unwrap_or(0);
    let request = KurateRequest::new(KURATE_BASE_URL, request, timeout)?;
    let answer = (shell.fetch)(&Page {
        url: request.uri(),
        headers: &[
            ("Accept", "application/json"),
            ("User-Agent", "PopperPadKurateAdapter/1.0"),
        ],
        silence: Duration::from_secs(request.timeout_seconds()),
        limit: KURATE_MAX_RESPONSE_BYTES as u64 + 1,
    });
    match answer {
        Err(error) if error.is_os_error() => request.read(None),
        answer => request.read(Some(answer?)),
    }
}

fn store_search(batch: &KurateBatch, pad: &mut Pad) -> Result<Json> {
    let candidate_refs = refs_of(&batch.candidates)?;
    let summary = kurate::build_batch_object(batch, &candidate_refs)?;
    let objects = batch.candidates.iter().cloned().chain([summary]).collect();
    let blobs = vec![(batch.raw_response.clone(), "application/json".to_owned())];
    let committed = commit_found(objects, blobs, pad)?;
    Ok(object! {
        "ok" => true,
        "provider" => KURATE_PROVIDER,
        "authority" => "triage_only",
        "candidate_refs" => candidate_refs,
        "batch_ref" => committed.object_refs.last().expect("the summary at least"),
        "raw_response_ref" => &committed.blob_refs[0],
        "commit_root" => committed.commit_root,
    })
}

fn commit_found(
    objects: Vec<Json>,
    blobs: Vec<(Vec<u8>, String)>,
    pad: &mut Pad,
) -> Result<Published> {
    pad.commit(Commit {
        objects,
        blobs,
        policy_version: "popperpad-discovery-import-policy/v1".to_owned(),
        ..Commit::default()
    })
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
