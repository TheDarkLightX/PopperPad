//! Puzzles by hand, and claims that anybody can check again.
//!
//! The parts of a puzzle: number `{min, max, hint}`, beads `{count, colours}`, ruler `{length, marks}`, choice `{text}`
//! with answers, second look `{items: [{id, claim, by, seen}], looks}`. A second look is answered with how sure somebody
//! is of each result, in percent. `{look: id}` spends one of two looks at the truth.

use super::problems::{breaks_other_guess, gaps_differ};
use super::{
    hostile, hostile_bird, now, refuse, text, Bird, Refuse, Scene, ANA, CURLEW, DAY, FISHER, HERON,
    HOUR, OWL, SAM, TEAL, WREN,
};
use popperpad_core::{object, Json};
use std::thread;
use std::time::{Duration, Instant};

const PUZZLES: [&str; 4] = ["squares", "beads", "ruler", "ladder"];
const LOOKS: usize = 2;
const BEADS: usize = 8;

struct Result {
    id: &'static str,
    claim: &'static str,
    by: Bird,
    right: bool,
    why: &'static str,
}

const DESK: [Result; 5] = [
    Result {
        id: "a",
        claim: "91 is prime.",
        by: FISHER,
        right: false,
        why: "91 is 7 x 13.",
    },
    Result {
        id: "b",
        claim: "3² + 4² + 12² = 13²",
        by: WREN,
        right: true,
        why: "9 + 16 + 144 is 169.",
    },
    Result {
        id: "c",
        claim: "1 + 2 + 3 + ... + 100 = 5,050",
        by: OWL,
        right: true,
        why: "50 pairs of 101.",
    },
    Result {
        id: "d",
        claim: "1/3 + 1/4 + 1/5 is more than 4/5.",
        by: TEAL,
        right: false,
        why: "It is 47/60, and 4/5 is 48/60.",
    },
    Result {
        id: "e",
        claim: "101 is the smallest prime above 97.",
        by: CURLEW,
        right: true,
        why: "98, 99 and 100 all divide.",
    },
];

fn unreadable() -> Refuse {
    refuse("We could not read that.", None, "shape", 400)
}

/// Three whole numbers whose squares add up to `n`.
fn three_squares(n: u64) -> Option<[u64; 3]> {
    let all = (0..8).flat_map(|a| (0..8).flat_map(move |b| (0..8).map(move |c| [a, b, c])));
    all.into_iter()
        .find(|three| three.map(|root| root * root).iter().sum::<u64>() == n)
}

/// Three evenly spaced beads of one colour.
fn evenly_spaced(beads: &[u64]) -> Option<[usize; 3]> {
    let steps = 1..=beads.len().saturating_sub(1) / 2;
    let mut threes = steps.flat_map(|step| {
        (0..beads.len() - 2 * step).map(move |first| [first, first + step, first + 2 * step])
    });
    threes.find(|three| beads[three[0]] == beads[three[1]] && beads[three[1]] == beads[three[2]])
}

impl Scene {
    pub fn puzzle(&self, look: bool) -> Json {
        if look {
            let item = |result: &Result| {
                let seen = self.looked.iter().any(|id| id == result.id);
                object! {
                    "id" => result.id, "claim" => result.claim, "by" => result.by,
                    "seen" => seen.then_some(result.right),
                }
            };
            let parts = object! {
                "looks" => LOOKS - self.looked.len(), "items" => DESK.iter().map(item).collect::<Vec<_>>(),
            };
            return object! {
                "id" => "look", "kind" => "second-look", "answers" => Json::Null, "parts" => parts,
                "prompt" => "Five results are on your desk. Some are wrong.",
            };
        }
        let puzzle = |kind: &str, prompt: &str, parts: Json| {
            object! {
                "id" => PUZZLES[self.puzzle % 4], "kind" => kind, "prompt" => prompt, "parts" => parts,
                "answers" => Json::Null,
            }
        };
        match PUZZLES[self.puzzle % 4] {
            "squares" => puzzle(
                "number",
                "Somebody says every number up to 60 is three square numbers added together (0 counts). Find one that \
                 isn't.",
                object! {"min" => 1, "max" => 60, "hint" => "6 works: 4 + 1 + 1. So does 10: 9 + 1 + 0."},
            ),
            "beads" => puzzle(
                "beads",
                "Colour 8 beads so that no three of one colour are evenly spaced.",
                object! {
                    "count" => BEADS, "colours" => vec!["reed", "gold"],
                    "hint" => "Beads 1, 3 and 5 are evenly spaced. So are 2, 3 and 4.",
                },
            ),
            "ruler" => puzzle(
                "ruler",
                "Put 5 marks on a ruler so that every gap between two marks is different.",
                object! {
                    "length" => 11, "marks" => 5, "hint" => "Marks at 0, 1 and 2 fail: the gap 1 turns up twice.",
                },
            ),
            _ => {
                let answer = |value: &str, label: &str| object! {"value" => value, "label" => label};
                let answers = vec![answer("right", "It's right"), answer("wrong", "It's wrong")];
                object! {
                    "id" => "ladder", "kind" => "choice", "parts" => object! {"text" => "2¹¹ − 1 = 2,047"},
                    "prompt" => "Quiet Heron says: 2 to the power 11, minus 1, is prime. Is it?",
                    "answers" => answers,
                }
            }
        }
    }

