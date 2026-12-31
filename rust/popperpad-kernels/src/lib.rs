//! Science problems with cheap exact checks, and searches a home computer can run.
//!
//! A family is one kind of problem. Its check is exact, its search is only ever a proposal: whoever receives an answer
//! runs the check again.
//!
//! Families about a record have the number to beat among their settings, and their score is how far an answer goes
//! beyond it. So the same family serves a record run (from 0 to a goal) and a duel about "nobody can do better" (any
//! score above 0 breaks the claim). An answer that only equals the number to beat is valid and scores 0.

mod codes;
mod colouring;
mod covering;
mod golomb;
mod labs;
mod magma;
mod matmul;
mod pocket;
pub mod proof;
pub mod puzzles;
mod quiet;
mod read;
pub mod records;
mod rng;
mod sat;
mod sorting;
mod starts;
mod straus;
pub mod templates;
#[cfg(test)]
mod testing;

use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{Play, Terms};
use popperpad_commons::value::{bad, Bounds, MAX_INT};
use popperpad_core::{object, Json, Result};

/// The most bytes one answer may have.
pub const MAX_ANSWER: usize = 256 * 1024;

/// Answers are lists in lists, and programs are trees. Every value takes at least one byte.
const BOUNDS: Bounds = Bounds {
    bytes: MAX_ANSWER,
    depth: 64,
    nodes: MAX_ANSWER,
};

/// What a family can be used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Game(Play),
    /// Help or barter between two people.
    Order,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub answer: Json,
    pub score: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    pub done: u64,
    /// 0 when nobody can say how long it takes. Such a search goes on until it is stopped.
    pub total: u64,
    /// The best answer so far. Repeating the same one is fine.
    pub best: Option<Found>,
    /// Nothing more to do.
    pub over: bool,
}

/// How a sweep is cut into pieces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    /// Checked units in every piece.
    pub size: u64,
    /// The most pieces there can be.
    pub count: u64,
}

/// A search that can stop after any step.
pub trait Search: Send {
    /// Do about `work` elementary steps (a few nanoseconds each) and report. How the work is cut into steps does not
    /// change what is found.
    fn step(&mut self, work: u64) -> Progress;
}

pub trait Family: Sync {
    /// `[a-z0-9-]{2,40}`, the `family` of game terms and orders.
    fn name(&self) -> &'static str;
    /// One plain sentence for people.
    fn title(&self) -> &'static str;
    /// Why anybody would want this solved, honestly: known, open, or practice.
    fn about(&self) -> &'static str;
    fn uses(&self) -> &'static [Use];
    /// Refuse settings that are wrong or would make a check slow.
    fn admit(&self, params: &Json) -> Result<()>;
    /// Sweep: checked units. Relay and field: a score where higher is better. Duel: at least 1 for a valid proof or
    /// counterexample. Order: the same as in the game the family is made for. An error for anything wrong. Bounded
    /// work on any input.
    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        seed: Option<&Bytes>,
    ) -> Result<u64>;
    /// `start` is a published answer to improve on.
    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>>;
    /// A small value for drawing: `{"kind": "grid" | "bars" | "graph" | "path" | "text", ...}`.
    fn picture(&self, params: &Json, shard: Option<u64>, answer: &Json) -> Result<Json>;
    /// Small valid settings for tutorials and tests.
    fn example(&self) -> Json;
    /// Rough seconds on a home computer, for showing the wait.
    fn estimate(&self, params: &Json, shard: Option<u64>) -> u64;
    /// Sweep: how the work is cut. The terms of a game have to say the same.
    fn cut(&self, _params: &Json) -> Result<Cut> {
        bad("this kind of problem cannot be dealt out in pieces")
    }
    /// One unit of work in one word: "number", "table", "case".
    fn piece(&self) -> &'static str;
    /// What it is good for, in two or three words: "Safer devices".
    fn cause(&self) -> &'static str;
    /// What the score counts: "tests saved".
    fn measure(&self) -> &'static str;
    /// What a score means: "17 tests".
    fn words(&self, params: &Json, score: u64) -> String;
    /// What this job does, in one sentence for the owner of the computer.
    fn describe(&self, params: &Json, shard: Option<u64>) -> String;
    /// Whether these settings suit this kind of game, beyond [`Family::admit`].
    fn fits(&self, _play: Play, _params: &Json) -> Result<()> {
        Ok(())
    }
    /// The settings, for a form: `[{key, label, help, kind, min, max, choices}]`, where kind is `int`, `text`, `long`,
    /// `choice` or `json`.
    fn fields(&self) -> Json;
}

#[must_use]
pub fn all() -> &'static [&'static dyn Family] {
    &[
        &covering::Covering,
        &covering::Library,
        &straus::Straus,
        &golomb::Golomb,
        &matmul::Matmul,
        &labs::Labs,
        &starts::Starts,
        &codes::Codes,
        &magma::Magma,
        &sat::Sat,
        &sorting::Sorting,
        &colouring::Colouring,
        &pocket::Pocket,
        &proof::Proof,
    ]
}

#[must_use]
pub fn get(name: &str) -> Option<&'static dyn Family> {
    all().iter().copied().find(|family| family.name() == name)
}

