//! The built program: arguments, streams, exit codes and the real clock. `vectors/rust/cli.jsonl` covers the commands.

use popperpad_core::json::loads;
use popperpad_core::Json;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(folder: &Path, arguments: &[&str], input: &[u8]) -> Output {
    run_program(env!("CARGO_BIN_EXE_popperpad"), folder, arguments, input)
}

fn run_program(program: &str, folder: &Path, arguments: &[&str], input: &[u8]) -> Output {
    let mut program = Command::new(program)
        .args(arguments)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the program starts");
    let mut stdin = program.stdin.take().expect("its input");
    stdin.write_all(input).expect("it reads");
    drop(stdin);
    program.wait_with_output().expect("the program ends")
}

fn shown(output: &Output) -> Json {
    loads(std::str::from_utf8(&output.stdout).expect("text")).expect("JSON")
}

fn text<'a>(value: &'a Json, name: &str) -> &'a str {
    value.get(name).and_then(Json::as_str).expect("a text")
}

#[test]
fn a_blob_goes_in_and_comes_out() {
    let folder = tempfile::tempdir().expect("a folder");
    let put = run(folder.path(), &["blob-put", "--path", "-"], b"\0\xff\r\n");
    assert_eq!(put.status.code(), Some(0));
    assert!(folder.path().join("popperpad_data/log.jsonl").exists());
    let put = shown(&put);
    let get = ["blob-get", text(&put, "blob_ref"), "--out", "-"];
    assert_eq!(run(folder.path(), &get, b"").stdout, b"\0\xff\r\n");
}

#[test]
fn a_new_key_signs_for_the_account_that_was_shown() {
    let folder = tempfile::tempdir().expect("a folder");
    let made = run(folder.path(), &["market", "keygen", "--out", "key"], b"");
    let read = run(folder.path(), &["market", "account", "--key", "key"], b"");
    assert_eq!(shown(&made), shown(&read));
    assert!(text(&shown(&made), "account_ref").starts_with("sha256:"));
    assert!(!folder.path().join("popperpad_data").exists());
    let again = run(folder.path(), &["market", "keygen", "--out", "key"], b"");
    assert_eq!(again.status.code(), Some(1));
    assert_eq!(
        text(&shown(&again), "error"),
        "[Errno 17] File exists: 'key'"
    );
}

#[test]
fn an_error_ends_the_program_with_its_message() {
    let folder = tempfile::tempdir().expect("a folder");
    let usage = run(folder.path(), &["blob-put"], b"");
    assert_eq!(usage.status.code(), Some(2));
    assert!(usage.stdout.is_empty() && !usage.stderr.is_empty());
    let invalid = run(folder.path(), &["add", "--json", "-"], b"[]");
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    assert!(invalid.stderr.starts_with(b"popperpad: "));
    let help = run(folder.path(), &["--help"], b"");
    assert_eq!(help.status.code(), Some(0));
    assert!(help.stdout.starts_with(b"Append-only"));
}

/// An output that is still in a buffer when the program ends would be lost without a word.
#[test]
fn an_output_that_cannot_be_written_is_an_error() {
    let folder = tempfile::tempdir().expect("a folder");
    let put = shown(&run(
        folder.path(),
        &["blob-put", "--path", "-"],
        b"no line",
    ));
    let get = ["blob-get", text(&put, "blob_ref"), "--out", "-"];
    for arguments in [&["checkpoint"][..], &get] {
        let full = std::fs::File::options().write(true).open("/dev/full");
        let ended = Command::new(env!("CARGO_BIN_EXE_popperpad"))
            .args(arguments)
            .current_dir(folder.path())
            .stdout(full.expect("a device that takes nothing"))
            .output()
            .expect("the program ends");
        assert_eq!(ended.status.code(), Some(1), "{arguments:?}");
        let error = String::from_utf8(ended.stderr).expect("text");
        assert_eq!(error, "popperpad: [Errno 28] No space left on device\n");
    }
}

/// The umask of who writes next can take away what the owner needs.
#[test]
fn a_new_log_has_the_usual_mode_whatever_the_umask() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().expect("a folder");
    run(folder.path(), &["blob-put", "--path", "-"], b"x");
    let log = folder.path().join("popperpad_data/log.jsonl");
    let before = std::fs::read(&log).expect("the log").len();
    let program = env!("CARGO_BIN_EXE_popperpad");
    // The blob is there, so that only the log is new.
    let script = format!("umask 0200 && exec '{program}' blob-put --path -");
    let ended = run_program("sh", folder.path(), &["-c", &script], b"x");
    assert_eq!(ended.status.code(), Some(0));
    assert!(std::fs::read(&log).expect("the log").len() > before);
    let mode = std::fs::metadata(log)
        .expect("the log")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn an_error_that_nobody_reads_is_still_an_error() {
    let folder = tempfile::tempdir().expect("a folder");
    let full = std::fs::File::options().write(true).open("/dev/full");
    let status = Command::new(env!("CARGO_BIN_EXE_popperpad"))
        .args(["status", "x"])
        .current_dir(folder.path())
        .stderr(full.expect("a device that takes nothing"))
        .status();
    assert_eq!(status.expect("the program ends").code(), Some(1));
}

/// The files left after a failed import whose receipt has this path, and the exit code. Paths begin with `out` for the
/// folder around the one that the program works in, or with `in`.
fn import_with_receipt(receipt: &str) -> (Vec<String>, Option<i32>) {
    let folder = tempfile::tempdir().expect("a folder");
    let inner = folder.path().join("inner");
    std::fs::create_dir(&inner).expect("a new folder");
    let reference = format!("sha256:{}", "0".repeat(64));
    let importer = env!("CARGO_BIN_EXE_popperpad-literature-importer");
    let done = [
        ["--pad", "-1"],
        ["--artifact", "-2"],
        ["--artifact-sha256", &reference],
        ["--provider", "mosaic"],
        ["--import-id", "a"],
        ["--importer-id", "b"],
        ["--receipt", receipt],
    ];
    let done = run_program(importer, &inner, done.as_flattened(), b"");
    let names = |folder: &Path, shown: &str| {
        let entries = std::fs::read_dir(folder).expect("a folder");
        let name = |entry: std::io::Result<std::fs::DirEntry>| entry.expect("an entry").file_name();
        let named = |name: std::ffi::OsString| format!("{shown}/{}", name.to_string_lossy());
        entries.map(|entry| named(name(entry))).collect::<Vec<_>>()
    };
    let mut left = names(folder.path(), "out");
    left.extend(names(&inner, "in"));
    left.sort();
    (left, done.status.code())
}

#[test]
fn a_receipt_is_written_only_where_its_path_says() {
    let written = |name: &str| (vec![name.to_owned(), "out/inner".to_owned()], Some(2));
    assert_eq!(import_with_receipt("-5"), written("in/-5"));
    let none = (vec!["out/inner".to_owned()], Some(1));
    assert_eq!(import_with_receipt("."), none);
    assert_eq!(import_with_receipt(""), none);
    // Python also finds out only when it gives the file its name.
    let (left, code) = import_with_receipt("..");
    assert_eq!((left.len(), code), (2, Some(1)));
    assert!(left[0].starts_with("in/....") && left[1] == "out/inner");
}
