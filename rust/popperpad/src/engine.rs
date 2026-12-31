//! Runs the recipes of a hypothesis, and records what came out of them in one commit.

use crate::pad::{Commit, Pad};
use crate::runner::{run_recipe, RunRecipeResult};
use indexmap::IndexMap;
use popperpad_core::check::{
    decide_check_summary, recipe_applies, AggregateVerdict, Category, RunIntent,
};
use popperpad_core::commit::Payload;
use popperpad_core::error::require;
use popperpad_core::evidence::{
    object_ref, plan_check_objects, CheckExecution, ExecutionFields, PlannedCheckObjects,
};
use popperpad_core::pyrepr::to_str;
use popperpad_core::refs::{as_ref, is_ref, CheckStatus};
use popperpad_core::schemas::{SCHEMA_HYPOTHESIS_V1, SCHEMA_RECIPE_V1};
use popperpad_core::{codec, Error, Json, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub verdict: AggregateVerdict,
    pub evidence_refs: Vec<String>,
    pub edge_refs: Vec<String>,
    /// Empty if no recipe was run, so that there was nothing to record.
    pub commit_root: String,
    pub record_hash: String,
}

impl RunResult {
    #[must_use]
    pub fn ok(&self) -> bool {
        self.verdict == AggregateVerdict::Pass
    }
}

/// Run every recipe that can prove a hypothesis, or every one that can refute it.
pub fn run_hypothesis(
    pad: &mut Pad,
    hyp_ref: &str,
    context_ref: Option<&str>,
    intent: RunIntent,
) -> Result<RunResult> {
    let hypothesis = pad.get_object(hyp_ref)?;
    let schema = hypothesis.get("schema").and_then(Json::as_str);
    require(
        schema == Some(SCHEMA_HYPOTHESIS_V1),
        "ref is not a hypothesis",
    )?;
    require(context_ref.is_none_or(is_ref), "invalid context ref")?;
    let recipe_refs = hypothesis.get("check_recipe_refs");
    let recipe_refs = recipe_refs.filter(|refs| refs.is_truthy());
    let recipe_refs =
        recipe_refs.ok_or_else(|| Error::validation("hypothesis has no check recipes"))?;

    let mut runs = Vec::new();
    for (recipe_ref, recipe) in matching_recipes(pad, recipe_refs, intent)? {
        let result = run_recipe(&mut pad.store, &recipe, &BTreeMap::new(), None)?;
        let blobs = blobs_with_refs(&result);
        let category = match result.status {
            CheckStatus::Pass => Category::Pass,
            CheckStatus::Fail => Category::Fail,
            _ => Category::Inconclusive,
        };
        let execution = CheckExecution::new(ExecutionFields {
            intent,
            recipe_ref,
            hypothesis_ref: hyp_ref.to_owned(),
            context_ref: context_ref.map(str::to_owned),
            created_at: pad.now(),
            status: result.status,
            reason: result.reason,
            exit_code: result.exit_code,
            stdout_ref: result.stdout_ref,
            stderr_ref: result.stderr_ref,
            outputs: result.outputs,
            toolchain: result.toolchain,
            duration_ms: result.duration_ms,
            argv: result.argv,
            stdout_truncated: result.stdout_truncated,
            stderr_truncated: result.stderr_truncated,
        })?;
        let planned = plan_check_objects(&execution)?;
        let planned = planned.map_err(|reject| Error::validation(reject.to_string()))?;
        runs.push((planned, category, blobs));
    }
    let categories: Vec<Category> = runs.iter().map(|(_, category, _)| *category).collect();
    let mut result = RunResult {
        verdict: decide_check_summary(intent, &categories),
        evidence_refs: Vec::new(),
        edge_refs: Vec::new(),
        commit_root: String::new(),
        record_hash: String::new(),
    };
    if runs.is_empty() {
        return Ok(result);
    }

    // Two runs can leave the same bytes behind, or be the same in all that evidence shows.
    let mut objects: IndexMap<String, Json> = IndexMap::new();
    let mut blobs: IndexMap<String, Payload> = IndexMap::new();
    for (planned, _, left) in runs {
        let PlannedCheckObjects {
            objects: new,
            evidence_ref,
            edge_ref,
            ..
        } = planned;
        for object in new {
            objects.insert(object_ref(&object)?, object);
        }
        for (reference, payload) in left {
            blobs.entry(reference).or_insert(payload);
        }
        result.evidence_refs.push(evidence_ref);
        result.edge_refs.extend(edge_ref);
    }
    let (expected_refs, objects): (Vec<String>, Vec<Json>) = objects.into_iter().unzip();
    let committed = pad.commit(Commit {
        objects,
        blobs: blobs.into_values().collect(),
        created_at: pad.now(),
        policy_version: "popperpad-check-policy/v1".to_owned(),
        core_version: "popperpad-core/v1".to_owned(),
        ..Commit::default()
    })?;
    require(
        committed.object_refs == expected_refs,
        "committed check refs differ from pure plan",
    )?;
    result.commit_root = committed.commit_root;
    result.record_hash = committed.record_hash;
    Ok(result)
}

fn blobs_with_refs(result: &RunRecipeResult) -> Vec<(String, Payload)> {
    let blobs = result.blobs.iter();
    blobs
        .map(|blob| (codec::sha256_bytes(&blob.0), blob.clone()))
        .collect()
}

/// The recipes among the hypothesis's that say something about `intent`, each once.
fn matching_recipes(pad: &Pad, refs: &Json, intent: RunIntent) -> Result<Vec<(String, Json)>> {
    // A stored hypothesis that no pad has checked can hold any value. Python goes through the characters of a text.
    let refs: Vec<&str> = match refs {
        Json::Array(items) => items.iter().filter_map(as_ref).collect(),
        Json::Object(map) => map
            .keys()
            .map(String::as_str)
            .filter(|one| is_ref(one))
            .collect(),
        Json::Str(_) => Vec::new(),
        other => {
            let kind = other.type_name();
            return Err(Error::wrong_type(format!(
                "'{kind}' object is not iterable"
            )));
        }
    };
    let mut seen = BTreeSet::new();
    let mut recipes = Vec::new();
    for reference in refs.into_iter().filter(|reference| seen.insert(*reference)) {
        let recipe = pad.get_object(reference)?;
        let schema = recipe.get("schema").and_then(Json::as_str);
        let verdict = recipe.get("verdict_on_pass");
        let verdict = verdict.map_or_else(|| "support".to_owned(), to_str);
        if schema == Some(SCHEMA_RECIPE_V1) && recipe_applies(&verdict, intent) {
            recipes.push((reference.to_owned(), recipe));
        }
    }
    Ok(recipes)
}
