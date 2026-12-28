//! Problems whose check the host writes. The form shows programs as text, and the terms carry them as trees.

use super::Refuse;
use popperpad_commons::value::MAX_INT;
use popperpad_commons::{object, Json};
use popperpad_kernels::{program, Family};

pub const NAME: &str = "pocket";
/// Settings that hold a program.
const PROGRAMS: [&str; 3] = ["make", "check", "find"];
/// The most cells one run may have. They cost nothing until a program uses them.
const MEMORY: u64 = 1 << 20;
/// A step is about a nanosecond, so a search for one patch ends after about a quarter of an hour. Nobody should have to
/// wait longer for a stranger's program.
const SEARCH: u64 = 1_000_000_000_000;

const CHECK: &str = "def main(answer, piece, goal):\n    assert answer * answer == goal, \"that is not the root\"\n    return 1\n";
const FIND: &str = "def main(piece, goal):\n    n = 0\n    while n * n < goal:\n        n += 1\n    return n\n";
const MAKE: &str = "def main(number, index, most):\n    return [mix(number + i) % most + 1 for i in range(10)]\n";
const MARK: &str = "def main(case, answer, most):\n    assert answer == sorted(case), \"not in order\"\n    return 1\n";
const STARTER: &str = "def main(case):\n    return case\n";

fn written(key: &str, label: &str, kind: &str, help: &str) -> Json {
    object! {"key" => key, "label" => label, "kind" => kind, "help" => help, "optional" => key == "find"}
}

fn number(key: &str, label: &str, max: u64, help: &str) -> Json {
    object! {"key" => key, "label" => label, "kind" => "int", "min" => 1, "max" => max, "help" => help}
}

/// Two forms: one for a check of answers, one for a contest between programs.
pub fn forms(family: &dyn Family) -> Vec<Json> {
    let args = written("args", "Values for the programs", "json", "A list, like [144]. Every program gets them last.");
    // A second of an ordinary computer. The rules allow less and say so.
    let steps = |key: &str, label: &str, help: &str| number(key, label, 1_000_000_000, help);
    let form = |title: &str, plays: Vec<&str>, example: Json, fields: Vec<Json>, cut: Json| {
        object! {
            "name" => NAME, "title" => title, "about" => family.about(), "plays" => plays, "example" => example,
            "fields" => fields, "piece" => family.piece(), "cause" => Json::Null, "measure" => family.measure(), "cut" => cut,
        }
    };
    vec![
        form(
            family.title(),
            vec!["sweep", "relay", "duel", "order"],
            object! {"check" => CHECK, "find" => FIND, "args" => vec![144_u64], "work" => 1_000_u64, "size" => 1_u64},
            vec![
                written("check", "The check", "long", "It gets the answer and the number of the patch, and returns the score. It fails when the answer is wrong."),
                written("find", "A search, if you have one", "long", "It gets the number of the patch and returns an answer. Without one, people have to find answers themselves."),
                args.clone(),
                steps("work", "Steps for one check", "A step is about a nanosecond."),
                number("size", "Score of a finished patch", MAX_INT, "Only for a Frontier: what the check returns when a patch is complete."),
            ],
            object! {"size" => 1_u64, "count" => MAX_INT},
        ),
        form(
            "Your own contest between programs",
            vec!["field"],
            object! {
                "make" => MAKE, "check" => MARK, "args" => vec![100_u64], "cases" => 16_u64, "fuel" => 100_000_u64,
                "work" => 10_000_u64, "starter" => STARTER,
            },
            vec![
                written("make", "What makes a case", "long", "It gets a drawn number and the number of the case. Nobody knows them before all programs are sealed."),
                written("check", "What marks a result", "long", "It gets the case and what a program made of it, and returns points."),
                written("starter", "The program people start from", "long", "It gets a case and returns a result. A plain one that works is best."),
                args,
                number("cases", "Cases in each draw", 64, "More cases mean less luck."),
                steps("fuel", "Steps for a program on one case", "The same for everybody. A step is about a nanosecond."),
                steps("work", "Steps for marking one result", "Also for making one case."),
            ],
            Json::Null,
        ),
    ]
}

/// What was typed, as the settings that the rules know. Other families are passed on as they are.
pub fn settings(family: &str, typed: &Json) -> Result<Json, Refuse> {
    let (NAME, Json::Object(map)) = (family, typed) else { return Ok(typed.clone()) };
    let mut map = map.clone();
    for key in PROGRAMS {
        let Some(text) = map.get(key).and_then(Json::as_str) else { continue };
        let tree = program(text).map_err(|error| {
            let what = if key == "find" { "The search" } else if key == "make" { "What makes a case" } else { "The check" };
            Refuse::new("program", format!("{what}: {}", Refuse::from(error).say))
        })?;
        map.insert(key.to_owned(), tree);
    }
    map.entry("memory".to_owned()).or_insert_with(|| MEMORY.into());
    if !map.contains_key("make") {
        map.entry("find".to_owned()).or_insert(Json::Null);
        map.entry("search".to_owned()).or_insert_with(|| SEARCH.into());
        map.entry("size".to_owned()).or_insert_with(|| 1_u64.into());
    }
    Ok(Json::Object(map))
}
