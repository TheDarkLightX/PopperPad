//! Problems of all four kinds, in every state.
//!
//! Beyond a problem's own fields the page reads:
//!
//! - `pay`: `{rate, size, budget, count}` for a frontier, `{pot, start, target}` for the others
//! - `clock`: `{opens, ask, work, open, rounds}` in seconds, `steps`: `[{name, from, to}]` for the round under way
//! - `rounds`: `[{n, state, close, by, best, units, paid, note}]`, `faults`: `[{who, say, round, at, ref}]`
//! - `map` of a frontier: `{kind: "tiles", count, states, size, finds: [{tile, text, by}]}` with a letter for each
//!   tile: `.` open, `w` with somebody, `m` with me, `d` checked, `y` checked by me, `f` broke the claim
//! - `map` of a record run: `{kind: "record", start, target, label, points: [{round, score, text, by, at}], best}`
//! - `map` of a duel: `{kind: "sides", claim, tries, proof, counter}`, each side null or `{by, text, at, picture}`
//! - `map` of a level field: `{kind: "field", budget, starter, replay, note}`

use super::{
    done, grouped, hostile, hostile_bird, now, number, refuse, text, with, Bird, Refuse, Scene,
    ANA, CURLEW, DAY, FISHER, HERON, HOUR, ME, OWL, SAM, TEAL, TERN, WREN,
};
use popperpad_core::{object, Json};

const PARCELS: [u64; 24] = [
    42, 17, 63, 28, 35, 51, 9, 74, 22, 38, 57, 13, 46, 31, 68, 19, 25, 54, 7, 33, 61, 15, 48, 27,
];
const VAN: u64 = 100;
/// The games whose hosts asked this computer to keep time.
const ASKED: [&str; 2] = ["tests", "vans"];
const STARTER: &str = "\
def place(parcel, vans, limit):
    # vans[i] is how full van i is. Return the van to use,
    # or len(vans) to call a new one.
    for i in range(len(vans)):
        if vans[i] + parcel <= limit:
            return i
    return len(vans)
";

const BEST: &str = "\
def place(parcel, vans, limit):
    # The fullest van that still has room.
    best = len(vans)
    for i in range(len(vans)):
        if vans[i] + parcel <= limit and (best == len(vans) or vans[i] > vans[best]):
            best = i
    return best
";

/// Goldbach's other guess: an odd number that is not prime is a prime plus twice a square.
pub fn breaks_other_guess(n: u64) -> bool {
    let squares = (1..).map(|k| 2 * k * k).take_while(|twice| *twice < n);
    n % 2 == 1 && !is_prime(n) && !squares.map(|twice| n - twice).any(is_prime)
}

fn is_prime(n: u64) -> bool {
    n > 1
        && (2..)
            .take_while(|d| d * d <= n)
            .all(|d| !n.is_multiple_of(d))
}

pub fn gaps_differ(marks: &[u64]) -> bool {
    let after = |at: usize| {
        marks[at + 1..]
            .iter()
            .map(move |mark| mark.abs_diff(marks[at]))
    };
    let mut gaps: Vec<u64> = (0..marks.len()).flat_map(after).collect();
    let all = gaps.len();
    gaps.sort_unstable();
    gaps.dedup();
    gaps.len() == all
}

/// Each parcel goes into the first van with room for it.
fn packed(tidy: bool) -> Vec<Vec<u64>> {
    let mut parcels = PARCELS;
    if tidy {
        parcels.sort_unstable_by(|a, b| b.cmp(a));
    }
    let mut vans: Vec<Vec<u64>> = Vec::new();
    for size in parcels {
        let room = |van: &&mut Vec<u64>| van.iter().sum::<u64>() + size <= VAN;
        match vans.iter_mut().find(room) {
            Some(van) => van.push(size),
            None => vans.push(vec![size]),
        }
    }
    vans
}

fn vans(vans: Vec<Vec<u64>>) -> Json {
    object! {"kind" => "bars", "bars" => vans, "limit" => VAN, "label" => "Van"}
}

/// Numbers below 100 that look drawn and are always the same.
fn rolls() -> impl Iterator<Item = u32> {
    let next = |seen: &u32| Some(seen.wrapping_mul(1_103_515_245).wrapping_add(12_345));
    std::iter::successors(Some(7), next).map(|drawn| (drawn >> 16) % 100)
}

