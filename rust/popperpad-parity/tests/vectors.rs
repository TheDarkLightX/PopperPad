//! Every recorded answer of the Python reference, replayed through the Rust code.

use popperpad_core::json::{dumps, loads, Json, Layout};
use popperpad_parity::answer;

#[test]
fn rust_gives_every_recorded_answer() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vectors/rust");
    // Compared as text: 1, 1.0 and true are different answers, and NaN equals itself.
    let shown = |value: &Json| dumps(value, Layout::Line).expect("an answer is JSON");
    let (mut replayed, mut different) = (0, Vec::new());
    for entry in std::fs::read_dir(folder).expect("the folder of vectors") {
        let path = entry.expect("a folder entry").path();
        let lines = std::fs::read_to_string(&path).expect("a vector file");
        for line in lines.lines() {
            let vector = loads(line).expect("a vector is JSON");
            let got = answer(vector.get("call").expect("a call"));
            if shown(&got) != shown(vector.get("answer").expect("an answer")) {
                different.push(format!("{line}\nrust: {got:?}"));
            }
            replayed += 1;
        }
    }
    assert!(replayed > 0);
    assert!(
        different.is_empty(),
        "{} of {replayed} answers differ, such as\n{}",
        different.len(),
        different
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
