//! What every family has to do, tried on every family: answers that pass their own check, damage that is refused,
//! settings and answers from strangers that cost little and never panic, and the same answer for the same seed.

// The time bound of a check is measured here, outside the pure library.
#![allow(clippy::disallowed_types)]

use popperpad_commons::entry::{write, Draft};
use popperpad_commons::name::{Key, Keys};
use popperpad_commons::terms::{read, Play};
use popperpad_core::{object, Json};
use popperpad_kernels::{all, read_answer, score, write_answer, Family, Found, Use};
use std::time::{Duration, Instant};

/// A check of a stranger's answer may take this long here, in a build without optimization, on a busy computer.
const SLOW: Duration = Duration::from_secs(4);

fn found(family: &dyn Family, seed: u64) -> Option<Found> {
    let params = family.example();
    let mut search = family.find(&params, piece(family), seed, None).ok()?;
    let mut best = None;
    for _ in 0..200 {
        let progress = search.step(200_000);
        best = progress.best.or(best);
        if progress.over || best.is_some() {
            break;
        }
    }
    best
}

fn piece(family: &dyn Family) -> Option<u64> {
    family.cut(&family.example()).ok().map(|_| 0)
}

fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let begun = Instant::now();
    let out = work();
    assert!(begun.elapsed() < SLOW, "{what} took {:?}", begun.elapsed());
    out
}

#[test]
fn every_example_is_admitted_and_described() {
    let mut names: Vec<&str> = all().iter().map(|family| family.name()).collect();
    for family in all() {
        let params = family.example();
        family
            .admit(&params)
            .unwrap_or_else(|error| panic!("{}: {error:?}", family.name()));
        let name = family.name();
        assert!(
            (2..=40).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        );
        assert!(
            !family.title().is_empty() && family.about().len() > 60,
            "{name}"
        );
        assert!(!family.describe(&params, piece(*family)).is_empty());
        assert!(
            family
                .fields()
                .as_array()
                .is_some_and(|fields| !fields.is_empty()),
            "{name}"
        );
        let words = format!(
            "{} {} {}",
            family.title(),
            family.about(),
            family.describe(&params, None)
        );
        for banned in [
            "wallet",
            "token",
            "stake",
            "mining",
            "blockchain",
            "nonce",
            "hash",
        ] {
            assert!(!words.to_lowercase().contains(banned), "{name}: {banned}");
        }
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), all().len());
}

#[test]
fn a_search_on_the_example_finds_an_answer_that_passes_its_check() {
    for family in all() {
        let params = family.example();
        let Some(found) = found(*family, 1) else {
            // Only a problem whose host wrote no search may find nothing.
            assert_eq!(family.name(), "pocket");
            continue;
        };
        let raw = write_answer(&found.answer).unwrap();
        let answer = read_answer(&raw).unwrap();
        assert_eq!(answer, found.answer);
        let score = timed(family.name(), || {
            family.check(&params, piece(*family), &answer, None)
        });
        assert_eq!(score.unwrap(), found.score, "{}", family.name());
        let picture = family.picture(&params, piece(*family), &answer).unwrap();
        let kind = picture
            .get("kind")
            .and_then(Json::as_str)
            .unwrap_or_default();
        assert!(
            ["grid", "bars", "graph", "path", "text"].contains(&kind),
            "{}",
            family.name()
        );
        assert!(
            write_answer(&picture).unwrap().len() < 64 * 1024,
            "{}",
            family.name()
        );
    }
}

#[test]
fn the_same_seed_gives_the_same_answer() {
    for family in all() {
        let (a, b) = (found(*family, 7), found(*family, 7));
        assert_eq!(a, b, "{}", family.name());
    }
}