fn tiles(name: &str) -> Json {
    let map = |count: usize, size: u32, states: String, finds: Vec<Json>| {
        object! {"kind" => "tiles", "count" => count, "size" => size, "states" => states, "finds" => finds}
    };
    match name {
        "goldbach" => {
            let wrong: Vec<u64> = (9..6_009).filter(|n| breaks_other_guess(*n)).collect();
            let found = |(n, by): (&u64, Bird)| {
                let text = format!("{} is not a prime plus twice a square.", grouped(*n));
                object! {"tile" => (n - 9) / 20, "text" => text, "by" => by}
            };
            let state = |(tile, roll): (u64, u32)| match roll {
                _ if wrong.iter().any(|n| (n - 9) / 20 == tile) => 'f',
                0..=12 => 'y',
                _ => 'd',
            };
            let states = (0..300).zip(rolls()).map(state).collect();
            map(
                300,
                10,
                states,
                wrong.iter().zip([ME, CURLEW]).map(found).collect(),
            )
        }
        "fractions" | "hostile" => {
            let (count, done) = if name == "fractions" {
                (640, 292)
            } else {
                (9, 1)
            };
            let state = |(tile, roll): (i32, u32)| match (tile - done, roll) {
                (..-18, 86..=96) => 'y',
                (-59..-18, 97..) => '.',
                (..-18, _) | (..34, 0..=34) => 'd',
                (..34, 35..=61) => 'w',
                (..34, 62..=67) => 'm',
                _ => '.',
            };
            let mut states: Vec<char> = (0..).zip(rolls()).take(count).map(state).collect();
            // As many are checked as the progress says.
            let checked = states.iter().filter(|state| "dy".contains(**state)).count();
            let extra = checked.saturating_sub(usize::try_from(done).expect("a small number"));
            for state in states
                .iter_mut()
                .rev()
                .filter(|state| **state == 'd')
                .take(extra)
            {
                *state = 'w';
            }
            map(count, 1_000, states.into_iter().collect(), Vec::new())
        }
        _ => map(480, 500, ".".repeat(480), Vec::new()),
    }
}

fn steps(problem: &Json) -> Vec<Json> {
    let end = number(problem, "closes_at");
    let step =
        |name: &str, from: u64, to: u64| object! {"name" => name, "from" => from, "to" => to};
    let middle = match text(problem, "play") {
        "sweep" => {
            let start = end - 6 * HOUR;
            return vec![
                step("Asking for patches", start - 6 * HOUR, start),
                step("Checking", start, end),
                step("Late results", end, end + 2 * HOUR),
            ];
        }
        "field" => "The draw is made",
        _ => "Witnesses confirm the list",
    };
    vec![
        step("Answers go in sealed", end - DAY, end),
        step(middle, end, end + HOUR),
        step("Everyone opens", end + HOUR, end + 5 * HOUR),
    ]
}

fn rules(play: &str) -> Vec<&'static str> {
    match play {
        "sweep" => vec![
            "Ask for as many patches as you like before a round opens.",
            "If too many are asked for, seats share them out evenly, one patch at a time.",
            "Every checked number pays the same, whoever checks it and however fast.",
            "Send a patch late and it goes back to the others. Nothing is taken from you.",
        ],
        "relay" => vec![
            "Send your best answer sealed. Nobody sees it, the host included, until the round closes.",
            "Then all answers open together, and the best one moves the record.",
            "Pay is for how far the record moves. The next round starts from that answer, in the open.",
            "Sending first earns nothing extra.",
        ],
        "duel" => vec![
            "The claim stands until somebody settles it.",
            "Send one case that breaks it. It is checked here on your computer.",
            "The first round with a valid answer wins. Two valid answers in one round share.",
        ],
        _ => vec![
            "Everyone's program gets the same 200,000 steps.",
            "The parcels are drawn after all programs are sealed.",
            "Every program is published after the round, so you can learn from the best one.",
            "We can check the answer. We can't check what help someone had.",
        ],
    }
}

fn row(who: Bird, units: u64, paid: u64, best: Option<u64>) -> Json {
    object! {"who" => who, "units" => units, "paid" => paid, "best" => best}
}

