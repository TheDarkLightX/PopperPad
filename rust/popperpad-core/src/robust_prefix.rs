//! Robust plan prefixes, as in Zeno-ADP 0.8.0 `robust_prefix`.
//!
//! A plan chart has cells of steps. A step has one integer cost per world, a nonnegative integer credit for useful
//! work, and either a child cell with a smaller index or no child (it finishes). A prefix is a step sequence from the
//! root, possibly empty. In each world, a cell's value is the least cost of finishing from it, and a step's slack is
//! its cost plus the value of its child minus the value of its cell. Committing to a prefix and then finishing
//! optimally costs the world's optimum plus the prefix's slacks in that world.
//!
//! [`zero_regret`] returns the prefix of greatest credit whose steps have zero slack in every world.
//! [`within_budget`] returns the prefix of greatest credit whose summed slack stays within each world's own budget.
//! Both report their tie count and the first prefix in prefix order: stopping before continuing, then step order.

use crate::error::{Error, Result};
use num_bigint::BigInt;
use num_traits::{One, Signed, Zero};
use std::collections::{BTreeMap, BTreeSet};

/// (cell, step ordinal) pairs.
pub type Rules = Vec<(usize, usize)>;

/// One cost per world.
type Costs = Vec<BigInt>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    costs: Costs,
    credit: BigInt,
    child: Option<usize>,
}

impl Step {
    pub fn new(costs: Vec<BigInt>, credit: BigInt, child: Option<usize>) -> Result<Self> {
        if costs.is_empty() {
            return Err(Error::wrong_type(
                "step costs must be a nonempty tuple of integers",
            ));
        }
        if credit.is_negative() {
            return Err(Error::value("step credit must be a nonnegative integer"));
        }
        Ok(Self {
            costs,
            credit,
            child,
        })
    }

    #[must_use]
    pub fn costs(&self) -> &[BigInt] {
        &self.costs
    }

    #[must_use]
    pub const fn credit(&self) -> &BigInt {
        &self.credit
    }

    #[must_use]
    pub const fn child(&self) -> Option<usize> {
        self.child
    }

