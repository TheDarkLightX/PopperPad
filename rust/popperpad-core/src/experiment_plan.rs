//! Choose the next checks to run so that the falsification plan stays good in every world.
//!
//! A *world* fixes which pending hypotheses hold. A check is one accepted recipe of one hypothesis. Checks are treated
//! as sound but incomplete: a passing check is evidence that settles its hypothesis, a failing one settles nothing. So
//! in a world where the hypothesis holds, its support checks pass and its refute checks fail; where it does not hold,
//! the reverse. Running a check costs its integer cost. Stopping costs `pending_cost` for every hypothesis still
//! unsettled.
//!
//! Every answer holds over all worlds at once:
//! - `first_check` is the check whose worst-case regret, the extra cost over that world's best plan, is least, and
//!   `first_check_regret` is that regret.
//! - `run_now` is the zero-regret prefix of [`crate::robust_prefix`]: checks that keep an optimal plan in every world.
//! - `within_budget` commits further while each world's extra cost stays within `regret_budget`.
//!
//! A failing check settles nothing here, so a check is wasted in every world where it fails. `run_now` is therefore
//! empty; the regret-bounded answers are the useful ones. Outcomes are never assumed independent or probable. Nothing
//! is run or recorded.
//!
//! The answers do not need the chart of [`experiment_chart`] to be solved. In every world, the extra cost of having
//! run a set of checks is their total cost, less, for each hypothesis a check settled there, the smaller of
//! `pending_cost` and its cheapest check with that verdict. The order of the runs does not matter.
//! [`plan_from_chart`] still solves the whole chart, and the recorded cases hold both to the same answers.

use crate::error::Error;
use crate::graph::{require_strings, PassVerdict};
use crate::result::Reject;
use crate::robust_prefix::{regret, within_budget, zero_regret, PlanChart, Step};
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use std::cmp::Reverse;
use std::collections::BTreeSet;

pub const MAX_HYPOTHESES: usize = 6;
pub const MAX_CHECKS: usize = 8;
const MAX_COST: u64 = 1_000_000;
const MAX_REGRET_BUDGET: u64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CandidateCheck {
    hypothesis_ref: String,
    recipe_ref: String,
    verdict_on_pass: PassVerdict,
    cost: u64,
}

impl CandidateCheck {
    pub fn new(
        hypothesis_ref: &str,
        recipe_ref: &str,
        verdict_on_pass: &str,
        cost: &BigInt,
    ) -> Result<Self, Error> {
        require_strings(&[
            ("hypothesis_ref", hypothesis_ref),
            ("recipe_ref", recipe_ref),
        ])?;
        Ok(Self {
            hypothesis_ref: hypothesis_ref.to_owned(),
            recipe_ref: recipe_ref.to_owned(),
            verdict_on_pass: PassVerdict::from_text(verdict_on_pass)?,
            cost: within(cost, 1, MAX_COST)
                .ok_or_else(|| Error::value("check cost must be an integer in 1..1000000"))?,
        })
    }

    #[must_use]
    pub fn hypothesis_ref(&self) -> &str {
        &self.hypothesis_ref
    }

    #[must_use]
    pub fn recipe_ref(&self) -> &str {
        &self.recipe_ref
    }

    #[must_use]
    pub const fn verdict_on_pass(&self) -> PassVerdict {
        self.verdict_on_pass
    }

    #[must_use]
    pub const fn cost(&self) -> u64 {
        self.cost
    }
}