/// Rounds that are over or under way, up to the one with this number.
fn rounds(last: u64, count: u64, one: impl Fn(u64) -> Json) -> Vec<Json> {
    (last.saturating_sub(count)..last).map(one).collect()
}

impl Scene {
    pub fn games(&self) -> Vec<Json> {
        let now = now();
        let one = |name: &str, title: &str, play: &str, family: &str, host: Bird, own: Json| {
            let usual = object! {
                "ref" => name, "title" => title, "play" => play, "family" => family, "host" => host,
                "state" => "open", "opens" => now - 9 * DAY, "unit" => "units", "record" => Json::Null,
                "target" => Json::Null, "measure" => Json::Null, "joined" => self.joined.iter().any(|joined| joined == name),
                "watch" => ASKED.contains(&name).then(|| self.timed.iter().any(|timed| timed == name)),
            };
            with(usual, own)
        };
        let progress = |done: u32, total: u32| object! {"done" => done, "total" => total};
        let mut made = vec![
            one(
                "fractions",
                "Fractions all the way to ten million",
                "sweep",
                "erdos-straus",
                HERON,
                object! {
                    "round" => 7, "rounds" => 40, "closes_at" => now + 3 * HOUR + 700,
                    "pay_text" => "1 unit for every number checked", "pot_left" => 348_000,
                    "progress" => progress(292, 640), "people" => 38, "cause" => "Open mathematics",
                    "piece" => "number",
                },
            ),
            one(
                "tests",
                "Fewer tests, same safety",
                "relay",
                "covering-array",
                CURLEW,
                object! {
                    "round" => 6, "rounds" => 14, "closes_at" => now + 19 * HOUR,
                    "pay_text" => "1,000 units for each test saved", "pot_left" => 2_000, "progress" => progress(7, 9),
                    "record" => 7, "target" => 9, "measure" => "tests saved", "people" => 12, "cause" => "Safer devices",
                },
            ),
            one(
                "ruler",
                "Is there a shorter ruler?",
                "duel",
                "golomb",
                OWL,
                object! {
                    "round" => 11, "rounds" => 60, "closes_at" => now + 5 * HOUR,
                    "pay_text" => "3,000 units to whoever settles it first", "pot_left" => 3_000,
                    "progress" => progress(0, 1), "people" => 41, "cause" => "Open mathematics",
                },
            ),
            one(
                "vans",
                "Pack the vans",
                "field",
                "packing",
                TERN,
                object! {
                    "round" => 11, "rounds" => 12, "closes_at" => now + 2 * DAY + 4 * HOUR,
                    "pay_text" => "nothing, only standing", "pot_left" => 0, "progress" => progress(11, 12),
                    "people" => 26, "record" => 8_412, "cause" => "Fewer empty miles", "late" => self.state == "clock",
                },
            ),
            one(
                "goldbach",
                "Goldbach's other guess",
                "sweep",
                "stern",
                WREN,
                object! {
                    "state" => "done", "round" => 12, "rounds" => 12, "closes_at" => now - 2 * DAY,
                    "pay_text" => "1 unit for every number checked", "pot_left" => 0, "progress" => progress(300, 300),
                    "people" => 19, "cause" => "Open mathematics",
                },
            ),
            one(
                "order",
                "Does the order ever matter?",
                "duel",
                "equations",
                ANA,
                object! {
                    "state" => "done", "round" => 2, "rounds" => 20, "closes_at" => now - 4 * DAY,
                    "pay_text" => "500 units to whoever settles it first", "pot_left" => 0, "progress" => progress(1, 1),
                    "people" => 8, "cause" => "Teaching",
                },
            ),
            one(
                "pulse",
                "A quieter radar pulse",
                "relay",
                "low-echo",
                TEAL,
                object! {
                    "state" => "stopped", "round" => 4, "rounds" => 10, "closes_at" => now - DAY,
                    "pay_text" => "50 units for each step quieter", "pot_left" => 1_100, "progress" => progress(18, 40),
                    "record" => 18, "target" => 40, "measure" => "steps quieter", "people" => 9, "cause" => "Clearer signals",
                },
            ),
            one(
                "even",
                "Every even number is two primes",
                "sweep",
                "goldbach",
                SAM,
                object! {
                    "state" => "soon", "opens" => now + 20 * HOUR, "round" => -1, "rounds" => 30,
                    "closes_at" => now + 20 * HOUR, "pay_text" => "2 units for every number checked",
                    "pot_left" => 120_000, "progress" => progress(0, 480), "people" => 5, "cause" => "Open mathematics",
                },
            ),
        ];
        if self.state == "hostile" {
            let own = object! {
                "title" => hostile(), "host" => hostile_bird(3, 9_999), "round" => 0, "rounds" => 3,
                "closes_at" => now + HOUR, "pay_text" => hostile(), "pot_left" => 10, "progress" => progress(1, 9),
                "people" => 1, "cause" => hostile(),
            };
            made.insert(0, one("hostile", "", "sweep", "stern", TEAL, own));
        }
        let next = |game: Json| {
            let more = number(&game, "round") + 1 < number(&game, "rounds");
            let next = match text(&game, "state") {
                "soon" => Some(number(&game, "opens")),
                "open" if more => Some(number(&game, "closes_at")),
                _ => None,
            };
            with(game, object! {"next_round" => next})
        };
        self.posted
            .iter()
            .cloned()
            .chain(made.into_iter().map(next))
            .collect()
    }

