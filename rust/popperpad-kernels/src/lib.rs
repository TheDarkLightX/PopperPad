//! Science problems with cheap exact checks, and searches a home computer can run.
//!
//! A family is one kind of problem. Its check is exact, its search is only ever a proposal: whoever receives an answer
//! runs the check again.

use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{Play, Terms};
use popperpad_core::{Json, Result};

/// The most bytes one answer may have.
pub const MAX_ANSWER: usize = 256 * 1024;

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
    pub total: u64,
    /// The best answer so far. Repeating the same one is fine.
    pub best: Option<Found>,
    /// Nothing more to do.
    pub over: bool,
}

/// A search that can stop after any step.
pub trait Search: Send {
    /// Do about `work` elementary steps (a few nanoseconds each) and report.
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
    /// Sweep and order: checked units. Relay and field: a score where higher is better. Duel: 1 for a valid proof or
    /// counterexample. An error for anything wrong. Bounded work on any input.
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
}

#[must_use]
pub fn all() -> &'static [&'static dyn Family] {
    &[]
}

#[must_use]
pub fn get(name: &str) -> Option<&'static dyn Family> {
    all().iter().copied().find(|family| family.name() == name)
}

/// The score of an answer in a game, for `rounds::World`.
pub fn score(
    _terms: &Terms,
    _shard: Option<u64>,
    _answer: &[u8],
    _seed: Option<&Bytes>,
) -> Result<u64> {
    popperpad_commons::value::bad("no such problem")
}