/// Every whole number of an answer replaced, one at a time, by something of the wrong kind or size.
fn damaged(answer: &Json) -> Vec<Json> {
    let mut out = Vec::new();
    let bad = [
        Json::Bool(true),
        Json::Null,
        Json::Float(1.5),
        Json::from("7"),
        Json::from(vec![1_u64]),
        object! {"x" => 1_u64},
        popperpad_core::json::loads("1000000000000000000000000000000").unwrap(),
    ];
    fn places(value: &Json, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        match value {
            Json::Int(_) => out.push(path.clone()),
            Json::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    path.push(i);
                    places(item, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    fn at<'a>(value: &'a mut Json, path: &[usize]) -> &'a mut Json {
        path.iter().fold(value, |value, i| match value {
            Json::Array(items) => &mut items[*i],
            other => other,
        })
    }
    let mut all = Vec::new();
    places(answer, &mut Vec::new(), &mut all);
    // A sample of places, so that long answers stay quick.
    let step = (all.len() / 40).max(1);
    for path in all.iter().step_by(step) {
        for replacement in &bad {
            let mut copy = answer.clone();
            *at(&mut copy, path) = replacement.clone();
            out.push(copy);
        }
    }
    out
}

#[test]
fn damage_of_the_wrong_kind_is_refused_and_nothing_panics() {
    for family in all() {
        let params = family.example();
        let shard = piece(*family);
        let Some(found) = found(*family, 2) else {
            continue;
        };
        let mutants = damaged(&found.answer);
        for mutant in &mutants {
            let result = timed(family.name(), || family.check(&params, shard, mutant, None));
            assert!(result.is_err(), "{} accepted {mutant:?}", family.name());
            let _ = family.picture(&params, shard, mutant);
        }
        // The whole answer of the wrong shape.
        let shapes = [
            Json::Null,
            Json::from(0_u64),
            Json::from(""),
            Json::Array(vec![]),
            object! {},
            Json::Array(vec![Json::Array(vec![]); 3]),
        ];
        for shape in shapes {
            assert!(
                family.check(&params, shard, &shape, None).is_err(),
                "{} accepted {shape:?}",
                family.name()
            );
        }
        // A piece that does not exist.
        assert!(
            family
                .check(&params, Some(1 << 52), &found.answer, None)
                .is_err(),
            "{}",
            family.name()
        );
    }
}

#[test]
fn hostile_settings_are_refused_quickly() {
    let odd = [
        Json::Null,
        Json::Bool(true),
        Json::Float(2.0),
        Json::from(-1_i64),
        Json::from(0_u64),
        Json::from(u64::MAX),
        Json::from((1_u64 << 53) - 1),
        Json::from("x".repeat(20_000)),
        Json::Array(vec![Json::from(1_u64); 5_000]),
    ];
    for family in all() {
        let Json::Object(example) = family.example() else {
            panic!("{}", family.name())
        };
        for key in example.keys() {
            for value in &odd {
                let mut params = example.clone();
                params.insert(key.clone(), value.clone());
                let params = Json::Object(params);
                if timed(family.name(), || family.admit(&params)).is_ok() {
                    // Some odd values are fine for some fields. Then the check must still be quick.
                    if let Some(found) = found(*family, 3) {
                        let _ = timed(family.name(), || {
                            family.check(&params, None, &found.answer, None)
                        });
                    }
                }
            }
            let mut fewer = example.clone();
            fewer.shift_remove(key);
            assert!(
                family.admit(&Json::Object(fewer)).is_err(),
                "{} without {key}",
                family.name()
            );
        }
        let mut more = example.clone();
        more.insert("extra".into(), Json::from(1_u64));
        assert!(
            family.admit(&Json::Object(more)).is_err(),
            "{} with an extra field",
            family.name()
        );
        assert!(family.admit(&Json::Array(vec![])).is_err());
    }
}

#[test]
fn a_game_scores_answers_through_its_terms() {
    for family in all() {
        for usage in family.uses() {
            let Use::Game(play) = usage else { continue };
            if *play == Play::Field {
                continue;
            }
            let params = family.example();
            let sweep = *play == Play::Sweep;
            let (size, count) = family
                .cut(&params)
                .map_or((1, 1), |cut| (cut.size, cut.count.min(4)));
            let reward = if sweep {
                object! {"unit" => "credits", "rate" => 1_u64, "budget" => 4_u64}
            } else {
                object! {"unit" => "credits", "pot" => 10_u64, "start" => 0_u64, "target" => 1_u64}
            };
            let body = object! {
                "title" => "A test", "about" => "", "play" => play.name(),
                "task" => object! {"family" => family.name(), "params" => params.clone(), "size" => size, "count" => count},
                "reward" => reward,
                "clock" => object! {"opens" => 100_u64, "ask" => 10_u64, "work" => 10_u64, "open" => 10_u64, "rounds" => 2_u64},
                "witnesses" => if sweep { vec![] } else { vec![Key([9; 32])] },
                "seats" => object! {"lobby" => 4_u64, "bar" => 1_u64, "honors" => Vec::<Key>::new()},
            };
            let draft = Draft {
                keys: Keys {
                    line: [7; 32],
                    bind: [7; 32],
                },
                seq: 0,
                prev: None,
                at: 50,
                kind: "game",
                body,
            };
            let terms = read(&write(draft, |_| [0; 64]).unwrap()).unwrap();
            let Some(found) = found(*family, 4) else {
                continue;
            };
            let raw = write_answer(&found.answer).unwrap();
            let shard = sweep.then_some(0);
            assert_eq!(
                score(&terms, shard, &raw, None).unwrap(),
                found.score,
                "{} {}",
                family.name(),
                play.name()
            );
            assert!(score(&terms, if sweep { None } else { Some(0) }, &raw, None).is_err());
            let mut longer = raw.clone();
            longer.insert(0, b' ');
            assert!(score(&terms, shard, &longer, None).is_err());
        }
    }
}