    /// One problem with everything about it. The board shows this person's neighbours, or everybody.
    pub fn game(&self, name: &str, everybody: bool) -> Option<Json> {
        let found = self
            .games()
            .into_iter()
            .find(|game| text(game, "ref") == name)?;
        let more = match text(&found, "play") {
            "sweep" => sweep(name, &found),
            "relay" => relay(name, &found),
            "duel" => duel(name),
            _ => field(&found),
        };
        let witnesses = match text(&found, "play") {
            "sweep" => Vec::new(),
            _ if ASKED.contains(&name) => vec![CURLEW, OWL, ME],
            _ => vec![CURLEW, OWL, FISHER],
        };
        // On one page the person is new and had no luck with the lot, on another one a place is within reach.
        let sweep = text(&found, "play") == "sweep";
        let place = object! {
            "kind" => if name == "vans" || sweep { "new" } else { "own" }, "places" => if sweep { 4 } else { 256 },
            "patches" => sweep.then_some(1), "resting" => false, "counts" => true,
        };
        let own = object! {
            "place" => place, "no_room" => (name == "vans").then(|| object! {"round" => 2, "again" => self.state != "clock"}),
            "readable" => true, "waiting" => name == "even",
            "stranger" => self.timed.iter().any(|timed| timed == name),
            "mine" => (name == "vans").then(|| object! {"score" => 8_412, "by_hand" => true}), "witnesses" => witnesses, "rules" => rules(text(&found, "play")), "steps" => steps(&found), "faults" => Vec::<Json>::new(),
            "rounds" => Vec::<Json>::new(), "board" => Vec::<Json>::new(), "about" => "",
            "source" => format!("game {name} · family {} · 0e57c1", text(&found, "family")),
            "clock" => object! {
                "opens" => number(&found, "opens"), "ask" => HOUR, "work" => 6 * HOUR, "open" => 2 * HOUR,
                "rounds" => number(&found, "rounds"),
            },
        };
        let mut game = with(with(found, own), more);
        if name == "hostile" {
            let own =
                object! {"about" => hostile(), "rules" => vec![hostile()], "source" => hostile()};
            game = with(game, own);
        }
        if everybody {
            return Some(game);
        }
        let board = game
            .get("board")
            .and_then(Json::as_array)
            .unwrap_or_default();
        let is_me =
            |row: &Json| row.get("who").and_then(|who| who.get("me")) == Some(&Json::Bool(true));
        let me = board.iter().position(is_me).unwrap_or(0);
        let near = board.iter().skip(me.saturating_sub(2)).take(me.min(2) + 3);
        let near = object! {"board" => near.cloned().collect::<Vec<_>>()};
        Some(with(game, near))
    }

