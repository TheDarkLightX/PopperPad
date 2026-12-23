use crate::arguments::{integer, list, numbers, position};
use crate::Answer;
use popperpad_core::robust_prefix::{
    plan_values, regret, within_budget, zero_regret, PlanChart, Rules, Step,
};
use popperpad_core::{object, Json, Result};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let chart = chart(list(&arguments[0]))?;
    Ok(match call {
        "plan_values" => {
            let missing = || vec![Json::Null; chart.worlds()];
            let shown = plan_values(&chart).iter().map(|value| match value {
                Some(costs) => numbers(costs),
                None => missing().into(),
            });
            shown.collect::<Vec<_>>().into()
        }
        "zero_regret" => {
            let zero = zero_regret(&chart);
            let completions = zero.completions.iter().map(show_rules);
            object! {
                "best_credit" => zero.best_credit,
                "count" => zero.count,
                "prefix" => show_rules(&zero.prefix),
                "common_plan" => zero.common_plan.as_ref().map(show_rules),
                "completions" => completions.collect::<Vec<_>>(),
            }
        }
        "within_budget" => {
            let budget = list(&arguments[1]).iter().map(integer).collect();
            let within = within_budget(&chart, budget)?;
            object! {
                "budget" => numbers(&within.budget),
                "best" => within.best,
                "count" => within.count,
                "prefix" => show_rules(&within.prefix),
                "regret" => numbers(&within.regret),
            }
        }
        "regret" => {
            let rules = list(&arguments[1]).iter().map(list);
            let rules: Rules = rules
                .map(|at| (position(&at[0]), position(&at[1])))
                .collect();
            numbers(&regret(&chart, &rules)?)
        }
        _ => panic!("no such call: robust_prefix.{call}"),
    })
}

fn chart(parts: &[Json]) -> Result<PlanChart> {
    let step = |step: &Json| {
        let step = list(step);
        let child = Some(&step[2]).filter(|child| !child.is_null());
        Step::new(
            list(&step[0]).iter().map(integer).collect(),
            integer(&step[1]),
            child.map(position),
        )
    };
    let cells = list(&parts[0])
        .iter()
        .map(|steps| list(steps).iter().map(step).collect())
        .collect::<Result<_>>()?;
    PlanChart::new(cells, position(&parts[1]), position(&parts[2]))
}

fn show_rules(rules: &Rules) -> Json {
    let pairs = rules.iter().map(|&(cell, index)| vec![cell, index]);
    pairs.collect::<Vec<_>>().into()
}
