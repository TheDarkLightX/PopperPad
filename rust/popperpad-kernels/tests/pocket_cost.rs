//! How long everybody's computer works for a stranger's check or contest entry at the most that is admitted.
//!
//! The programs are the slowest of those in `popperpad-pocket/tests/worst.rs`, which measures many more.

// The time is measured here, outside the pure library.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use popperpad_core::{object, Json, Map};
use popperpad_kernels::{get, program, Family};
use std::time::Instant;

/// The slowest ways we know to use up all steps. Each has its own setup.
fn slow() -> Vec<(&'static str, String)> {
    let next = |times: usize| format!("a{}", "[0]".repeat(times));
    let circle = |n: usize, list: &str| {
        format!(
            "    n = {n}\n    xs = [0] * n\n    for i in range(n):\n        x = {list}\n        while len(x) > 1: x.pop()\n        \
             xs[i] = x\n    x = 0\n    for i in range(n):\n        y = (x * 1664521 + 12347) % n\n        xs[x][0] = xs[y]\n        \
             x = y\n    a = xs[0]\n    xs = 0\n    while True: a = {}\n",
            next(55)
        )
    };
    let places = format!("{}x{}", "xs[".repeat(55), "]".repeat(55));
    vec![
        ("a circle of short lists", circle(2304, "[0]")),
        ("a circle of lists that were longer", circle(2304, "[0] * 14 + [0]")),
        (
            "a circle in one long list",
            format!("    n = 16384\n    xs = [(i * 2862933 + 12345) % n for i in range(n)]\n    x = 0\n    while True: x = {places}\n"),
        ),
        (
            "sorting pairs",
            "    xs = [[mix(i) % 9, mix(0 - i)] for i in range(1500)]\n    while True: ys = sorted(xs)\n".to_owned(),
        ),
        ("counting", "    i = 0\n    while True: i += 1\n".to_owned()),
    ]
}

fn pocket() -> &'static dyn Family {
    get("pocket").expect("this family is known")
}

fn with(params: &Map, changes: &[(&str, Json)]) -> Json {
    let mut params = params.clone();
    for (key, value) in changes {
        params.insert((*key).to_owned(), value.clone());
    }
    Json::Object(params)
}

/// The largest number that is admitted for a setting.
fn most(params: &Map, key: &str) -> u64 {
    let (mut least, mut above) = (1, 1_u64 << 50);
    while above - least > 1 {
        let middle = least + (above - least) / 2;
        if pocket()
            .admit(&with(params, &[(key, middle.into())]))
            .is_ok()
        {
            least = middle;
        } else {
            above = middle;
        }
    }
    least
}

fn largest(params: Json, keys: &[&str]) -> Map {
    let Json::Object(mut params) = params else {
        panic!("settings have names")
    };
    pocket()
        .admit(&Json::Object(params.clone()))
        .expect("small settings are admitted");
    for key in keys {
        params.insert((*key).to_owned(), most(&params, key).into());
    }
    params
}

/// Seconds this thread had a processor to itself, so that other programs count as little as possible.
fn seconds(since: Instant) -> f64 {
    let told = std::fs::read_to_string("/proc/thread-self/schedstat");
    let spent = told
        .ok()
        .and_then(|text| text.split(' ').next()?.parse::<f64>().ok());
    spent.map_or_else(|| since.elapsed().as_secs_f64(), |spent| spent / 1e9)
}

/// `cargo test --release -p popperpad-kernels --test pocket_cost -- --ignored --nocapture`
#[test]
#[ignore = "measures time: run it in release mode"]
fn the_slowest_admitted_check_and_entry_end_soon() {
    let since = Instant::now();
    let idle = "def main(answer, piece):\n    return 0\n";
    let check = object! {
        "check" => program(idle).unwrap(), "find" => Json::Null, "args" => Vec::<u64>::new(), "work" => 1_u64,
        "search" => 1_u64, "memory" => 1_u64, "size" => 1_u64,
    };
    let check = largest(check, &["work", "memory"]);
    let ones = "def main(number, index):\n    return 1\n";
    // Making a case and marking a plain result take a few steps.
    let field = object! {
        "make" => program(ones).unwrap(), "check" => program(ones).unwrap(), "args" => Vec::<u64>::new(),
        "cases" => 1_u64, "fuel" => 1_u64, "work" => 100_u64, "memory" => 100_u64, "starter" => "",
    };
    let many = largest(field.clone(), &["memory", "cases", "fuel"]);
    let long = largest(field, &["memory", "work", "cases", "fuel"]);
    for (name, body) in slow() {
        let source = program(&format!("def main(answer, piece):\n{body}")).unwrap();
        let start = seconds(since);
        let end = pocket().check(
            &with(&check, &[("check", source.clone())]),
            None,
            &1_u64.into(),
            None,
        );
        let one = seconds(since) - start;
        assert!(
            end.unwrap_err().message.contains("used up its steps"),
            "{name}"
        );

        // Many cases of a slow entry, and few cases that are slow to mark.
        let entry = program(&format!("def main(case):\n{body}")).unwrap();
        let start = seconds(since);
        let score = pocket().check(&Json::Object(many.clone()), None, &entry, Some(&[7; 32]));
        let whole = seconds(since) - start;
        assert_eq!(score.unwrap(), 0, "{name}");
        let start = seconds(since);
        let marked = with(&long, &[("check", source)]);
        let score = pocket().check(&marked, None, &entry, Some(&[7; 32]));
        let marking = seconds(since) - start;
        assert_eq!(score.unwrap(), 0, "{name}");
        println!(
            "{name}: a check {one:.2} s, an entry {whole:.2} s, with slow marking {marking:.2} s"
        );
        // Three times what we measure on a core with 2 GHz, for slower computers and busy ones.
        assert!(one < 1.0, "{name}: {one}");
        assert!(whole < 6.0 && marking < 6.0, "{name}: {whole} {marking}");
    }
}