    /// Keep time for a stranger's game, or stop.
    pub fn keep_time(&mut self, name: &str, body: &Json) -> Result<Json, Refuse> {
        let yes = body.get("yes").and_then(Json::as_bool);
        let yes = yes.ok_or_else(|| refuse("We could not read that.", None, "shape", 400))?;
        if !ASKED.contains(&name) {
            let say = "The host did not ask this computer to keep time.";
            return Err(refuse(say, None, "not-asked", 409));
        }
        self.timed.retain(|timed| timed != name);
        if !yes {
            return Ok(done("Your computer no longer keeps time for this one."));
        }
        self.timed.push(name.to_owned());
        Ok(done(
            "Thank you. Your computer now notes what arrives in time, and nothing else.",
        ))
    }

    pub fn post_problem(&mut self, body: &Json) -> Result<Json, Refuse> {
        let unreadable = || refuse("We could not read that.", None, "shape", 400);
        let draft = body.get("draft").ok_or_else(unreadable)?;
        let now = now();
        let work = number(draft, "work");
        if body.get("look").is_some_and(Json::is_truthy) {
            // Every kind is cut like this here: a thousand numbers in a patch, ten thousand patches at most.
            let count = number(draft, "count").clamp(1, 10_000);
            let (rounds, sweep) = (number(draft, "rounds"), text(draft, "play") == "sweep");
            let most = if sweep {
                let given = count.min(number(draft, "budget").saturating_mul(rounds));
                given
                    .saturating_mul(1_000)
                    .saturating_mul(number(draft, "rate"))
            } else {
                number(draft, "pot")
            };
            return Ok(object! {
                "most" => most, "size" => if sweep { 1_000 } else { 1 }, "count" => if sweep { count } else { 1 },
                "opens" => now + HOUR, "ends" => now + HOUR + work.saturating_mul(rounds + 1),
                "witnesses" => if sweep { Vec::new() } else { vec![HERON, ANA, SAM] },
            });
        }
        let own = object! {
            "ref" => "mine", "title" => text(draft, "title"), "play" => text(draft, "play"),
            "family" => text(draft, "family"), "host" => ME, "joined" => false, "state" => "soon",
            "opens" => now + HOUR, "people" => 0, "round" => -1,
            "progress" => object! {"done" => 0, "total" => number(draft, "count").max(1)},
        };
        let like = self.games().swap_remove(0);
        self.posted.push(with(like, own));
        Ok(object! {"ref" => "mine"})
    }
}

fn sweep(name: &str, game: &Json) -> Json {
    let map = tiles(name);
    let (size, round) = (number(&map, "size"), number(game, "round"));
    let progress = game.get("progress").cloned().unwrap_or(Json::Null);
    let about = match name {
        "fractions" => {
            "In 1948 two mathematicians guessed that 4 divided by any whole number above 1 is three unit fractions \
             added together. For example 4/5 = 1/2 + 1/4 + 1/20. Every patch here is 1,000 numbers. One number with no \
             answer would break the guess."
        }
        "goldbach" => {
            "In 1752 Christian Goldbach guessed that every odd number that isn't prime is a prime plus twice a square, \
             like 9 = 7 + 2 x 1. It held for number after number. Every patch here is 10 numbers."
        }
        "even" => {
            "Is every even number above 2 the sum of two primes? Nobody knows. Each patch is 500 numbers."
        }
        _ => "",
    };
    let mine = text(&map, "states").matches('y').count() as u64 + u64::from(name == "goldbach");
    let mut board = vec![
        (HERON, 61),
        (FISHER, 48),
        (WREN, 41),
        (ANA, 38),
        (CURLEW, 31),
        (ME, mine),
        (SAM, 22),
        (OWL, 17),
        (TERN, 9),
        (TEAL, 3),
    ];
    board.sort_by_key(|(_, patches)| std::cmp::Reverse(*patches));
    if number(&progress, "done") == 0 {
        board.clear();
    }
    let board = board
        .into_iter()
        .map(|(who, patches)| row(who, patches * size, patches * size, None));
    let closes = number(game, "closes_at");
    let past = rounds(round, 4, |n| {
        object! {
            "n" => n, "state" => "done", "close" => closes - (round - n) * 6 * HOUR, "by" => Json::Null,
            "best" => Json::Null, "units" => 42 * size, "paid" => 42 * size,
            "note" => format!("{} of 42 patches came back", 42 - n % 3), "sharing" => 8,
        }
    });
    let pay = object! {
        "rate" => if name == "even" { 2 } else { 1 }, "size" => size, "budget" => 60,
        "count" => number(&progress, "total"), "seconds" => if name == "even" { 150 } else { 1 },
    };
    object! {
        "pay" => pay, "map" => map, "about" => about, "board" => board.collect::<Vec<_>>(), "rounds" => past,
    }
}