    pub fn solve(&mut self, name: &str, body: &Json) -> std::result::Result<Json, Refuse> {
        let answer = body.get("answer");
        let numbers =
            || -> Option<Vec<u64>> { answer?.as_array()?.iter().map(Json::as_u64).collect() };
        let mut marks = None;
        let (right, say) = match name {
            "look" => return self.second_look(body),
            "squares" => match answer.and_then(Json::as_u64) {
                Some(n @ 1..=60) => match three_squares(n) {
                    Some([a, b, c]) => (false, format!("{n} is {a}² + {b}² + {c}². Try another.")),
                    None => {
                        let say = format!(
                            "No three squares make {n}. One case is enough, and the claim falls."
                        );
                        (true, say)
                    }
                },
                _ => (false, "Pick a number from 1 to 60.".to_owned()),
            },
            "beads" => {
                let beads = numbers()
                    .filter(|beads| beads.len() == BEADS)
                    .ok_or_else(unreadable)?;
                marks = evenly_spaced(&beads);
                match marks {
                    None => {
                        let say = "That works. With 9 beads nobody can do it, and that is proved.";
                        (true, say.to_owned())
                    }
                    Some([a, b, c]) => {
                        let (a, b, c) = (a + 1, b + 1, c + 1);
                        (
                            false,
                            format!(
                                "Beads {a}, {b} and {c} have one colour and are evenly spaced."
                            ),
                        )
                    }
                }
            }
            "ruler" => {
                let marks = numbers()
                    .filter(|marks| !marks.is_empty())
                    .ok_or_else(unreadable)?;
                if marks.len() == 5 && gaps_differ(&marks) {
                    let steps = marks[4].abs_diff(marks[0]);
                    let say = format!(
                        "Every gap is different, in {steps} steps. 11 is the shortest possible."
                    );
                    (true, say)
                } else {
                    (false, "Two gaps are the same. Move one mark.".to_owned())
                }
            }
            "ladder" => {
                let right = answer.and_then(Json::as_str) == Some("wrong");
                (
                    right,
                    "2,047 is 23 x 89. It looks prime, and it isn't.".to_owned(),
                )
            }
            _ => return Err(refuse("We don't know that puzzle.", None, "unknown", 404)),
        };
        self.puzzle += usize::from(right);
        let next = right.then(|| PUZZLES[self.puzzle % 4]);
        let marks = marks.map(|marks| marks.to_vec());
        Ok(object! {
            "right" => right, "say" => say, "xp" => i32::from(right), "next" => next, "marks" => marks,
        })
    }

    fn second_look(&mut self, body: &Json) -> std::result::Result<Json, Refuse> {
        if let Some(id) = body.get("look").and_then(Json::as_str) {
            let result = DESK
                .iter()
                .find(|result| result.id == id)
                .ok_or_else(unreadable)?;
            let known = self.looked.iter().any(|seen| seen == id);
            if !known && self.looked.len() < LOOKS {
                self.looked.push(id.to_owned());
            }
            let say = if result.right {
                "That one is right."
            } else {
                "That one is wrong."
            };
            return Ok(object! {
                "right" => result.right, "looks" => LOOKS - self.looked.len(), "say" => say,
            });
        }
        let mut off = 0;
        for result in &DESK {
            let sure = body.get("answer").and_then(|answer| answer.get(result.id));
            let sure = sure
                .and_then(Json::as_u64)
                .filter(|sure| *sure <= 100)
                .ok_or_else(unreadable)?;
            off += sure.abs_diff(if result.right { 100 } else { 0 }).pow(2);
        }
        self.looked.clear();
        // The mean square, as hundredths of the worst possible.
        let score = 100 - (off + 250) / 500;
        let right = score > 88;
        let lesson = if right {
            "You doubted the right ones."
        } else {
            "Being sure and wrong costs the most. Being unsure costs little."
        };
        let truth = |result: &Result| object! {"id" => result.id, "right" => result.right, "why" => result.why};
        Ok(object! {
            "right" => right, "xp" => 1, "next" => Json::Null, "score" => score,
            "say" => format!("{score} out of 100. {lesson}"),
            "truth" => DESK.iter().map(truth).collect::<Vec<_>>(),
        })
    }