fn within(value: &BigInt, least: u64, most: u64) -> Option<u64> {
    value
        .to_u64()
        .filter(|value| (least..=most).contains(value))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentRequest {
    pub hypotheses: Vec<String>,
    pub checks: Vec<CandidateCheck>,
    pub pending_cost: BigInt,
    pub regret_budget: BigInt,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentPlan {
    pub worlds: usize,
    pub run_now: Vec<CandidateCheck>,
    pub tied_prefixes: u64,
    pub one_plan_optimal_in_every_world: bool,
    pub common_plan: Option<Vec<CandidateCheck>>,
    pub within_budget: Vec<CandidateCheck>,
    pub within_budget_regret: Vec<u64>,
    pub first_check: Option<CandidateCheck>,
    pub first_check_regret: Option<u64>,
}

/// The numbers of a request that is within its limits.
struct Admitted {
    /// Side `2h` is hypothesis `h`'s support checks and side `2h + 1` its refute checks.
    sides: Vec<usize>,
    hypotheses: usize,
    pending: u64,
    budget: u64,
}

fn admit(request: &ExperimentRequest) -> Result<Admitted, Reject> {
    let ExperimentRequest {
        hypotheses, checks, ..
    } = request;
    if !is_small_set(hypotheses, MAX_HYPOTHESES) {
        return Err(
            Reject::new("EXPERIMENT_HYPOTHESES_OUT_OF_BOUNDS").with("limit", MAX_HYPOTHESES)
        );
    }
    if !is_small_set(checks, MAX_CHECKS) {
        return Err(Reject::new("EXPERIMENT_CHECKS_OUT_OF_BOUNDS").with("limit", MAX_CHECKS));
    }
    let side = |check: &CandidateCheck| {
        let hypothesis = hypotheses
            .iter()
            .position(|reference| *reference == check.hypothesis_ref)?;
        Some(2 * hypothesis + usize::from(check.verdict_on_pass == PassVerdict::Refute))
    };
    let sides = checks
        .iter()
        .map(side)
        .collect::<Option<_>>()
        .ok_or_else(|| Reject::new("EXPERIMENT_CHECK_FOR_UNKNOWN_HYPOTHESIS"))?;
    let pending = within(&request.pending_cost, 1, MAX_COST)
        .ok_or_else(|| Reject::new("EXPERIMENT_PENDING_COST_OUT_OF_BOUNDS"))?;
    let budget = within(&request.regret_budget, 0, MAX_REGRET_BUDGET)
        .ok_or_else(|| Reject::new("EXPERIMENT_REGRET_BUDGET_OUT_OF_BOUNDS"))?;
    Ok(Admitted {
        sides,
        hypotheses: hypotheses.len(),
        pending,
        budget,
    })
}

fn is_small_set<T: Ord>(items: &[T], limit: usize) -> bool {
    (1..=limit).contains(&items.len()) && items.iter().collect::<BTreeSet<_>>().len() == items.len()
}

impl Admitted {
    const fn worlds(&self) -> usize {
        1 << self.hypotheses
    }

    /// The sides whose checks pass in a world. The first hypothesis varies slowest, and holds before it does not.
    fn passing(&self, world: usize) -> impl Iterator<Item = usize> + use<> {
        let count = self.hypotheses;
        (0..count).map(move |hypothesis| 2 * hypothesis + (world >> (count - 1 - hypothesis) & 1))
    }
}

pub fn plan_experiments(request: &ExperimentRequest) -> Result<ExperimentPlan, Reject> {
    let admitted = admit(request)?;
    let checks = &request.checks;
    // In any world exactly one of a hypothesis's two sides passes, and its first run saves this much.
    let mut saving = vec![admitted.pending; 2 * admitted.hypotheses];
    for (&side, check) in admitted.sides.iter().zip(checks) {
        saving[side] = saving[side].min(check.cost);
    }
    let chosen = longest_commitment(checks, &admitted.sides, &saving, admitted.budget);
    let spent: u64 = chosen.iter().map(|&at| checks[at].cost).sum();
    let ran: BTreeSet<usize> = chosen.iter().map(|&at| admitted.sides[at]).collect();
    let regrets = (0..admitted.worlds()).map(|world| {
        let settled = admitted.passing(world).filter(|side| ran.contains(side));
        spent - settled.map(|side| saving[side]).sum::<u64>()
    });
    // A check fails in some world and then its whole cost is extra, so no step is free everywhere except stopping,
    // and that only when no check is cheaper than leaving its hypothesis pending.
    let first = checks.iter().min_by_key(|check| check.cost);
    let stop_now = first.is_some_and(|check| admitted.pending <= check.cost);
    Ok(ExperimentPlan {
        worlds: admitted.worlds(),
        run_now: Vec::new(),
        tied_prefixes: if stop_now { 2 } else { 1 },
        one_plan_optimal_in_every_world: stop_now,
        common_plan: stop_now.then(Vec::new),
        within_budget: chosen.iter().map(|&at| checks[at].clone()).collect(),
        within_budget_regret: regrets.collect(),
        first_check: first.cloned(),
        first_check_regret: first.map(CandidateCheck::cost),
    })
}

/// The most checks whose extra cost fits the budget in every world, as positions in request order.
///
/// A set's worst world saves, for each hypothesis, the lesser saving of its two sides, and nothing while one side has
/// no run. Bit `n - 1 - i` stands for check `i`, so among sets of one size the greatest number is the one that comes
/// first in request order.
fn longest_commitment(
    checks: &[CandidateCheck],
    sides: &[usize],
    saving: &[u64],
    budget: u64,
) -> Vec<usize> {
    let count = checks.len();
    let mut worst = vec![0; 1 << count];
    let mut ran = vec![0_usize; 1 << count];
    let mut best = 0_usize;
    for chosen in 1..1_usize << count {
        let rest = chosen & (chosen - 1);
        let at = count - 1 - chosen.trailing_zeros() as usize;
        let side = sides[at];
        let has_run = |side: usize| ran[rest] >> side & 1 == 1;
        worst[chosen] = worst[rest] + checks[at].cost;
        if has_run(side ^ 1) && !has_run(side) {
            // This run completes both sides.
            worst[chosen] -= saving[side].min(saving[side ^ 1]);
        }
        ran[chosen] = ran[rest] | 1 << side;
        if worst[chosen] <= budget && (chosen.count_ones(), chosen) > (best.count_ones(), best) {
            best = chosen;
        }
    }
    (0..count)
        .filter(|at| best >> (count - 1 - at) & 1 == 1)
        .collect()
}

/// The same plan as [`plan_experiments`], solved on the full chart.
pub fn plan_from_chart(request: &ExperimentRequest) -> Result<ExperimentPlan, Reject> {
    let (chart, subsets) = experiment_chart(request)?;
    let budget = vec![request.regret_budget.clone(); chart.worlds()];
    let zero = zero_regret(&chart);
    let within = within_budget(&chart, budget).expect("an admitted budget is not negative");
    let checks_of = |rules: &[(usize, usize)]| -> Vec<CandidateCheck> {
        rules
            .iter()
            .filter_map(|&(cell, index)| {
                let child = chart.cells()[cell][index].child()?;
                added_check(request, subsets[cell], subsets[child])
            })
            .cloned()
            .collect()
    };
    let first = first_check(request, &chart, &subsets);
    Ok(ExperimentPlan {
        worlds: chart.worlds(),
        run_now: checks_of(&zero.prefix),
        tied_prefixes: small(&zero.count),
        one_plan_optimal_in_every_world: zero.common_plan.is_some(),
        common_plan: zero.common_plan.map(|plan| checks_of(&plan)),
        within_budget: checks_of(&within.prefix),
        within_budget_regret: within.regret.iter().map(small).collect(),
        first_check: first.map(|(check, _)| check.clone()),
        first_check_regret: first.map(|(_, worst)| worst),
    })
}

fn small(value: &BigInt) -> u64 {
    value
        .to_u64()
        .expect("eight admitted checks have few orders and a small total cost")
}

/// The first check whose worst-case regret over all worlds is least, and that regret. Ties go to check order.
fn first_check<'a>(
    request: &'a ExperimentRequest,
    chart: &PlanChart,
    subsets: &[usize],
) -> Option<(&'a CandidateCheck, u64)> {
    let root = chart.root();
    chart.cells()[root]
        .iter()
        .enumerate()
        .filter_map(|(index, step)| {
            let check = added_check(request, subsets[root], subsets[step.child()?])?;
            let regrets = regret(chart, &[(root, index)]).expect("every cell can stop");
            Some((check, small(regrets.iter().max()?)))
        })
        .min_by_key(|&(_, worst)| worst)
}

/// The check in `after` that is not in `before`.
fn added_check(
    request: &ExperimentRequest,
    before: usize,
    after: usize,
) -> Option<&CandidateCheck> {
    let count = request.checks.len();
    (0..count)
        .find(|at| (after & !before) >> (count - 1 - at) & 1 == 1)
        .map(|at| &request.checks[at])
}

/// One cell per set of checks already run, largest sets first, so that children come first. Bit `n - 1 - i` of a set
/// stands for check `i`.
pub fn experiment_chart(request: &ExperimentRequest) -> Result<(PlanChart, Vec<usize>), Reject> {
    let admitted = admit(request)?;
    let count = request.checks.len();
    let mut subsets: Vec<usize> = (0..1 << count).collect();
    subsets.sort_by_key(|set| (Reverse(set.count_ones()), *set));
    let mut cell_of = vec![0; subsets.len()];
    for (cell, &set) in subsets.iter().enumerate() {
        cell_of[set] = cell;
    }

    let mut cells = Vec::with_capacity(subsets.len());
    for &ran in &subsets {
        let mut steps = Vec::with_capacity(count + 1);
        let mut settled = BTreeSet::new();
        for (at, check) in request.checks.iter().enumerate() {
            let bit = 1 << (count - 1 - at);
            if ran & bit == 0 {
                let costs = vec![check.cost; admitted.worlds()];
                steps.push(step(costs, 1, Some(cell_of[ran | bit])));
            } else {
                settled.insert(admitted.sides[at]);
            }
        }
        let unsettled = |world| {
            let passing = admitted.passing(world);
            passing.filter(|side| !settled.contains(side)).count() as u64
        };
        let stop = (0..admitted.worlds()).map(|world| admitted.pending * unsettled(world));
        steps.push(step(stop.collect(), 0, None));
        cells.push(steps);
    }
    let chart = PlanChart::new(cells, cell_of[0], admitted.worlds())
        .expect("every cell can stop and its children come first");
    Ok((chart, subsets))
}

fn step(costs: Vec<u64>, credit: u64, child: Option<usize>) -> Step {
    let costs = costs.into_iter().map(BigInt::from).collect();
    Step::new(costs, credit.into(), child).expect("one cost per world and a credit")
}
