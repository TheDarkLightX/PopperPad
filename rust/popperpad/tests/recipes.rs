//! What a recipe's program gets from us, and what is left when it is over. `vectors/rust/runner.jsonl` has the answers.

use popperpad::cas::Store;
use popperpad::runner::{run_recipe, RunRecipeResult};
use popperpad_core::refs::CheckStatus;
use popperpad_core::{object, Json};
use rustix::io::{fcntl_setfd, FdFlags};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, Instant};

fn run(folder: &Path, recipe: &Json) -> RunRecipeResult {
    let mut store = Store::new(&folder.join("cas")).expect("a store");
    run_recipe(&mut store, recipe, &BTreeMap::new(), None).expect("a result")
}

fn output(result: &RunRecipeResult) -> &str {
    let (data, _) = result.blobs.first().expect("an output");
    std::str::from_utf8(data).expect("text").trim()
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_gets_no_open_file_and_no_terminal() {
    let folder = tempfile::tempdir().expect("a folder");
    let secret = File::create(folder.path().join("secret")).expect("a file");
    fcntl_setfd(&secret, FdFlags::empty()).expect("a file that others inherit");
    let files = object! {"argv" => vec!["ls", "-l", "/proc/self/fd"]};
    let files = run(folder.path(), &files);
    assert!(!output(&files).contains("secret"), "{}", output(&files));
    let state = run(
        folder.path(),
        &object! {"argv" => vec!["cat", "/proc/self/stat"]},
    );
    let state: Vec<&str> = output(&state).split(' ').collect();
    let (own, session, terminal) = (state[0], state[5], state[6]);
    assert_eq!((session, terminal), (own, "0"));
}

#[cfg(target_os = "linux")]
#[test]
fn time_is_over_for_all_that_a_program_has_started() {
    let folder = tempfile::tempdir().expect("a folder");
    let names = folder.path().join("started");
    let script = format!(
        "sleep 60 & echo $! > {0}; sh -c 'sleep 60' & echo $! >> {0}; sleep 60",
        names.display()
    );
    let start = Instant::now();
    let argv = vec!["sh", "-c", &script];
    let result = run(
        folder.path(),
        &object! {"argv" => argv, "timeout_ms" => 300},
    );
    assert_eq!(result.status, CheckStatus::Timeout);
    assert!(start.elapsed() < Duration::from_secs(5));
    let started = fs::read_to_string(names).expect("the two that it started");
    assert_eq!(started.lines().count(), 2);
    for name in started.lines() {
        // Killed, and perhaps nobody has asked for its result yet.
        let state = fs::read_to_string(format!("/proc/{name}/stat"));
        let ended = |state: String| {
            state
                .rsplit(") ")
                .next()
                .is_some_and(|it| it.starts_with('Z'))
        };
        assert!(state.is_err() || state.is_ok_and(ended), "{name} goes on");
    }
}

#[test]
fn a_part_that_has_left_the_session_does_not_keep_us_waiting() {
    let folder = tempfile::tempdir().expect("a folder");
    let start = Instant::now();
    let argv = vec!["sh", "-c", "setsid sleep 4 & echo hi"];
    let result = run(
        folder.path(),
        &object! {"argv" => argv, "timeout_ms" => 200},
    );
    assert_eq!(result.reason, "timeout after 200ms");
    assert!(start.elapsed() < Duration::from_secs(3));
}

/// The C library would give it to a shell, and that would call an empty program a success.
#[test]
fn a_file_without_a_format_is_no_program() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().expect("a folder");
    let program = folder.path().join("program");
    for content in ["", "exit 0\n"] {
        fs::write(&program, content).expect("a file");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("a new mode");
        let path = program.to_str().expect("a plain path");
        let result = run(folder.path(), &object! {"argv" => vec![path]});
        assert_eq!(result.status, CheckStatus::Error, "{content:?}");
        let expected = format!("OSError: [Errno 8] Exec format error: '{path}'");
        assert_eq!(result.reason, expected);
    }
}

#[test]
fn nothing_is_left_of_the_folder_of_a_run() {
    let folder = tempfile::tempdir().expect("a folder");
    let argv = vec![
        "sh",
        "-c",
        "mkdir -p a/b; echo x > a/b/c; chmod 500 a/b a; pwd",
    ];
    let result = run(folder.path(), &object! {"argv" => argv});
    assert_eq!(result.status, CheckStatus::Pass);
    let place = Path::new(output(&result));
    assert!(place.is_absolute() && !place.exists(), "{place:?}");
}

/// A program can write more than the memory holds. Only what is kept may take room.
#[test]
fn an_output_without_end_is_cut() {
    let folder = tempfile::tempdir().expect("a folder");
    let recipe = object! {
        "argv" => vec!["sh", "-c", "yes | head -c 200000000"],
        "max_output_bytes" => 10,
    };
    let result = run(folder.path(), &recipe);
    assert_eq!(result.status, CheckStatus::Pass);
    assert!(result.stdout_truncated);
    assert_eq!(output(&result), "y\ny\ny\ny\ny");
}
