//! Commands about what the evidence says.

use super::{integer, write, Shell};
use crate::engine;
use crate::pad::Pad;
use clap::Subcommand;
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use popperpad_core::check::RunIntent;
use popperpad_core::experiment_plan::{CandidateCheck, ExperimentPlan};
use popperpad_core::provenance::{Derivation, ProvenanceResult, SideProvenance};
use popperpad_core::{object, pytext, Json, Result};
use std::collections::BTreeMap;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run support recipes for a hypothesis (emit evidence + supports edges)
    Prove(Hypothesis),
    /// Run refuter recipes for a hypothesis (emit evidence + refutes edges)
    Refute(Hypothesis),
    /// Compute derived status for a hypothesis
    Status(Hypothesis),
    /// Count a status's derivations and show its single points of failure
    Provenance {
        #[command(flatten)]
        claim: Hypothesis,
        /// Read a resolved receipt once per provenance query
        #[arg(long)]
        coalesce_receipt_reads: bool,
    },
    /// Choose the checks to run next so the plan stays good in every world
    PlanChecks {
        /// Hypothesis refs (sha256:<64hex>); unknown ones are planned
        #[arg(required = true)]
        hypothesis_refs: Vec<String>,
        /// Optional context ref (sha256:<64hex>)
        #[arg(long)]
        context: Option<String>,
        /// Cost of each hypothesis left unsettled
        #[arg(long, default_value = "3", value_parser = integer)]
        pending_cost: BigInt,
        /// Extra cost allowed in each world
        #[arg(long, default_value = "1", value_parser = integer)]
        regret_budget: BigInt,
        /// RECIPE_REF=INTEGER, overriding the recipe's time budget
        #[arg(long)]
        cost: Vec<String>,
    },
    /// Find semantic-edge paths between two refs
    TransferPaths {
        /// Start ref (sha256:<64hex>)
        #[arg(long)]
        from: String,
        /// End ref (sha256:<64hex>)
        #[arg(long)]
        to: String,
        #[arg(long, default_value = "4", value_parser = integer)]
        max_depth: BigInt,
        /// Only traverse validated semantic edges
        #[arg(long)]
        require_validated: bool,
    },
}

#[derive(Debug, clap::Args)]
pub struct Hypothesis {
    /// Hypothesis ref (sha256:<64hex>)
    hypothesis_ref: String,
    /// Optional context ref (sha256:<64hex>)
    #[arg(long)]
    context: Option<String>,
}

pub fn run(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let shown = match command {
        Command::Prove(claim) => return check(&claim, RunIntent::Prove, pad, shell),
        Command::Refute(claim) => return check(&claim, RunIntent::Refute, pad, shell),
        Command::Status(claim) => {
            let status = pad.status(&claim.hypothesis_ref, claim.context.as_deref())?;
            object! {
                "ok" => true,
                "state" => status.state,
                "supports" => status.supports,
                "refutes" => status.refutes,
            }
        }
        Command::Provenance {
            claim,
            coalesce_receipt_reads,
        } => {
            let context = claim.context.as_deref();
            show_provenance(&pad.provenance(
                &claim.hypothesis_ref,
                context,
                coalesce_receipt_reads,
            )?)
        }
        Command::PlanChecks {
            hypothesis_refs,
            context,
            pending_cost,
            regret_budget,
            cost,
        } => {
            let Some(costs) = read_costs(&cost) else {
                write(shell.errors, b"--cost expects RECIPE_REF=INTEGER\n")?;
                return Ok(1);
            };
            let refs: Vec<&str> = hypothesis_refs.iter().map(String::as_str).collect();
            let budget = regret_budget.clone();
            let context = context.as_deref();
            let (pending, plan) =
                pad.plan_checks(&refs, context, pending_cost, regret_budget, &costs)?;
            match plan {
                None => object! {
                    "ok" => true,
                    "pending" => pending,
                    "run_now" => Vec::<Json>::new(),
                    "note" => "no hypothesis is pending",
                },
                Some(Err(reject)) => {
                    let shown =
                        object! {"ok" => false, "pending" => pending, "reject" => reject.code};
                    return shell.print(&shown, 1);
                }
                Some(Ok(plan)) => show_plan(pending, &plan, budget),
            }
        }
        Command::TransferPaths {
            from,
            to,
            max_depth,
            require_validated,
        } => {
            // Both ends are out of bounds.
            let max_depth = max_depth.to_i64().unwrap_or(i64::MAX);
            let paths = pad.transfer_paths(&from, &to, max_depth, require_validated)?;
            object! {"ok" => true, "paths" => paths}
        }
    };
    shell.print(&shown, 0)
}