/// The family of a game whose terms this program can check. A game with other terms pays nobody, so refuse to host or
/// join it.
pub fn admit(terms: &Terms) -> Result<&'static dyn Family> {
    let Some(family) = get(&terms.family) else {
        return bad("this version does not know that kind of problem");
    };
    if !family.uses().contains(&Use::Game(terms.play)) {
        return bad("this kind of problem is not made for this kind of game");
    }
    family.admit(&terms.params)?;
    family.fits(terms.play, &terms.params)?;
    if terms.dealt() {
        let cut = family.cut(&terms.params)?;
        if terms.size != cut.size || terms.count > cut.count {
            return bad("the pieces of this game are not the pieces of its problem");
        }
    }
    Ok(family)
}

/// The score of an answer in a game, for `rounds::World`.
pub fn score(
    terms: &Terms,
    shard: Option<u64>,
    answer: &[u8],
    seed: Option<&Bytes>,
) -> Result<u64> {
    let family = admit(terms)?;
    if shard.is_some() != terms.dealt() || shard.is_some_and(|shard| shard >= terms.count) {
        return bad("there is no such piece");
    }
    family.check(&terms.params, shard, &read_answer(answer)?, seed)
}

/// The bytes of an answer, as they are stored and sent: sorted keys, no spaces, a line feed at the end.
///
/// Unlike the lines of the commons, an answer may hold negative numbers: a way to multiply matrices over the integers
/// needs −1, and so does a program. Every number is within ±(2^53 − 1), so any language that reads JSON reads it
/// exactly. Use this and [`read_answer`] for answers, not the encoding of lines.
pub fn write_answer(answer: &Json) -> Result<Vec<u8>> {
    plain(answer)?;
    let mut text = popperpad_core::json::dumps(answer, popperpad_core::json::Layout::Canonical)?;
    text.push('\n');
    if text.len() > MAX_ANSWER {
        return bad("this answer is too long to send");
    }
    Ok(text.into_bytes())
}

/// Reads bytes only if they are the one encoding of an answer.
pub fn read_answer(raw: &[u8]) -> Result<Json> {
    if raw.is_empty() || raw.len() > MAX_ANSWER {
        return bad("an answer is empty or too long");
    }
    let answer = popperpad_core::json::loads_utf8(raw)?;
    if write_answer(&answer)? != raw {
        return bad("this answer is not written in the one exact form");
    }
    Ok(answer)
}

/// Whole numbers within ±MAX_INT, and at most as deep and as large as an answer can be.
fn plain(value: &Json) -> Result<()> {
    let (mut stack, mut seen) = (vec![(value, 0)], 0_usize);
    while let Some((node, level)) = stack.pop() {
        seen += 1;
        if level > BOUNDS.depth || seen > BOUNDS.nodes {
            return bad("an answer is too large or nested too deeply");
        }
        match node {
            Json::Float(_) => return bad("only whole numbers are allowed"),
            Json::Int(int) => {
                let most = popperpad_core::BigInt::from(MAX_INT);
                if *int > most || *int < -most {
                    return bad("a number is outside its range");
                }
            }
            Json::Array(items) => stack.extend(items.iter().map(|item| (item, level + 1))),
            Json::Object(map) => stack.extend(map.values().map(|item| (item, level + 1))),
            Json::Null | Json::Bool(_) | Json::Str(_) => {}
        }
    }
    Ok(())
}

pub use pocket::{listing, program};

/// A whole number in a form.
fn field(key: &str, label: &str, min: u64, max: u64, help: &str) -> Json {
    object! {"key" => key, "label" => label, "kind" => "int", "min" => min, "max" => max, "help" => help}
}

/// Something longer to write in a form: `long` for text, `json` for a list.
fn written(key: &str, label: &str, kind: &str, help: &str) -> Json {
    object! {"key" => key, "label" => label, "kind" => kind, "help" => help}
}

/// One of a few words in a form.
fn choice(key: &str, label: &str, choices: &[(&str, &str)]) -> Json {
    let choices: Vec<Json> = choices
        .iter()
        .map(|(value, label)| object! {"value" => *value, "label" => *label})
        .collect();
    object! {"key" => key, "label" => label, "kind" => "choice", "choices" => choices, "help" => Json::Null}
}

/// 1234567 as 1,234,567.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_has_one_encoding_and_may_be_negative() {
        let answer = object! {"b" => vec![-1_i64, 0, 1], "a" => "x"};
        let raw = write_answer(&answer).unwrap();
        assert_eq!(raw, b"{\"a\":\"x\",\"b\":[-1,0,1]}\n");
        assert_eq!(read_answer(&raw).unwrap(), answer);
        for other in [
            &b"{\"b\":[-1,0,1],\"a\":\"x\"}\n"[..],
            b"{\"a\":\"x\",\"b\":[-1,0,1]}",
            b"[1.0]\n",
            b"[-0]\n",
            b"[9007199254740992]\n",
            b" [1]\n",
        ] {
            assert!(
                read_answer(other).is_err(),
                "{}",
                String::from_utf8_lossy(other)
            );
        }
        assert!(read_answer(b"[-9007199254740991]\n").is_ok());
        let deep = "[".repeat(70) + &"]".repeat(70) + "\n";
        assert!(read_answer(deep.as_bytes()).is_err());
        let long = format!("[{}0]\n", "0,".repeat(MAX_ANSWER / 2));
        assert!(read_answer(long.as_bytes()).is_err());
    }
}
