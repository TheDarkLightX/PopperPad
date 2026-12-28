//! Problems whose check the host writes. The form shows programs as text, and the terms carry them as trees.

use super::Refuse;
use popperpad_commons::value::MAX_INT;
use popperpad_commons::{object, Json};
use popperpad_kernels::{program, Family};

pub const NAME: &str = "pocket";
/// Settings that hold a program.
const PROGRAMS: [&str; 3] = ["make", "check", "find"];
/// The cells one check may have: as many as the rules allow, because they cost nothing until a program uses them.
const MEMORY: u64 = 1 << 15;
/// The most steps the rules allow for one check, or for a program on one case.
const MOST_STEPS: u64 = 20_000_000;
/// Steps of a search for one patch: half an hour for most programs, and many hours for one that jumps around in much
/// memory. It runs in a locked process that its owner can stop at any time.
const SEARCH: u64 = 1_000_000_000_000;

const CHECK: &str = "def main(answer, piece, goal):\n    assert answer * answer == goal, \"that is not the root\"\n    return 1\n";
const FIND: &str =
    "def main(piece, goal):\n    n = 0\n    while n * n < goal:\n        n += 1\n    return n\n";
const MAKE: &str =
    "def main(number, index, most):\n    return [mix(number + i) % most + 1 for i in range(10)]\n";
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
    let args = written(
        "args",
        "Values for the programs",
        "json",
        "A list, like [144]. Every program gets them last.",
    );
    let steps = |key: &str, label: &str, help: &str| number(key, label, MOST_STEPS, help);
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
                steps("work", "Steps for one check", "Everybody's computer runs the check on every answer. A million steps take it 1 to 3 thousandths of a second, and 16 for the slowest programs we know."),
                number("size", "Score of a finished patch", MAX_INT, "Only for a Frontier: what the check returns when a patch is complete."),
            ],
            object! {"size" => 1_u64, "count" => MAX_INT},
        ),
        form(
            "Your own contest between programs",
            vec!["field"],
            object! {
                "make" => MAKE, "check" => MARK, "args" => vec![100_u64], "cases" => 16_u64, "fuel" => 200_000_u64,
                "work" => 20_000_u64, "starter" => STARTER,
            },
            vec![
                written("make", "What makes a case", "long", "It gets a drawn number and the number of the case. Nobody knows them before all programs are sealed."),
                written("check", "What marks a result", "long", "It gets the case and what a program made of it, and returns points."),
                written("starter", "The program people start from", "long", "It gets a case and returns a result. A plain one that works is best."),
                args,
                number("cases", "Cases in each draw", 64, "More cases mean less luck, and more work for everybody who counts the points."),
                steps("fuel", "Steps for a program on one case", "The same for everybody. With 16 cases, 200,000 steps here and 20,000 for marking, one program takes every computer about a hundredth of a second, and 0.07 seconds if it is the slowest kind we know."),
                steps("work", "Steps for marking one result", "Making a case may take as many. All cases of one program together may use 120 million steps. That takes a quarter of a second for most programs, and two seconds for the slowest kind we know."),
            ],
            Json::Null,
        ),
    ]
}

/// What was typed, as the settings that the rules know. Other families are passed on as they are.
pub fn settings(family: &str, typed: &Json) -> Result<Json, Refuse> {
    let (NAME, Json::Object(map)) = (family, typed) else {
        return Ok(typed.clone());
    };
    let mut map = map.clone();
    for key in PROGRAMS {
        let Some(text) = map.get(key).and_then(Json::as_str) else {
            continue;
        };
        let tree = program(text).map_err(|error| {
            let what = if key == "find" {
                "The search"
            } else if key == "make" {
                "What makes a case"
            } else {
                "The check"
            };
            Refuse::new("program", format!("{what}: {}", Refuse::from(error).say))
        })?;
        map.insert(key.to_owned(), tree);
    }
    map.entry("memory".to_owned())
        .or_insert_with(|| MEMORY.into());
    if !map.contains_key("make") {
        map.entry("find".to_owned()).or_insert(Json::Null);
        map.entry("search".to_owned())
            .or_insert_with(|| SEARCH.into());
        map.entry("size".to_owned()).or_insert_with(|| 1_u64.into());
    }
    Ok(Json::Object(map))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example of a form with one number changed.
    fn admitted(form: &Json, key: &str, value: u64) -> bool {
        let Some(Json::Object(mut typed)) = form.get("example").cloned() else {
            panic!("a form has an example")
        };
        typed.insert(key.to_owned(), value.into());
        let family = popperpad_kernels::get(NAME).expect("this family is known");
        settings(NAME, &Json::Object(typed)).is_ok_and(|params| family.admit(&params).is_ok())
    }

    #[test]
    fn the_forms_offer_exactly_what_the_rules_allow() {
        let family = popperpad_kernels::get(NAME).expect("this family is known");
        for form in forms(family) {
            let list = |name: &str| {
                form.get(name)
                    .and_then(Json::as_array)
                    .expect("a form has fields")
                    .to_vec()
            };
            for field in list("fields") {
                let Some(max) = field.get("max").and_then(Json::as_u64) else {
                    continue;
                };
                let key = field
                    .get("key")
                    .and_then(Json::as_str)
                    .expect("a field has a key");
                // A longer patch is no more work for a check, so the rules stop only at a much larger size.
                if key == "size" {
                    continue;
                }
                assert!(!admitted(&form, key, max + 1), "{key}");
                // Sixteen cases of the longest program are too much together.
                let single = form
                    .get("example")
                    .and_then(|typed| typed.get("cases"))
                    .is_none()
                    || key == "cases";
                assert_eq!(admitted(&form, key, max), single, "{key}");
            }
        }
    }

    #[test]
    fn a_contest_as_the_form_suggests_it_is_far_below_the_limits() {
        let family = popperpad_kernels::get(NAME).expect("this family is known");
        let contest = &forms(family)[1];
        // Ten times the steps, or all the cases, are still fine.
        for (key, value) in [("fuel", 2_000_000), ("work", 200_000), ("cases", 64)] {
            assert!(admitted(contest, key, value), "{key}");
        }
    }
}
