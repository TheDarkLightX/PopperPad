#![forbid(unsafe_code)]

use popperpad_bundle::{
    decide, inspect_json, Acquisition, Bundle, Checks, Interval, ReceiptPolicy, CHECK_COUNT,
    MAX_MANIFEST_BYTES, MAX_PAYLOAD_BYTES,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DirectoryOptions {
    expected_bundle_root: Option<String>,
    offers: BTreeMap<String, Vec<Value>>,
    receipt_policy: ReceiptPolicy,
    #[cfg(not(target_arch = "wasm32"))]
    lean: Option<popperpad_bundle::LeanReplay>,
    #[cfg(not(target_arch = "wasm32"))]
    proofs: BTreeMap<String, BTreeMap<String, String>>,
}

#[cfg(unix)]
fn open_payload(root: &File, relative: &Path) -> io::Result<Option<File>> {
    use rustix::fs::{openat, Mode, OFlags};
    let mut directory = root.try_clone()?;
    let mut components = relative.iter().peekable();
    while let Some(part) = components.next() {
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        if components.peek().is_some() {
            flags |= OFlags::DIRECTORY;
        }
        directory = match openat(&directory, part, flags, Mode::empty()) {
            Ok(file) => File::from(file),
            Err(rustix::io::Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
    }
    Ok(Some(directory))
}

#[cfg(unix)]
fn bounded_file(root: &File, relative: &Path, max: usize) -> io::Result<Option<Vec<u8>>> {
    let Some(file) = open_payload(root, relative)? else {
        return Ok(None);
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(io::Error::other(
            "bundle path is not a bounded regular file",
        ));
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(io::Error::other("bundle file exceeds size limit"));
    }
    Ok(Some(bytes))
}

#[cfg(unix)]
fn read_directory(path: &Path, options: &DirectoryOptions) -> Result<Bundle, Box<dyn Error>> {
    let root = File::open(path.canonicalize()?)?;
    let raw = bounded_file(&root, Path::new("manifest.json"), MAX_MANIFEST_BYTES)?
        .ok_or("manifest is missing")?;
    let mut bundle = Bundle::import(&raw, options.expected_bundle_root.as_deref())
        .map_err(|reason| format!("invalid manifest: {reason:?}"))?;
    let references: Vec<_> = bundle
        .payloads()
        .map(|(id, object)| (id.to_owned(), object))
        .collect();
    for (id, object) in references {
        let digest = id
            .strip_prefix("sha256:")
            .ok_or("invalid payload reference")?;
        let parent = if object { "objects" } else { "blobs" };
        let suffix = if object { ".json" } else { "" };
        let relative = PathBuf::from(parent)
            .join("sha256")
            .join(&digest[..2])
            .join(format!("sha256-{digest}{suffix}"));
        if let Some(data) = bounded_file(&root, &relative, MAX_PAYLOAD_BYTES)? {
            if !matches!(bundle.fetch(&id, data), Acquisition::Stored) {
                return Err(format!("refused payload {id}: byte hash or size mismatch").into());
            }
        }
    }
    Ok(bundle)
}

#[cfg(not(unix))]
fn read_directory(_path: &Path, _options: &DirectoryOptions) -> Result<Bundle, Box<dyn Error>> {
    Err(
        "directory import requires Unix no-follow directory handles; use the byte request API"
            .into(),
    )
}

fn measure_coverage(count: u64, repeats: usize) -> Result<String, Box<dyn Error>> {
    if repeats == 0 {
        return Err("repeats must be positive".into());
    }
    let mut intervals = Vec::new();
    intervals.try_reserve_exact(usize::try_from(count)?)?;
    intervals.extend((0..count).map(|start| Interval {
        start,
        end: start + 1,
    }));
    let check = || popperpad_bundle::covers_ordered(&0, &count, std::hint::black_box(&intervals));
    if !check() {
        return Err("coverage failed".into());
    }
    let start = Instant::now();
    for _ in 0..repeats {
        assert!(check());
    }
    Ok(json!({"count":count,"repeats":repeats,"wall_ns":start.elapsed().as_nanos()}).to_string())
}

fn run(args: &[String]) -> Result<String, Box<dyn Error>> {
    match args {
        #[cfg(not(target_arch = "wasm32"))]
        [command, executable, statement] if command == "check-proof" => {
            use popperpad_bundle::{check_public_term, MAX_TERM_BYTES};

            let mut proof = String::new();
            io::stdin()
                .take(MAX_TERM_BYTES as u64 + 1)
                .read_to_string(&mut proof)?;
            let report = check_public_term(Path::new(executable), statement, &proof)
                .map_err(|reason| format!("proof not verified: {reason:?}"))?;
            Ok(serde_json::to_string(&report)?)
        }
        [command] if command == "request" => {
            let bytes = io::read_to_string(io::stdin())?;
            Ok(inspect_json(bytes.as_bytes())?)
        }
        [command] if command == "provenance" => {
            use popperpad_bundle::provenance::{derive_provenance, Snapshot};
            let snapshot: Snapshot = serde_json::from_reader(io::stdin().lock())?;
            Ok(serde_json::to_string(&derive_provenance(&snapshot))?)
        }
        [command] if command == "status-table" => {
            let decisions: Vec<_> = (0..1_usize << CHECK_COUNT).map(|row| {
                let bits = std::array::from_fn(|bit| row & (1 << bit) != 0);
                decide(Checks::from_vector(bits))
            }).collect();
            Ok(serde_json::to_string(&decisions)?)
        }
        [command, count, repeats] if command == "measure-coverage" => measure_coverage(count.parse()?, repeats.parse()?),
        [command, directory, repetitions, repeats] if command == "check-dir" && repetitions == "--repeat" => {
            let repeats: usize = repeats.parse()?;
            if repeats == 0 { return Err("repeats must be positive".into()); }
            let options = DirectoryOptions::default();
            let bundle = read_directory(Path::new(directory), &options)?;
            let check = || bundle.check(&options.offers, &options.receipt_policy);
            let first = check();
            let start = Instant::now();
            for _ in 0..repeats { std::hint::black_box(check()); }
            Ok(json!({"report":first,"repeats":repeats,"wall_ns":start.elapsed().as_nanos()}).to_string())
        }
        [command, directory] | [command, directory, _] if command == "check-dir" => {
            let options = if let Some(file) = args.get(2) {
                serde_json::from_reader(File::open(file)?)?
            } else {
                DirectoryOptions::default()
            };
            let bundle = read_directory(Path::new(directory), &options)?;
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(replay) = options.lean.as_ref() {
                return Ok(serde_json::to_string(&bundle.check_with_lean(
                    &options.offers, &options.receipt_policy, replay, &options.proofs,
                ))?);
            }
            Ok(serde_json::to_string(&bundle.check(&options.offers, &options.receipt_policy))?)
        }
        _ => Err("usage: popperpad-bundle check-dir DIRECTORY [OPTIONS.json] | check-proof ABSOLUTE_LEAN REVIEWED_TYPE < term.txt | request | provenance | status-table | measure-coverage COUNT REPEATS".into()),
    }
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