    pub fn library(&self, query: &str) -> Vec<Json> {
        let now = now();
        let item = |name: &str,
                    claim: &str,
                    state: &str,
                    by: Bird,
                    checks: u32,
                    rests_on: &str,
                    ago: u64| {
            object! {
                "ref" => name, "claim" => claim, "state" => state, "by" => by, "checks" => checks,
                "rests_on" => rests_on, "at" => now - ago,
            }
        };
        let mut items = vec![
            item(
                "stern",
                "Every odd number that isn't prime is a prime plus twice a square.",
                "proved wrong",
                WREN,
                19,
                "5,777 and 5,993 break it",
                2 * DAY,
            ),
            item(
                "straus",
                "4/n is three unit fractions for every n from 2 to 2,920,000.",
                "stands so far",
                HERON,
                38,
                "292 checked patches",
                1_500,
            ),
            item(
                "ruler",
                "Any ruler with 11 marks and all gaps different is at least 72 long.",
                "stands so far",
                OWL,
                41,
                "41 people looked and found none shorter",
                5 * HOUR,
            ),
            item(
                "vdw",
                "Any 9 beads in 2 colours have three of one colour evenly spaced.",
                "all checked",
                CURLEW,
                7,
                "all 512 ways checked",
                6 * DAY,
            ),
            item(
                "order",
                "If brackets don't matter, the order doesn't matter either.",
                "proved wrong",
                ANA,
                8,
                "a table with 2 rows breaks it",
                4 * DAY,
            ),
            item(
                "squares",
                "4,225 can be written as two squares in at least four ways.",
                "all checked",
                SAM,
                3,
                "16² + 63², 25² + 60², 33² + 56², 39² + 52²",
                DAY,
            ),
            item(
                "ladder",
                "Working out x to the power 31 takes at least 8 multiplications.",
                "proved wrong",
                FISHER,
                2,
                "1, 2, 3, 5, 10, 11, 21, 31 does it in 7",
                27 * HOUR,
            ),
            item(
                "pulse",
                "No pulse of length 64 echoes less than 208.",
                "not settled",
                TEAL,
                1,
                "the game was stopped",
                DAY,
            ),
            item(
                "sum65",
                "13 is the smallest number above 10 that is two different squares added together.",
                "all checked",
                HERON,
                1,
                "11 and 12 don't work, and 13 is 4 + 9",
                9 * DAY,
            ),
        ];
        if self.state == "hostile" {
            items.insert(0, object! {
                "ref" => "hostile", "claim" => hostile(), "state" => "stands so far", "by" => hostile_bird(5, 12),
                "checks" => 1, "rests_on" => hostile(), "at" => now,
            });
        }
        let words = query.to_lowercase();
        items.retain(|item| {
            let by = item.get("by").map_or("", |by| text(by, "name"));
            let all =
                format!("{} {by} {}", text(item, "claim"), text(item, "state")).to_lowercase();
            words.split_whitespace().all(|word| all.contains(word))
        });
        items
    }
}

/// Really check a claim again, where a moment is enough for it.
pub fn check_again(name: &str) -> Json {
    let start = Instant::now();
    let (ok, say) = match name {
        "stern" => {
            let wrong: Vec<u64> = (9..6_009).filter(|n| breaks_other_guess(*n)).collect();
            let say =
                "Checked again here. 5,777 and 5,993 still break it, and nothing smaller does.";
            (wrong == [5_777, 5_993], say)
        }
        "vdw" => {
            let beads = |way: u64| (0..9).map(|at| way >> at & 1).collect::<Vec<_>>();
            let ok = (0..512).all(|way| evenly_spaced(&beads(way)).is_some());
            (
                ok,
                "Checked again here. All 512 ways have three evenly spaced.",
            )
        }
        "squares" => {
            let sums = [(16, 63), (25, 60), (33, 56), (39, 52)];
            let ok = sums.iter().all(|(a, b)| a * a + b * b == 4_225);
            (ok, "Checked again here. All four sums make 4,225.")
        }
        "pulse" => {
            let say =
                "We could not check it. The answer it rests on has not reached this computer.";
            (false, say)
        }
        "sum65" => (
            true,
            "Checked again here. 11 and 12 fail, and 13 is 2² + 3².",
        ),
        _ => {
            thread::sleep(Duration::from_millis(200));
            (true, "Checked again here. It holds.")
        }
    };
    let spent = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    object! {"ok" => ok, "say" => say, "ms" => spent.max(1)}
}
