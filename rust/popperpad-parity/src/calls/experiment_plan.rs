use crate::arguments::{integer, list, numbers, texts};
use crate::{rejected, text, Answer};
use popperpad_core::experiment_plan::{
    experiment_chart, plan_experiments, plan_from_chart, CandidateCheck, ExperimentPlan,
    ExperimentRequest,
};
use popperpad_core::result::Reject;
use popperpad_core::{object, Json, Result};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    if call == "check" {
        return Ok(show_check(&check(arguments)?));
    }
    let request = request(arguments)?;
    let shown = match call {
        "plan" => plan_experiments(&request).map(show_plan),
        "from_chart" => plan_from_chart(&request).map(show_plan),
        "chart" => chart(&request),
        _ => panic!("no such call: experiment_plan.{call}"),
    };
    Ok(shown.unwrap_or_else(rejected))
}

fn check(check: &[Json]) -> Result<CandidateCheck> {
    let cost = integer(&check[3]);
    CandidateCheck::new(text(&check[0]), text(&check[1]), text(&check[2]), &cost)
}

fn request(arguments: &[Json]) -> Result<ExperimentRequest> {
    let checks = list(&arguments[1]).iter().map(|one| check(list(one)));
    Ok(ExperimentRequest {
        checks: checks.collect::<Result<_>>()?,
        hypotheses: texts(&arguments[0]),
        pending_cost: integer(&arguments[2]),
        regret_budget: integer(&arguments[3]),
    })
}

fn show_check(check: &CandidateCheck) -> Json {
    object! {
        "hypothesis_ref" => check.hypothesis_ref(),
        "recipe_ref" => check.recipe_ref(),
        "verdict_on_pass" => check.verdict_on_pass(),
        "cost" => check.cost(),
    }
}

pub fn show_plan(plan: ExperimentPlan) -> Json {
    let checks = |checks: &Vec<CandidateCheck>| checks.iter().map(show_check).collect::<Vec<_>>();
    object! {
        "worlds" => plan.worlds,
        "run_now" => checks(&plan.run_now),
        "tied_prefixes" => plan.tied_prefixes,
        "one_plan_optimal_in_every_world" => plan.one_plan_optimal_in_every_world,
        "common_plan" => plan.common_plan.as_ref().map(checks),
        "within_budget" => checks(&plan.within_budget),
        "within_budget_regret" => plan.within_budget_regret,
        "first_check" => plan.first_check.as_ref().map(show_check),
        "first_check_regret" => plan.first_check_regret,
    }
}

fn chart(request: &ExperimentRequest) -> std::result::Result<Json, Reject> {
    let (chart, subsets) = experiment_chart(request)?;
    let cells = chart.cells().iter().map(|steps| {
        let steps = steps.iter().map(|step| {
            object! {"costs" => numbers(step.costs()), "credit" => step.credit().clone(), "child" => step.child()}
        });
        Json::from(steps.collect::<Vec<_>>())
    });
    let count = request.checks.len();
    let subsets = subsets.iter().map(|set| {
        let has_run = |at: &usize| set >> (count - 1 - at) & 1 == 1;
        Json::from((0..count).filter(has_run).collect::<Vec<_>>())
    });
    Ok(object! {
        "chart" => object! {
            "cells" => cells.collect::<Vec<_>>(),
            "root" => chart.root(),
            "worlds" => chart.worlds(),
        },
        "subsets" => subsets.collect::<Vec<_>>(),
    })
}
