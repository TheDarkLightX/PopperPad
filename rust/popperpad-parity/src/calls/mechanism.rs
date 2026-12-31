use crate::arguments::flag;
use crate::{text, Answer};
use popperpad_core::mechanism::{self as exact, legacy};
use popperpad_core::values::Amount;
use popperpad_core::{object, Json, Result};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    if let Some(call) = call.strip_prefix("legacy_") {
        return run_legacy(call, arguments);
    }
    let amount = |at: usize| Amount::from_json(&arguments[at]);
    Ok(match call {
        "treasury" => {
            let epoch = exact::TreasuryEpoch::new(
                text(&arguments[0]),
                amount(1)?,
                amount(2)?,
                amount(3)?,
                amount(4)?,
            )?;
            object! {
                "name" => epoch.name(),
                "margin" => exact::treasury_margin(&epoch),
                "solvent" => exact::treasury_solvent(&epoch),
            }
        }
        "resource_cost" => exact::resource_cost(&budget(arguments)?)?.into(),
        "resource_budget_covered" => exact::resource_budget_covered(&budget(arguments)?)?.into(),
        "earn" => {
            let path = exact::EarnPath::new(text(&arguments[0]), amount(1)?, amount(2)?)?;
            object! {"name" => path.name(), "margin" => exact::earn_margin(&path)}
        }
        "certificate" => {
            let [accepted, available, failed] = [2, 3, 4].map(|at: usize| flag(&arguments[at]));
            let name = text(&arguments[0]);
            let case = exact::CertificateCase::new(name, amount(1)?, accepted, available, failed)?;
            object! {"name" => case.name(), "payable" => exact::certificate_payable(&case)}
        }
        "truth_boundary" => exact::truth_boundary_holds(exact::TruthBoundaryInputs {
            stake_changed: flag(&arguments[0]),
            verifier_result_changed: flag(&arguments[1]),
            local_status_inputs_changed: flag(&arguments[2]),
            status_changed: flag(&arguments[3]),
        })
        .into(),
        _ => panic!("no such call: mechanism.{call}"),
    })
}

fn budget(arguments: &[Json]) -> Result<exact::ResourceBudget> {
    let amount = |at: usize| Amount::from_json(&arguments[at]);
    let funded = amount(1)?;
    let costs = exact::ResourceCosts {
        compute: amount(2)?,
        storage: amount(3)?,
        api: amount(4)?,
        verifier: amount(5)?,
        retrieval: amount(6)?,
    };
    exact::ResourceBudget::new(text(&arguments[0]), funded, costs)
}

fn run_legacy(call: &str, arguments: &[Json]) -> Answer {
    let quantity = |at: usize| quantity(&arguments[at]);
    let name = || "legacy".to_owned();
    Ok(match call {
        "treasury_margin" | "treasury_solvent" => {
            let epoch = legacy::TreasuryEpoch {
                name: name(),
                starting_balance: quantity(0)?,
                inflows: quantity(1)?,
                committed_outflows: quantity(2)?,
                reserve_requirement: quantity(3)?,
            };
            match call {
                "treasury_margin" => legacy::treasury_margin(&epoch)?.into(),
                _ => legacy::treasury_solvent(&epoch)?.into(),
            }
        }
        "resource_cost" | "resource_budget_covered" => {
            let budget = legacy::ResourceBudget {
                budget_id: name(),
                funded: quantity(0)?,
                compute: quantity(1)?,
                storage: quantity(2)?,
                api: quantity(3)?,
                verifier: quantity(4)?,
                retrieval: quantity(5)?,
            };
            match call {
                "resource_cost" => show_quantity(legacy::resource_cost(&budget)?),
                _ => legacy::resource_budget_covered(&budget)?.into(),
            }
        }
        "earn_margin" => legacy::earn_margin(&legacy::EarnPath {
            name: name(),
            earned_credits: quantity(0)?,
            minimum_agent_run_cost: quantity(1)?,
        })?
        .into(),
        "certificate_payable" => legacy::certificate_payable(&legacy::CertificateCase {
            name: name(),
            payment_offered: quantity(0)?,
            verifier_accepted: flag(&arguments[1]),
            certificate_available: flag(&arguments[2]),
            challenge_failed: flag(&arguments[3]),
        })
        .into(),
        _ => panic!("no such call: mechanism.legacy_{call}"),
    })
}

fn quantity(value: &Json) -> Result<legacy::Quantity> {
    use legacy::{Number, Quantity};
    Ok(match value {
        Json::Int(value) => Quantity::Number(Number::Int(value.clone())),
        Json::Float(value) => Quantity::Number(Number::Float(*value)),
        other => Quantity::Amount(Amount::from_json(other.get("amount").expect("an amount"))?),
    })
}

fn show_quantity(quantity: legacy::Quantity) -> Json {
    match quantity {
        legacy::Quantity::Number(number) => number.into(),
        legacy::Quantity::Amount(amount) => object! {"amount" => amount},
    }
}
