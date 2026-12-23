//! One verdict from the results of a hypothesis's recipes.

use crate::refs::closed_text;

pub use crate::refs::{RunMode as RunIntent, Verdict as AggregateVerdict};

closed_text!(Category { Pass = "pass", Fail = "fail", Inconclusive = "inconclusive" });

#[must_use]
pub fn recipe_applies(verdict_on_pass: &str, intent: RunIntent) -> bool {
    match intent {
        RunIntent::Prove => verdict_on_pass == "support",
        RunIntent::Refute => verdict_on_pass == "refute",
    }
}

/// A proof needs every recipe to hold, while one counterexample is enough to refute.
#[must_use]
pub fn decide_check_summary(intent: RunIntent, categories: &[Category]) -> AggregateVerdict {
    let any = |category| categories.contains(&category);
    match intent {
        _ if categories.is_empty() => AggregateVerdict::Inconclusive,
        RunIntent::Refute if any(Category::Pass) => AggregateVerdict::Pass,
        RunIntent::Refute if any(Category::Inconclusive) => AggregateVerdict::Inconclusive,
        RunIntent::Refute => AggregateVerdict::Fail,
        RunIntent::Prove if any(Category::Fail) => AggregateVerdict::Fail,
        RunIntent::Prove if any(Category::Pass) => AggregateVerdict::Pass,
        RunIntent::Prove => AggregateVerdict::Inconclusive,
    }
}