fn relay(name: &str, game: &Json) -> Json {
    let tests = name == "tests";
    let now = now();
    let (closes, round) = (number(game, "closes_at"), number(game, "round"));
    // The round, the score it reached, and who got there.
    let moves = if tests {
        [(1, 3, WREN), (3, 5, FISHER), (5, 7, CURLEW)]
    } else {
        [(0, 6, SAM), (1, 11, HERON), (3, 18, WREN)]
    };
    let point = |(n, score, by): &(u64, u64, Bird)| {
        let text = tests.then(|| format!("{} tests", 24 - score));
        object! {"round" => *n, "score" => *score, "by" => *by, "at" => now - (6 - n) * DAY, "text" => text}
    };
    let (label, best, about) = if tests {
        let rows = (0..9).map(|n| (n / 3, n % 3));
        let cells = rows.flat_map(|(a, b)| [a, b, (a + b) % 3, (a + 2 * b) % 3]);
        let note = "A small one: 9 tests catch every pair of 4 settings with 3 positions each.";
        let grid = object! {
            "kind" => "grid", "rows" => 9, "cols" => 4, "cells" => cells.collect::<Vec<i32>>(), "note" => note,
        };
        let about = "A pump has 12 settings with 3 positions each. Trying every combination takes 531,441 tests. Most \
             faults show up when just two settings meet, so a short list that covers every pair is nearly as good. How \
             short can it be?";
        ("tests saved", grid, about)
    } else {
        let echoes = vec![5, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1];
        let note = "Echoes left after the pulse of length 13 that Barker found in 1953.";
        let bars = object! {"kind" => "bars", "bars" => echoes, "note" => note};
        let about = "Radar and sonar hear better when a pulse doesn't echo itself. Find a string of plus and minus \
             signs with the quietest echo.";
        ("steps quieter", bars, about)
    };
    let board = if tests {
        vec![
            row(CURLEW, 0, 2_000, Some(7)),
            row(FISHER, 0, 2_000, Some(5)),
            row(ME, 0, 0, Some(4)),
            row(WREN, 0, 3_000, Some(3)),
            row(SAM, 0, 0, Some(2)),
        ]
    } else {
        vec![
            row(WREN, 0, 350, Some(18)),
            row(HERON, 0, 250, Some(11)),
            row(ME, 0, 0, Some(9)),
            row(SAM, 0, 300, Some(6)),
        ]
    };
    let each = if tests { 1_000 } else { 50 };
    let past = rounds(round, 5, |n| {
        let at = moves.iter().position(|(moved, ..)| *moved == n);
        let before = |at: usize| at.checked_sub(1).map_or(0, |at| moves[at].1);
        let note = at.is_none().then_some("Nobody beat the record");
        object! {
            "n" => n, "state" => "done", "close" => closes - (round - n) * DAY, "by" => at.map(|at| moves[at].2),
            "best" => at.map(|at| moves[at].1), "units" => 0,
            "paid" => at.map_or(0, |at| (moves[at].1 - before(at)) * each), "note" => note,
            "sharing" => u32::from(at.is_some()),
        }
    });
    let fault = object! {
        "who" => TEAL, "say" => "left a sealed answer out of round 4", "round" => 3, "at" => now - DAY,
        "ref" => "7c1e".repeat(8),
    };
    let target = number(game, "target");
    object! {
        "pay" => object! {"pot" => if tests { 9_000 } else { 2_000 }, "start" => 0, "target" => target},
        "map" => object! {
            "kind" => "record", "start" => 0, "target" => target, "label" => label, "best" => best,
            "points" => moves.iter().map(point).collect::<Vec<_>>(),
        },
        "about" => about, "board" => board, "rounds" => past,
        "faults" => if tests { Vec::new() } else { vec![fault] },
    }
}

