//! The `popperpad-literature-importer` command: it imports one frozen export and writes a receipt that binds it.

use super::{discovery, path, plain, with_negative_numbers, write, Arguments, Command, Shell};
use crate::files;
use clap::{CommandFactory, FromArgMatches, Parser};
use popperpad_core::codec::sha256_bytes;
use popperpad_core::discovery::literature::MAX_EXPORT_BYTES;
use popperpad_core::json::{dumps, loads_utf8, Layout};
use popperpad_core::pyrepr::repr_str;
use popperpad_core::refs::{is_ref, require_list, require_ref};
use popperpad_core::{object, Error, Json, Result};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

/// Receipt-bound adapter from a frozen fleet export into PopperPad
#[derive(Debug, Parser)]
#[command(
    name = "popperpad-literature-importer",
    infer_long_args = true,
    args_override_self = true
)]
pub struct Import {
    #[arg(long, value_parser = path())]
    pad: PathBuf,
    #[arg(long, value_parser = path())]
    artifact: PathBuf,
    #[arg(long, value_parser = reference)]
    artifact_sha256: String,
    #[arg(long, value_parser = ["citracer", "mosaic"])]
    provider: String,
    #[arg(long, value_parser = path())]
    receipt: PathBuf,
    #[arg(long, value_parser = id)]
    import_id: String,
    #[arg(long, value_parser = id)]
    importer_id: String,
}

impl Import {
    /// Read the arguments. The first is the name of the program.
    pub fn read(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, clap::Error> {
        let found = with_negative_numbers(Self::command()).try_get_matches_from(arguments)?;
        Self::from_arg_matches(&found)
    }
}

/// Import and write the receipt, also of a failure. An error is that there is no receipt.
pub fn run(import: Import, shell: &mut Shell) -> Result<u8> {
    let (status, refs, detail, code) = match import_export(&import, shell) {
        Ok((refs, detail)) => ("PASS", refs, detail, 0),
        Err(error) => (
            "FAIL",
            vec![],
            format!("{}: import rejected", error.class),
            2,
        ),
    };
    let receipt = object! {
        "schema" => "codex-fleet-literature-import-receipt/v1",
        "importer_id" => import.importer_id,
        "import_id" => import.import_id,
        "provider" => import.provider,
        "artifact_sha256" => import.artifact_sha256,
        "status" => status,
        "authority" => "triage_only",
        "external_refs" => refs,
        "detail" => detail,
    };
    write_receipt(&plain(&import.receipt), &receipt)?;
    let shown = dumps(&receipt, Layout::Line)? + "\n";
    write(shell.output, shown.as_bytes())?;
    Ok(code)
}

/// The refs that the import made, and a sentence about them.
fn import_export(import: &Import, shell: &mut Shell) -> Result<(Vec<Json>, String)> {
    let artifact = plain(&import.artifact);
    let size = fs::metadata(&artifact).map_err(|error| files::os_error(&error, &artifact))?;
    require(
        size.len() <= MAX_EXPORT_BYTES as u64,
        "export exceeds 32 MiB",
    )?;
    let is_bound =
        || -> Result<bool> { Ok(sha256_bytes(&files::read(&artifact)?) == import.artifact_sha256) };
    require(is_bound()?, "artifact digest mismatch")?;

    let arguments = Arguments {
        pad: import.pad.clone(),
        command: Command::Discovery(discovery::Command::LiteratureImport {
            provider: import.provider.clone(),
            input: artifact.clone(),
        }),
    };
    let mut output = Vec::new();
    let mut inner = Shell {
        input: shell.input,
        output: &mut output,
        errors: shell.errors,
        clock: Rc::clone(&shell.clock),
        screen: shell.screen,
        fetch: shell.fetch,
    };
    let code = super::run(arguments, &mut inner)?;
    require(code == 0, "PopperPad rejected the import")?;
    let result = loads_utf8(&output)?;
    require(is_bound()?, "artifact changed during import")?;

    let invalid = "PopperPad returned an invalid reference";
    let one = |name| require_ref(result.get(name), invalid);
    let several = |name| require_list(result.get(name), invalid);
    let (candidates, relations) = (several("candidate_refs")?, several("relation_refs")?);
    let raw_export = one("raw_export_ref")?;
    require(
        raw_export == import.artifact_sha256,
        "PopperPad imported a different export",
    )?;
    let mut refs: Vec<Json> = [one("commit_root")?, one("batch_ref")?, raw_export]
        .map(Json::from)
        .into();
    refs.extend([candidates, relations].concat());
    let detail = format!(
        "Committed {} candidates and {} citation relations as triage-only objects.",
        candidates.len(),
        relations.len()
    );
    Ok((refs, detail))
}

fn write_receipt(path: &Path, receipt: &Json) -> Result<()> {
    let folder = path.parent().unwrap_or(path);
    if folder != Path::new("") {
        files::make_folders(folder)?;
    }
    let name = match path.components().next_back() {
        Some(name @ (Component::Normal(_) | Component::ParentDir)) => name.as_os_str(),
        _ => {
            let shown = repr_str(&path.to_string_lossy());
            let problem = format!("PosixPath({shown}) has an empty name");
            return Err(Error::value(problem));
        }
    };
    let mut temporary = OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = folder.join(temporary);
    files::write(&temporary, dumps(receipt, Layout::Compact)?.as_bytes())?;
    fs::rename(&temporary, path).map_err(|error| files::os_error(&error, path))
}

fn require(holds: bool, problem: &str) -> Result<()> {
    if holds {
        Ok(())
    } else {
        Err(Error::value(problem))
    }
}

fn reference(text: &str) -> Result<String, &'static str> {
    let text = is_ref(text).then(|| text.to_owned());
    text.ok_or("not a sha256 reference")
}

