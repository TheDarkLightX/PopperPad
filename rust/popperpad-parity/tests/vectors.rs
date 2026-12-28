//! Every recorded answer of the Python reference, replayed through the Rust code.

use popperpad_core::json::{dumps, loads, Json, Layout};
use popperpad_parity::answer;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;

#[test]
fn rust_gives_every_recorded_answer() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vectors/rust");
    let files = fs::read_dir(folder).expect("the folder of vectors");
    let files = files.map(|entry| entry.expect("a folder entry").path());
    let files: Mutex<Vec<PathBuf>> = Mutex::new(files.collect());
    // Each processor takes one file after another.
    let (replayed, different) = thread::scope(|scope| {
        let replay_all = || {
            let (mut replayed, mut different) = (0, Vec::new());
            loop {
                let next = files.lock().expect("a list of files").pop();
                let Some(path) = next else {
                    return (replayed, different);
                };
                replayed += replay(&path, &mut different);
            }
        };
        let processors = thread::available_parallelism().map_or(1, usize::from);
        let threads: Vec<_> = (0..processors).map(|_| scope.spawn(replay_all)).collect();
        let done = threads
            .into_iter()
            .map(|thread| thread.join().expect("answers"));
        done.fold(
            (0, Vec::new()),
            |(count, mut all), (replayed, different)| {
                all.extend(different);
                (count + replayed, all)
            },
        )
    });
    assert!(replayed > 0);
    assert!(
        different.is_empty(),
        "{} of {replayed} answers differ, such as\n{}",
        different.len(),
        different[..different.len().min(5)].join("\n")
    );
}

/// How many answers a file has. Those that differ are added to the others.
fn replay(path: &PathBuf, different: &mut Vec<String>) -> usize {
    // Compared as text: 1, 1.0 and true are different answers, and NaN equals itself.
    let shown = |value: &Json| dumps(value, Layout::Line).expect("an answer is JSON");
    let lines = fs::read_to_string(path).expect("a vector file");
    for line in lines.lines() {
        let vector = loads(line).expect("a vector is JSON");
        let got = answer(vector.get("call").expect("a call"));
        if shown(&got) != shown(vector.get("answer").expect("an answer")) {
            different.push(format!("{line}\nrust: {got:?}"));
        }
    }
    lines.lines().count()
}