fn duel(name: &str) -> Json {
    if name == "ruler" {
        return object! {
            "pay" => object! {"pot" => 3_000, "start" => 0, "target" => 1},
            "map" => object! {
                "kind" => "sides", "tries" => 41, "proof" => Json::Null, "counter" => Json::Null,
                "claim" => "Any ruler with 11 marks and all gaps different is at least 72 long.",
            },
            "about" => "Rulers like this place radio telescopes, so that every pair of dishes measures something new. \
                 The best one known has 11 marks and is 72 long. Is there a shorter one?",
        };
    }
    let table = object! {
        "kind" => "grid", "rows" => 2, "cols" => 2, "cells" => vec![0, 0, 1, 1], "names" => vec!["a", "b"],
        "note" => "Read a • b as: row a, column b.",
    };
    let counter = object! {
        "by" => SAM, "at" => now() - 4 * DAY, "picture" => table,
        "text" => "Let a • b always be a. Then brackets never matter, but a • b is a and b • a is b.",
    };
    object! {
        "pay" => object! {"pot" => 500, "start" => 0, "target" => 1},
        "map" => object! {
            "kind" => "sides", "tries" => 3, "proof" => Json::Null, "counter" => counter,
            "claim" => "If a\u{a0}•\u{a0}(b\u{a0}•\u{a0}c) always equals (a\u{a0}•\u{a0}b)\u{a0}•\u{a0}c, then a\u{a0}•\u{a0}b always \
                 equals b\u{a0}•\u{a0}a.",
        },
        "about" => "A classroom question. Many people feel that if brackets don't matter, order can't matter either.",
    }
}

fn field(game: &Json) -> Json {
    let board = [
        (CURLEW, 8_790),
        (HERON, 8_655),
        (OWL, 8_512),
        (ME, 8_412),
        (WREN, 8_371),
        (SAM, 8_102),
        (ANA, 7_544),
    ];
    let closes = number(game, "closes_at");
    let past = rounds(number(game, "round"), 3, |n| {
        let own = match n {
            9 => {
                object! {"note" => "No draw was made, so this round didn't count. Its programs play again"}
            }
            // Two programs were equally good.
            10 => object! {"by" => CURLEW, "best" => 8_790, "sharing" => 2},
            _ => object! {"by" => HERON, "best" => 8_655, "sharing" => 1},
        };
        let usual = object! {
            "n" => n, "state" => "done", "close" => closes - (11 - n) * 2 * DAY, "by" => Json::Null,
            "best" => Json::Null, "units" => 0, "paid" => 0, "note" => Json::Null, "sharing" => 0,
        };
        with(usual, own)
    });
    object! {
        "pay" => object! {"pot" => 0, "start" => 0, "target" => 10_000},
        "about" => "Parcels arrive one at a time. Your program picks the van. Fuller vans mean fewer trips.",
        "map" => object! {
            "kind" => "field", "budget" => 200_000, "starter" => STARTER, "note" => Json::Null,
            "replay" => object! {"kind" => "text", "text" => BEST},
        },
        "board" => board.map(|(who, best)| row(who, 0, 0, Some(best))).to_vec(), "rounds" => past,
    }
}