fn id(text: &str) -> Result<String, &'static str> {
    let is_plain = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9');
    let is_id = text.len() <= 128
        && text.bytes().next().is_some_and(is_plain)
        && text.bytes().all(|byte| is_plain(byte) || byte == b'-');
    is_id.then(|| text.to_owned()).ok_or("not an id")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich::Screen;
    use std::io;

    #[test]
    fn an_export_that_changes_during_the_import_gets_no_pass() {
        let folder = tempfile::tempdir().expect("a folder");
        let [pad, export, receipt] = ["pad", "export", "receipt"].map(|name| {
            let path = folder.path().join(name);
            path.to_str().expect("a plain path").to_owned()
        });
        let data = br#"{"status": "ok", "papers": []}"#;
        fs::write(&export, data).expect("an export");
        let import = Import::read(
            [
                "importer",
                "--provider=mosaic",
                "--import-id=a",
                "--importer-id=b",
            ]
            .map(str::to_owned)
            .into_iter()
            .chain([
                format!("--pad={pad}"),
                format!("--artifact={export}"),
                format!("--artifact-sha256={}", sha256_bytes(data)),
                format!("--receipt={receipt}"),
            ])
            .map(OsString::from),
        );
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        // The time is asked for once the export has been read.
        let clock = move || {
            fs::write(&export, b"{}").expect("another export");
            "2026-01-01T00:00:00Z".to_owned()
        };
        let mut shell = Shell {
            input: &mut io::empty(),
            output: &mut output,
            errors: &mut errors,
            clock: Rc::new(clock),
            screen: Screen::new(|_| None, false, None),
            fetch: &|_| panic!("nothing asks for a page"),
        };
        let code = run(import.expect("arguments"), &mut shell).expect("a receipt");
        let shown = loads_utf8(&output).expect("JSON");
        assert_eq!((code, errors), (2, vec![]));
        assert_eq!(shown.get("status").and_then(Json::as_str), Some("FAIL"));
    }
}