/// Run the recipes that can answer, and tell what came out. The code is 0 only if the answer is yes.
fn check(claim: &Hypothesis, intent: RunIntent, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let context = claim.context.as_deref();
    let run = engine::run_hypothesis(pad, &claim.hypothesis_ref, context, intent)?;
    let shown = object! {
        "ok" => run.ok(),
        "verdict" => run.verdict,
        "evidence_refs" => run.evidence_refs.clone(),
        "edge_refs" => run.edge_refs.clone(),
    };
    shell.print(&shown, u8::from(!run.ok()))
}

/// Each `RECIPE_REF=INTEGER`, the last one for a recipe. Nothing if one has another form.
fn read_costs(given: &[String]) -> Option<BTreeMap<String, BigInt>> {
    let read = |item: &String| {
        let (recipe_ref, amount) = item.split_once('=')?;
        let is_number = amount.chars().all(|one| pytext::digit(one).is_some());
        let cost = pytext::int(amount).filter(|_| is_number)?;
        Some((recipe_ref.to_owned(), cost))
    };
    given.iter().map(read).collect()
}

fn show_plan(pending: Vec<String>, plan: &ExperimentPlan, regret_budget: BigInt) -> Json {
    let list = |checks: &Vec<CandidateCheck>| checks.iter().map(show_check).collect::<Vec<_>>();
    object! {
        "ok" => true,
        "pending" => pending,
        "worlds" => plan.worlds,
        "first_check" => plan.first_check.as_ref().map(show_check),
        "first_check_regret" => plan.first_check_regret,
        "run_now" => list(&plan.run_now),
        "tied_prefixes" => plan.tied_prefixes,
        "one_plan_optimal_in_every_world" => plan.one_plan_optimal_in_every_world,
        "common_plan" => plan.common_plan.as_ref().map(list),
        "within_budget" => object! {
            "regret_budget" => regret_budget,
            "checks" => list(&plan.within_budget),
            "regret_per_world" => plan.within_budget_regret.clone(),
        },
    }
}

fn show_check(check: &CandidateCheck) -> Json {
    object! {
        "hypothesis_ref" => check.hypothesis_ref(),
        "recipe_ref" => check.recipe_ref(),
        "verdict_on_pass" => check.verdict_on_pass(),
        "cost" => check.cost(),
    }
}

fn show_provenance(found: &ProvenanceResult) -> Json {
    let changes = found.changes.iter().map(|change| {
        object! {
            "side" => change.side,
            "remove" => change.kind,
            "items" => change.items.clone(),
            "to_state" => change.to_state,
        }
    });
    object! {
        "ok" => true,
        "state" => found.state,
        "supports" => show_side(&found.supports),
        "refutes" => show_side(&found.refutes),
        "smallest_change" => found.smallest_change(),
        "changes" => changes.collect::<Vec<_>>(),
    }
}

fn show_side(side: &SideProvenance) -> Json {
    let derivations = side.derivations().iter().map(|found: &Derivation| {
        object! {
            "edge_ref" => &found.edge_ref,
            "evidence_ref" => &found.evidence_ref,
            "recipe_ref" => &found.recipe_ref,
            "source_ref" => &found.source_ref,
        }
    });
    let cuts = side.cuts().iter().map(|cut| {
        let shown = object! {
            "size" => cut.size(),
            "items" => cut.items.clone(),
            "single_point_of_failure" => cut.size() == 1,
        };
        (cut.kind.as_str().to_owned(), shown)
    });
    object! {"derivations" => derivations.collect::<Vec<_>>(), "cuts" => cuts.collect::<popperpad_core::json::Map>()}
}