/// Try an answer here. Nothing is sent.
pub fn practice(name: &str, body: &Json) -> Json {
    let told = |ok: bool, score: Option<u64>, say: String, picture: Option<Json>| {
        object! {"ok" => ok, "score" => score, "say" => say, "picture" => picture}
    };
    if let Some(source) = body.get("source").and_then(Json::as_str) {
        if !source.contains("def place(") {
            let say = "Line 1: we need a function called place.";
            return told(false, None, say.to_owned(), None);
        }
        let used = packed(source.contains("sorted") || source.contains("best"));
        let full = PARCELS.iter().sum::<u64>() * 10_000 / (VAN * used.len() as u64);
        let say = format!(
            "{} vans, {}.{:02}% full. It used 3,412 of 200,000 steps.",
            used.len(),
            full / 100,
            full % 100
        );
        return told(true, Some(full), say, Some(vans(used)));
    }
    if name != "ruler" {
        let say = "This would be a valid answer. The record is 7, so it would not move it.";
        return told(true, Some(6), say.to_owned(), None);
    }
    let marks = body
        .get("answer")
        .and_then(Json::as_array)
        .unwrap_or_default();
    let marks: Option<Vec<u64>> = marks.iter().map(Json::as_u64).collect();
    let rising =
        |marks: &Vec<u64>| !marks.is_empty() && marks.windows(2).all(|two| two[0] < two[1]);
    let Some(marks) = marks.filter(rising) else {
        let say = "We need a list of different whole numbers, smallest first.";
        return told(false, None, say.to_owned(), None);
    };
    let length = marks[marks.len() - 1];
    let picture = object! {"kind" => "path", "marks" => marks.clone(), "length" => length.max(72)};
    if marks.len() != 11 {
        let say = format!("That has {} marks. The claim is about 11.", marks.len());
        return told(false, None, say, Some(picture));
    }
    if !gaps_differ(&marks) {
        return told(
            false,
            None,
            "Two gaps are the same.".to_owned(),
            Some(picture),
        );
    }
    let breaks = length < 72;
    let say = format!(
        "All gaps differ, and it is {length} long. To break the claim it must be under 72."
    );
    told(breaks, Some(u64::from(breaks)), say, Some(picture))
}

/// What the form for a new problem offers.
pub fn families() -> Vec<Json> {
    let field = |key: &str,
                 label: &str,
                 kind: &str,
                 range: Option<(u64, u64)>,
                 help: Option<&str>| {
        let least = range.map(|(least, _)| least);
        object! {
            "key" => key, "label" => label, "kind" => kind, "min" => least, "max" => range.map(|(_, most)| most),
            "help" => help,
        }
    };
    vec![
        object! {
            "name" => "erdos-straus", "title" => "Three fractions that make 4/n", "piece" => "number",
            "about" => "Checks a stretch of numbers. Every number needs three unit fractions.",
            "plays" => vec!["sweep", "order"], "example" => object! {"start" => 2}, "cause" => "Open mathematics",
            "cut" => object! {"size" => 1_000, "count" => 10_000},
            "fields" => vec![field("start", "First number", "int", Some((2, 1_000_000_000_000)),
                Some("1,000 numbers take an ordinary computer about 2 seconds."))],
        },
        object! {
            "name" => "covering-array", "title" => "Short test lists",
            "about" => "A list of tests in which every pair of settings meets at least once.",
            "plays" => vec!["relay", "order"], "example" => object! {"settings" => 12, "positions" => 3},
            "cause" => "Safer devices", "measure" => "tests saved",
            "fields" => vec![
                field("settings", "Settings", "int", Some((2, 40)), None),
                field("positions", "Positions of each setting", "int", Some((2, 6)), None),
            ],
        },
        object! {
            "name" => "golomb", "title" => "Rulers with different gaps", "about" => "Marks on a ruler, no gap twice.",
            "plays" => vec!["relay", "duel", "order"], "example" => object! {"marks" => 11, "shorter_than" => 72},
        },
        object! {
            "name" => "sat", "title" => "Any yes-or-no puzzle",
            "about" => "A list of conditions. One assignment that meets them all breaks the claim that none exists.",
            "plays" => vec!["duel", "order"], "example" => object! {"cnf" => "p cnf 3 3\n1 2 0\n-1 3 0\n-2 -3 0\n"},
            "fields" => vec![field("cnf", "Conditions", "long", None, Some("In the DIMACS format that solvers read."))],
        },
        object! {
            "name" => "pocket", "title" => "Your own checker",
            "about" => "You write a tiny program that checks answers.",
            "plays" => vec!["sweep", "relay", "duel", "order"],
            "example" => object! {"check" => "def main(answer):\n    return answer * answer == 144\n"},
            "fields" => vec![
                field("check", "The check", "long", None,
                    Some("It can count and compare. It cannot open files or use the internet.")),
                with(field("find", "A search, if you have one", "long", None, None), object! {"optional" => true}),
            ],
        },
        // The same family once more, for the one play that needs other settings.
        object! {
            "name" => "pocket", "title" => "Your own contest between programs",
            "about" => "You write a tiny program that checks answers.", "plays" => vec!["field"],
            "example" => object! {"starter" => STARTER},
            "fields" => vec![field("starter", "The program people start from", "long", None, None)],
        },
    ]
}