    /// The least cost of finishing through this step, or nothing when its child has no plan.
    fn total(&self, values: &[Option<Costs>]) -> Option<Costs> {
        let Some(child) = self.child else {
            return Some(self.costs.clone());
        };
        let rest = values[child].as_ref()?;
        Some(self.costs.iter().zip(rest).map(|(a, b)| a + b).collect())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanChart {
    cells: Vec<Vec<Step>>,
    root: usize,
    worlds: usize,
    values: Vec<Option<Costs>>,
}

impl PlanChart {
    pub fn new(cells: Vec<Vec<Step>>, root: usize, worlds: usize) -> Result<Self> {
        if worlds == 0 {
            return Err(Error::value(
                "plan chart needs at least one world and an integer root",
            ));
        }
        if root >= cells.len() {
            return Err(Error::value("plan chart root is not a cell"));
        }
        for (cell, steps) in cells.iter().enumerate() {
            for step in steps {
                if step.costs.len() != worlds {
                    return Err(Error::value(format!(
                        "cell {cell}: every step needs one cost per world"
                    )));
                }
                if step.child.is_some_and(|child| child >= cell) {
                    return Err(Error::value(format!(
                        "cell {cell}: a step's child must have a smaller index"
                    )));
                }
            }
        }
        let mut values: Vec<Option<Costs>> = Vec::with_capacity(cells.len());
        for steps in &cells {
            let totals = steps.iter().filter_map(|step| step.total(&values));
            values.push(totals.reduce(least));
        }
        if values[root].is_none() {
            return Err(Error::value("some world has no plan from the root"));
        }
        Ok(Self {
            cells,
            root,
            worlds,
            values,
        })
    }

    #[must_use]
    pub fn cells(&self) -> &[Vec<Step>] {
        &self.cells
    }

    #[must_use]
    pub const fn root(&self) -> usize {
        self.root
    }

    #[must_use]
    pub const fn worlds(&self) -> usize {
        self.worlds
    }

    /// The step's slack in each world, or nothing when it leads to a cell with no plan.
    fn slacks(&self, cell: usize, step: &Step) -> Option<Costs> {
        let total = step.total(&self.values)?;
        let value = self.values[cell].as_ref()?;
        Some(total.iter().zip(value).map(|(a, b)| a - b).collect())
    }

    /// The rules from `cell` on, for as long as `next` names a step.
    fn follow(&self, mut cell: Option<usize>, next: impl Fn(usize) -> Option<usize>) -> Rules {
        let mut rules = Vec::new();
        while let Some((at, index)) = cell.and_then(|at| Some((at, next(at)?))) {
            rules.push((at, index));
            cell = self.cells[at][index].child;
        }
        rules
    }
}

fn least(left: Costs, right: Costs) -> Costs {
    left.into_iter().zip(right).map(|(a, b)| a.min(b)).collect()
}

/// The value of each cell in each world, or nothing for a cell from which no plan finishes. Every step has a cost in
/// every world, so a cell has a plan in all of them or in none.
#[must_use]
pub fn plan_values(chart: &PlanChart) -> &[Option<Vec<BigInt>>] {
    &chart.values
}

/// The sum of each world's slacks along a rule sequence from the root.
pub fn regret(chart: &PlanChart, rules: &[(usize, usize)]) -> Result<Vec<BigInt>> {
    let mut total = vec![BigInt::zero(); chart.worlds];
    let mut cell = Some(chart.root);
    for &(at, index) in rules {
        if cell != Some(at) {
            return Err(Error::value(
                "rule sequence does not start at the root or skips a cell",
            ));
        }
        let step = chart.cells[at]
            .get(index)
            .ok_or_else(|| Error::new("IndexError", "tuple index out of range"))?;
        let slacks = chart
            .slacks(at, step)
            .ok_or_else(|| Error::value("rule leads to a cell with no plan"))?;
        for (sum, slack) in total.iter_mut().zip(slacks) {
            *sum += slack;
        }
        cell = step.child;
    }
    Ok(total)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZeroRegret {
    pub best_credit: BigInt,
    pub count: BigInt,
    pub prefix: Rules,
    /// One plan that is optimal in every world, when there is one.
    pub common_plan: Option<Rules>,
    /// The prefix and an optimal way on, for each world.
    pub completions: Vec<Rules>,
}

/// The best prefix from one place: its credit, how many prefixes tie, and its first step unless it stops there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Best<First> {
    credit: BigInt,
    count: BigInt,
    first: Option<First>,
}

impl<First> Best<First> {
    /// Stopping is a prefix of credit zero.
    fn stop() -> Self {
        Self {
            credit: BigInt::zero(),
            count: BigInt::one(),
            first: None,
        }
    }

    /// Weighs a further step, with the best prefix after it unless it finishes.
    fn weigh<Next>(&mut self, first: First, step: &Step, after: Option<&Best<Next>>) {
        let (credit, count) = match after {
            Some(after) => (&step.credit + &after.credit, after.count.clone()),
            None => (step.credit.clone(), BigInt::one()),
        };
        if credit > self.credit {
            *self = Self {
                credit,
                count,
                first: Some(first),
            };
        } else if credit == self.credit {
            self.count += count;
        }
    }
}

#[must_use]
pub fn zero_regret(chart: &PlanChart) -> ZeroRegret {
    let mut best: Vec<Best<usize>> = Vec::with_capacity(chart.cells.len());
    // The first step of a plan that is optimal in every world, for the cells that have one.
    let mut common: Vec<Option<usize>> = Vec::with_capacity(chart.cells.len());
    for (cell, steps) in chart.cells.iter().enumerate() {
        let mut here = Best::stop();
        let mut finish = None;
        for (index, step) in steps.iter().enumerate() {
            let slacks = chart.slacks(cell, step);
            if !slacks.is_some_and(|slacks| slacks.iter().all(Zero::is_zero)) {
                continue;
            }
            here.weigh(index, step, step.child.map(|child| &best[child]));
            if step.child.is_none_or(|child| common[child].is_some()) {
                finish = finish.or(Some(index));
            }
        }
        best.push(here);
        common.push(finish);
    }

    let prefix = chart.follow(Some(chart.root), |cell| best[cell].first);
    let end = prefix.last().map_or(Some(chart.root), |&(cell, index)| {
        chart.cells[cell][index].child
    });
    let completions = (0..chart.worlds)
        .map(|world| {
            let rest = chart.follow(end, |cell| free_step(chart, cell, world));
            [&prefix[..], &rest].concat()
        })
        .collect();
    let common_plan = common[chart.root]
        .is_some()
        .then(|| chart.follow(Some(chart.root), |cell| common[cell]));
    ZeroRegret {
        best_credit: best[chart.root].credit.clone(),
        count: best[chart.root].count.clone(),
        prefix,
        common_plan,
        completions,
    }
}

/// The cell's first step that costs nothing extra in one world.
fn free_step(chart: &PlanChart, cell: usize, world: usize) -> Option<usize> {
    chart.cells[cell].iter().position(|step| {
        chart
            .slacks(cell, step)
            .is_some_and(|slacks| slacks[world].is_zero())
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithinBudget {
    pub budget: Vec<BigInt>,
    pub best: BigInt,
    pub count: BigInt,
    pub prefix: Rules,
    pub regret: Vec<BigInt>,
}

pub fn within_budget(chart: &PlanChart, budget: Vec<BigInt>) -> Result<WithinBudget> {
    if budget.len() != chart.worlds || budget.iter().any(Signed::is_negative) {
        return Err(Error::value(
            "budget needs one nonnegative integer per world",
        ));
    }
    // What can be left of the budget in each cell. Children have smaller indices, so this pass goes down.
    let mut lefts: Vec<BTreeSet<Costs>> = vec![BTreeSet::new(); chart.root + 1];
    lefts[chart.root].insert(budget.clone());
    for (cell, steps) in chart.cells[..=chart.root].iter().enumerate().rev() {
        let (below, here) = lefts.split_at_mut(cell);
        for (_, step, slacks) in passable(chart, cell, steps) {
            let Some(child) = step.child else { continue };
            below[child].extend(here[0].iter().filter_map(|left| spend(left, &slacks)));
        }
    }

    let mut best: Vec<BTreeMap<&Costs, Best<(usize, Costs)>>> = Vec::with_capacity(lefts.len());
    for (cell, lefts) in lefts.iter().enumerate() {
        let mut answers: BTreeMap<_, _> = lefts.iter().map(|left| (left, Best::stop())).collect();
        for (index, step, slacks) in passable(chart, cell, &chart.cells[cell]) {
            for (left, answer) in &mut answers {
                if let Some(rest) = spend(left, &slacks) {
                    let after = step.child.map(|child| &best[child][&rest]);
                    answer.weigh((index, rest.clone()), step, after);
                }
            }
        }
        best.push(answers);
    }

    let mut prefix = Vec::new();
    let mut state = Some((chart.root, &budget));
    while let Some((cell, left)) = state {
        let Some((index, rest)) = &best[cell][left].first else {
            break;
        };
        prefix.push((cell, *index));
        state = chart.cells[cell][*index].child.map(|child| (child, rest));
    }
    let Best { credit, count, .. } = best[chart.root][&budget].clone();
    Ok(WithinBudget {
        regret: regret(chart, &prefix)?,
        best: credit,
        count,
        prefix,
        budget,
    })
}

/// The steps of a cell that lead to a plan, with their slacks.
fn passable<'a>(
    chart: &'a PlanChart,
    cell: usize,
    steps: &'a [Step],
) -> impl Iterator<Item = (usize, &'a Step, Costs)> {
    steps
        .iter()
        .enumerate()
        .filter_map(move |(index, step)| Some((index, step, chart.slacks(cell, step)?)))
}

fn spend(left: &[BigInt], slacks: &[BigInt]) -> Option<Costs> {
    let rest: Costs = left.iter().zip(slacks).map(|(a, b)| a - b).collect();
    rest.iter()
        .all(|value| !value.is_negative())
        .then_some(rest)
}
