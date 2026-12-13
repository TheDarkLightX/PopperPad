//! Exact selection over whole commands. A price row is [refute, prove].

use super::Mode;
use num_bigint::BigUint;
use serde::Serialize;
use std::cmp::Ordering;

pub const MAX_LIMIT: usize = 32;
pub type Prices = [Option<u128>; 2];

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Upgrade {
    pub budget_ms: u128,
    pub commands: usize,
    pub refutations: usize,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Selection {
    pub timeout_ms: u128,
    /// Decimal so counts survive consumers with bounded JSON numbers.
    pub tied_plans: String,
    pub picks: Vec<(usize, Mode)>,
    /// Smallest higher cap that changes the first two objectives.
    pub next_budget: Option<Upgrade>,
}

struct Cell {
    cost: u128,
    count: BigUint,
    first: Vec<(usize, Mode)>,
}

fn extend(cell: &mut Option<Cell>, prefix: &Cell, cost: u128, pick: (usize, Mode)) {
    // All witnesses in a cell have equal length. Comparing the sorted picks
    // implements refute < prove < skip without copying the skipped rows.
    if let Some(old) = cell {
        match cost.cmp(&old.cost) {
            Ordering::Greater => return,
            Ordering::Equal => {
                old.count += &prefix.count;
                let candidate = prefix.first.iter().chain([&pick]);
                if candidate.cmp(old.first.iter()).is_lt() {
                    old.first.clone_from(&prefix.first);
                    old.first.push(pick);
                }
                return;
            }
            Ordering::Less => {}
        }
    }
    let mut first = prefix.first.clone();
    first.push(pick);
    *cell = Some(Cell {
        cost,
        count: prefix.count.clone(),
        first,
    });
}

/// Maximize distinct hypotheses, then refutations, then minimize timeout.
/// Rows must be ordered by hypothesis ref. None excludes a command even at
/// higher budgets. Keep over-budget prefixes for the exact upgrade hint.
pub fn choose(
    rows: &[Prices],
    limit: usize,
    budget_ms: Option<u128>,
) -> Result<Selection, &'static str> {
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err("Choose a command limit from 1 to 32.");
    }
    let k = limit.min(rows.len());
    let mut chart: Vec<Vec<Option<Cell>>> =
        (0..=k).map(|n| (0..=n).map(|_| None).collect()).collect();
    chart[0][0] = Some(Cell {
        cost: 0,
        count: 1u8.into(),
        first: vec![],
    });

    for (index, prices) in rows.iter().enumerate() {
        if prices.contains(&Some(0)) {
            return Err("Command timeouts must be positive.");
        }
        if prices == &[None, None] {
            continue;
        }
        // Descending coverage keeps every source in the previous layer.
        // Untouched targets already represent skipping this hypothesis.
        for used in (1..=k.min(index + 1)).rev() {
            let (earlier, later) = chart.split_at_mut(used);
            for (refutations, source) in earlier[used - 1].iter().enumerate() {
                let Some(prefix) = source else { continue };
                for (mode, price) in [Mode::Refute, Mode::Prove].into_iter().zip(prices) {
                    let Some(ms) = price else { continue };
                    let cost = prefix
                        .cost
                        .checked_add(*ms)
                        .ok_or("Timeout sum overflow.")?;
                    let target = refutations + usize::from(mode == Mode::Refute);
                    extend(&mut later[0][target], prefix, cost, (index, mode));
                }
            }
        }
    }

    // Visit cells best first. Before the first affordable cell every cell
    // improves on it. Equal upgrade prices retain the best such objective.
    let mut next_budget: Option<Upgrade> = None;
    for (commands, row) in chart.into_iter().enumerate().rev() {
        for (refutations, cell) in row.into_iter().enumerate().rev() {
            let Some(cell) = cell else { continue };
            if cell.cost <= budget_ms.unwrap_or(u128::MAX) {
                return Ok(Selection {
                    timeout_ms: cell.cost,
                    tied_plans: cell.count.to_string(),
                    picks: cell.first,
                    next_budget,
                });
            }
            if next_budget
                .as_ref()
                .map_or(true, |u| cell.cost < u.budget_ms)
            {
                next_budget = Some(Upgrade {
                    budget_ms: cell.cost,
                    commands,
                    refutations,
                });
            }
        }
    }
    unreachable!("the empty plan is always feasible")
}
