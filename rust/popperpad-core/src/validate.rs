//! What every stored object has to look like: one check per schema, which reports the first problem.

use crate::discovery::{kurate, literature};
use crate::error::{require, Error, Result};
use crate::json::{Json, Map};
use crate::market_events::{parse_bounty, parse_market_event};
use crate::pyrepr::to_str;
use crate::refs::{require_list, require_ref, require_str};
use crate::result::Reject;
use crate::schemas::{
    SCHEMA_ARTIFACT_V1, SCHEMA_CHECKPOINT_V1, SCHEMA_CONTEXT_V1, SCHEMA_DISCOVERY_BATCH_V1,
    SCHEMA_DISCOVERY_CANDIDATE_V1, SCHEMA_DISCOVERY_FAILURE_V1, SCHEMA_DOMAIN_V1, SCHEMA_EDGE_V1,
    SCHEMA_EVIDENCE_V1, SCHEMA_GAMIFICATION_QUEST_V1, SCHEMA_GAMIFICATION_SCORE_EVENT_V1,
    SCHEMA_HYPOTHESIS_V1, SCHEMA_LITERATURE_BATCH_V1, SCHEMA_LITERATURE_CANDIDATE_V1,
    SCHEMA_LITERATURE_FAILURE_V1, SCHEMA_LITERATURE_RELATION_V1, SCHEMA_MARKET_BOUNTY_V1,
    SCHEMA_MARKET_EVENT_V1, SCHEMA_MARKET_RESOURCE_BUDGET_V1, SCHEMA_MARKET_WORK_ORDER_V1,
    SCHEMA_RECIPE_V1, SCHEMA_TRUTH_CERTIFICATE_V1, SCHEMA_VERIFIER_RECEIPT_V1,
};
use crate::verifier_receipts::parse_verifier_receipt_object;
use num_traits::Signed;
use std::sync::LazyLock;

// The closed vocabularies, sorted as the error texts list them.
const EDGE_TYPES: [&str; 6] = [
    "depends_on",
    "refutes",
    "semantic",
    "supersedes",
    "supports",
    "topic",
];
const SEMANTIC_TAGS: [&str; 5] = ["~", "↦", "≅", "⊑", "⊒"];
const RECIPE_VERDICTS: [&str; 3] = ["neutral", "refute", "support"];
const MARKET_TASK_TYPES: [&str; 10] = [
    "artifact_availability",
    "boundary",
    "counterexample",
    "curation",
    "forecast",
    "formalization",
    "proof",
    "recipe_maintenance",
    "reproduction",
    "verifier_improvement",
];
const PAYOUT_CONDITIONS: [&str; 7] = [
    "artifact_retrieval_passes",
    "boundary_certificate",
    "curation_used",
    "independent_reproduction",
    "maintenance_accepted",
    "valid_counterexample",
    "verifier_passes",
];
const MARKET_ACCESS_PATHS: [&str; 4] = ["earn", "grant", "local", "pay"];
const RESOURCE_LIMIT_KEYS: [&str; 5] = ["api", "compute", "retrieval", "storage", "verifier"];
const SCORE_EVENT_KINDS: [&str; 8] = [
    "artifact_preserved",
    "boundary_found",
    "counterexample_verified",
    "curation_used",
    "proof_accepted",
    "quest_completed",
    "recipe_maintained",
    "reproduction_completed",
];
const POINT_KINDS: [&str; 5] = ["badge", "reputation", "season_score", "streak", "xp"];
const QUEST_TYPES: [&str; 8] = [
    "boundary",
    "counterexample",
    "curation",
    "maintenance",
    "proof",
    "reproduction",
    "season",
    "storage",
];
const TRUTH_CERTIFICATE_KINDS: [&str; 6] = [
    "boundary",
    "formalization",
    "proof",
    "refutation",
    "reproduction",
    "verifier_improvement",
];
const TRUTH_CERTIFICATE_STATUSES: [&str; 6] = [
    "formalized",
    "maintained",
    "narrowed",
    "refuted",
    "reproduced",
    "supported",
];

/// Reports the first problem of an object.
pub fn validate_object(value: &Json) -> Result<()> {
    let object = require_mapping(Some(value), "object must be a JSON object")?;
    match require_str(object.get("schema"), "object.schema must be a string")? {
        SCHEMA_DOMAIN_V1 => validate_domain(object),
        SCHEMA_CONTEXT_V1 => validate_context(object),
        SCHEMA_RECIPE_V1 => validate_recipe(object),
        SCHEMA_HYPOTHESIS_V1 => validate_hypothesis(object),
        SCHEMA_EVIDENCE_V1 => validate_evidence(object),
        SCHEMA_ARTIFACT_V1 => validate_artifact(object),
        SCHEMA_EDGE_V1 => validate_edge(object),
        SCHEMA_CHECKPOINT_V1 => validate_checkpoint(object),
        SCHEMA_TRUTH_CERTIFICATE_V1 => validate_truth_certificate(object),
        SCHEMA_MARKET_WORK_ORDER_V1 => validate_market_work_order(object),
        SCHEMA_VERIFIER_RECEIPT_V1 => match parse_verifier_receipt_object(value) {
            Ok(_) => Ok(()),
            Err(reject) => Err(Error::validation(format!(
                "invalid verifier receipt: {}",
                reject.code
            ))),
        },
        SCHEMA_MARKET_RESOURCE_BUDGET_V1 => validate_market_resource_budget(object),
        SCHEMA_MARKET_BOUNTY_V1 => parsed(parse_bounty(value)),
        SCHEMA_MARKET_EVENT_V1 => parsed(parse_market_event(value)),
        SCHEMA_GAMIFICATION_SCORE_EVENT_V1 => validate_score_event(object),
        SCHEMA_GAMIFICATION_QUEST_V1 => validate_quest(object),
        SCHEMA_DISCOVERY_CANDIDATE_V1 => adapted(kurate::validate_discovery_candidate(object)),
        SCHEMA_DISCOVERY_BATCH_V1 => adapted(kurate::validate_discovery_batch(object)),
        SCHEMA_DISCOVERY_FAILURE_V1 => adapted(kurate::validate_discovery_failure(object)),
        SCHEMA_LITERATURE_CANDIDATE_V1 => {
            adapted(literature::validate_literature_candidate(object))
        }
        SCHEMA_LITERATURE_RELATION_V1 => adapted(literature::validate_literature_relation(object)),
        SCHEMA_LITERATURE_BATCH_V1 => adapted(literature::validate_literature_batch(object)),
        SCHEMA_LITERATURE_FAILURE_V1 => adapted(literature::validate_literature_failure(object)),
        schema => Err(Error::validation(format!("unknown schema: {schema}"))),
    }
}

/// What a parser of the market refuses, with its reason, is a validation error here.
fn parsed<T>(result: Result<T, Reject>) -> Result<()> {
    let refused = |reject: Reject| {
        let reason = to_str(&reject.details["reason"]);
        Error::validation(format!("{}: {reason}", reject.code))
    };
    result.map(drop).map_err(refused)
}

/// What an adapter finds wrong with its own objects is a validation error here.
fn adapted(result: Result<()>) -> Result<()> {
    result.map_err(|error| {
        if error.is_value_error() || error.class == "TypeError" {
            Error::validation(error.message)
        } else {
            error
        }
    })
}

fn require_mapping<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a Map> {
    value
        .and_then(Json::as_object)
        .ok_or_else(|| Error::validation(message))
}

/// A missing object counts as an empty one.
fn mapping_or_empty<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a Map> {
    static EMPTY: LazyLock<Map> = LazyLock::new(Map::new);
    match value {
        None => Ok(&EMPTY),
        present => require_mapping(present, message),
    }
}

/// A missing list counts as an empty one.
fn list_or_empty<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a [Json]> {
    match value {
        None => Ok(&[]),
        present => require_list(present, message),
    }
}

fn ref_list<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a [Json]> {
    let items = list_or_empty(value, message)?;
    for item in items {
        require_ref(Some(item), message)?;
    }
    Ok(items)
}

fn str_list<'a>(value: Option<&'a Json>, message: &str) -> Result<&'a [Json]> {
    let items = list_or_empty(value, message)?;
    for item in items {
        require_str(Some(item), message)?;
    }
    Ok(items)
}

fn tags(value: Option<&Json>, message: &str) -> Result<()> {
    for tag in list_or_empty(value, message)? {
        require(is_tag(require_str(Some(tag), message)?), message)?;
    }
    Ok(())
}

fn is_tag(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-./:".contains(&byte))
}

/// `field` is followed by the texts that are allowed.
fn one_of(text: &str, allowed: &[&str], field: &str) -> Result<()> {
    if allowed.contains(&text) {
        return Ok(());
    }
    Err(Error::validation(format!(
        "{field} must be one of ['{}']",
        allowed.join("', '")
    )))
}

fn is_ref(value: &Json) -> bool {
    crate::refs::as_ref(value).is_some()
}

fn is_str(value: &Json) -> bool {
    value.as_str().is_some()
}

fn is_bool(value: &Json) -> bool {
    value.as_bool().is_some()
}

/// Python's `isinstance(value, int)`, for which a boolean is an integer.
fn is_int_or_bool(value: &Json) -> bool {
    value.as_int().is_some() || is_bool(value)
}

fn is_positive_int(value: &Json) -> bool {
    value.as_int().is_some_and(Signed::is_positive)
}

fn is_nonnegative_int(value: &Json) -> bool {
    value.as_int().is_some_and(|number| !number.is_negative())
}

fn is_nonnegative_number(value: &Json) -> bool {
    match value {
        Json::Float(number) => *number >= 0.0,
        value => is_nonnegative_int(value),
    }
}

/// An entry that may be missing.
fn if_present(object: &Map, name: &str, is_valid: fn(&Json) -> bool, message: &str) -> Result<()> {
    require(object.get(name).is_none_or(is_valid), message)
}

/// An entry that may be missing or null.
fn optional(object: &Map, name: &str, is_valid: fn(&Json) -> bool, message: &str) -> Result<()> {
    let is_fine = |value: &Json| value.is_null() || is_valid(value);
    require(object.get(name).is_none_or(is_fine), message)
}

/// The entry, unless Python's `if` would pass over it.
fn truthy<'a>(object: &'a Map, name: &str) -> Option<&'a Json> {
    object.get(name).filter(|value| value.is_truthy())
}

fn validate_domain(object: &Map) -> Result<()> {
    require_str(object.get("domain_id"), "domain.domain_id must be a string")?;
    require_str(object.get("name"), "domain.name must be a string")?;
    tags(object.get("tags"), "domain.tags contains an invalid tag")
}

fn validate_context(object: &Map) -> Result<()> {
    require_str(
        object.get("context_key"),
        "context.context_key must be a string",
    )?;
    optional(
        object,
        "domain_ref",
        is_ref,
        "context.domain_ref must be sha256:<64hex>",
    )?;
    for (name, label) in [("toolchain", "name"), ("harness", "id")] {
        let field = format!("context.{name}");
        if let Some(tool) = truthy(object, name) {
            let tool = require_mapping(Some(tool), &format!("{field} must be an object"))?;
            require_str(
                tool.get(label),
                &format!("{field}.{label} must be a string"),
            )?;
            require_ref(
                tool.get("digest"),
                &format!("{field}.digest must be sha256:<64hex>"),
            )?;
        }
    }
    Ok(())
}

fn validate_recipe(object: &Map) -> Result<()> {
    if_present(
        object,
        "recipe_id",
        is_str,
        "recipe.recipe_id must be a string",
    )?;
    let argv = object.get("argv");
    let is_empty = require_list(argv, "recipe.argv must be a list")?.is_empty();
    require(!is_empty, "recipe.argv must be non-empty")?;
    str_list(argv, "recipe.argv items must be strings")?;
    if let Some(verdict) = object.get("verdict_on_pass") {
        let verdict = require_str(Some(verdict), "recipe.verdict_on_pass must be a string")?;
        one_of(verdict, &RECIPE_VERDICTS, "recipe.verdict_on_pass")?;
    }
    for name in ["requires", "requires_paths"] {
        str_list(
            object.get(name),
            &format!("recipe.{name} items must be strings"),
        )?;
    }
    for (name, value) in mapping_or_empty(object.get("env"), "recipe.env must be an object")? {
        require(!name.is_empty(), "recipe.env keys must be non-empty")?;
        require(
            value.is_null() || is_str(value),
            "recipe.env values must be strings or null",
        )?;
    }
    let files = mapping_or_empty(object.get("files"), "recipe.files must be an object")?;
    for file in files.values() {
        validate_file(file, "recipe.files values must be file specs")?;
    }
    if let Some(stdin) = object.get("stdin").filter(|value| !value.is_null()) {
        validate_file(stdin, "recipe.stdin must be a file spec")?;
    }
    for name in ["timeout_ms", "max_output_bytes", "max_capture_bytes"] {
        let message = format!("recipe.{name} must be a positive int");
        if_present(object, name, is_positive_int, &message)?;
    }
    validate_expect(object.get("expect"))?;
    str_list(
        object.get("capture_paths"),
        "recipe.capture_paths items must be strings",
    )?;
    validate_artifacts(object.get("artifacts"))
}

/// A file's content: the first of these entries that is there decides.
fn validate_file(file: &Json, message: &str) -> Result<()> {
    let file = require_mapping(Some(file), message)?;
    if let Some(reference) = file.get("ref") {
        return require(is_ref(reference), "file spec ref must be sha256:<64hex>");
    }
    if let Some(text) = file.get("text") {
        return require(is_str(text), "file spec text must be a string");
    }
    if let Some(binding) = file.get("binding") {
        return require(is_str(binding), "file spec binding must be a string");
    }
    Err(Error::validation(
        "file spec must contain one of: ref, text, binding",
    ))
}

fn validate_expect(expect: Option<&Json>) -> Result<()> {
    let expect = mapping_or_empty(expect, "recipe.expect must be an object")?;
    for name in [
        "stdout_contains",
        "stderr_contains",
        "stdout_not_contains",
        "stderr_not_contains",
        "stdout_regex",
        "stderr_regex",
    ] {
        let message = format!("recipe.expect.{name} must be a string");
        if_present(expect, name, is_str, &message)?;
    }
    if_present(
        expect,
        "exit_code",
        is_int_or_bool,
        "recipe.expect.exit_code must be an int",
    )?;
    for name in ["files_exist", "files_not_exist"] {
        let message = format!("recipe.expect.{name} items must be strings");
        str_list(expect.get(name), &message)?;
    }
    Ok(())
}

fn validate_artifacts(artifacts: Option<&Json>) -> Result<()> {
    let artifacts = mapping_or_empty(artifacts, "recipe.artifacts must be an object")?;
    for artifact in artifacts.values() {
        let artifact = require_mapping(Some(artifact), "recipe.artifacts values must be objects")?;
        require_str(
            artifact.get("path"),
            "recipe.artifacts[*].path must be a string",
        )?;
        if_present(
            artifact,
            "max_bytes",
            is_positive_int,
            "recipe.artifacts[*].max_bytes must be a positive int",
        )?;
        if_present(
            artifact,
            "media_type",
            is_str,
            "recipe.artifacts[*].media_type must be a string",
        )?;
    }
    Ok(())
}

fn validate_hypothesis(object: &Map) -> Result<()> {
    require_str(
        object.get("hypothesis_id"),
        "hypothesis.hypothesis_id must be a string",
    )?;
    require_str(object.get("title"), "hypothesis.title must be a string")?;
    if_present(object, "kind", is_str, "hypothesis.kind must be a string")?;
    let statement = require_mapping(
        object.get("statement"),
        "hypothesis.statement must be an object",
    )?;
    for name in ["lang", "body"] {
        let message = format!("hypothesis.statement.{name} must be a string");
        require_str(statement.get(name), &message)?;
    }
    tags(
        object.get("tags"),
        "hypothesis.tags contains an invalid tag",
    )?;
    for name in ["domain_ref", "context_ref"] {
        let message = format!("hypothesis.{name} must be sha256:<64hex>");
        optional(object, name, is_ref, &message)?;
    }
    let checks = object.get("check_recipe_refs");
    let is_empty = list_or_empty(checks, "hypothesis.check_recipe_refs must be a list")?.is_empty();
    require(
        !is_empty,
        "hypothesis must include at least one check recipe (falsifiability gate)",
    )?;
    ref_list(
        checks,
        "hypothesis.check_recipe_refs must contain sha256:<64hex>",
    )?;
    Ok(())
}

fn validate_evidence(object: &Map) -> Result<()> {
    require_str(
        object.get("evidence_kind"),
        "evidence.evidence_kind must be a string",
    )?;
    require_ref(
        object.get("recipe_ref"),
        "evidence.recipe_ref must be sha256:<64hex>",
    )?;
    optional(
        object,
        "context_ref",
        is_ref,
        "evidence.context_ref must be sha256:<64hex>",
    )?;
    ref_list(
        object.get("subject_refs"),
        "evidence.subject_refs must contain sha256:<64hex>",
    )?;
    let result = mapping_or_empty(object.get("result"), "evidence.result must be an object")?;
    require_str(
        result.get("status"),
        "evidence.result.status must be a string",
    )?;
    optional(
        result,
        "exit_code",
        is_int_or_bool,
        "evidence.result.exit_code must be an int or null",
    )?;
    for name in ["stdout_ref", "stderr_ref"] {
        let message = format!("evidence.{name} must be sha256:<64hex>");
        require(truthy(object, name).is_none_or(is_ref), &message)?;
    }
    for output in list_or_empty(object.get("outputs"), "evidence.outputs must be a list")? {
        let output = require_mapping(Some(output), "evidence.outputs items must be objects")?;
        require_str(
            output.get("name"),
            "evidence.outputs[*].name must be a string",
        )?;
        require_ref(
            output.get("ref"),
            "evidence.outputs[*].ref must be sha256:<64hex>",
        )?;
    }
    str_list(object.get("argv"), "evidence.argv items must be strings")?;
    if_present(
        object,
        "duration_ms",
        is_nonnegative_int,
        "evidence.duration_ms must be an int >= 0",
    )?;
    for name in ["stdout_truncated", "stderr_truncated"] {
        let message = format!("evidence.{name} must be a bool");
        if_present(object, name, is_bool, &message)?;
    }
    validate_toolchain(truthy(object, "toolchain"))
}

fn validate_toolchain(toolchain: Option<&Json>) -> Result<()> {
    let toolchain = mapping_or_empty(toolchain, "evidence.toolchain must be an object")?;
    let executables = mapping_or_empty(
        toolchain.get("executables"),
        "evidence.toolchain.executables must be an object",
    )?;
    for executable in executables.values() {
        let executable = require_mapping(
            Some(executable),
            "evidence.toolchain.executables values must be objects",
        )?;
        require_str(
            executable.get("path"),
            "evidence.toolchain.executables[*].path must be a string",
        )?;
        require(
            truthy(executable, "sha256").is_none_or(is_ref),
            "evidence.toolchain.executables[*].sha256 must be sha256:<64hex>",
        )?;
    }
    Ok(())
}

fn validate_artifact(object: &Map) -> Result<()> {
    for name in ["name", "kind", "media_type"] {
        let message = format!("artifact.{name} must be a string");
        require_str(object.get(name), &message)?;
    }
    require_ref(
        object.get("blob_ref"),
        "artifact.blob_ref must be sha256:<64hex>",
    )?;
    Ok(())
}

fn validate_edge(object: &Map) -> Result<()> {
    let edge_type = require_str(object.get("edge_type"), "edge.edge_type must be a string")?;
    one_of(edge_type, &EDGE_TYPES, "edge.edge_type")?;
    for name in ["from_ref", "to_ref"] {
        let message = format!("edge.{name} must be sha256:<64hex>");
        require_ref(object.get(name), &message)?;
    }
    optional(
        object,
        "context_ref",
        is_ref,
        "edge.context_ref must be sha256:<64hex>",
    )?;
    if edge_type == "semantic" {
        validate_semantic_edge(object)?;
    }
    ref_list(
        object.get("evidence_refs"),
        "edge.evidence_refs must contain sha256:<64hex>",
    )?;
    Ok(())
}

fn validate_semantic_edge(object: &Map) -> Result<()> {
    let tag = require_str(
        object.get("tag"),
        "edge.tag must be a string for semantic edges",
    )?;
    one_of(tag, &SEMANTIC_TAGS, "edge.tag")?;
    let obligations = object.get("obligations");
    for obligation in list_or_empty(obligations, "edge.obligations must be a list")? {
        let obligation =
            require_mapping(Some(obligation), "edge.obligations items must be objects")?;
        require_str(
            obligation.get("obligation_id"),
            "obligation.obligation_id must be a string",
        )?;
        require_ref(
            obligation.get("recipe_ref"),
            "obligation.recipe_ref must be sha256:<64hex>",
        )?;
    }
    Ok(())
}

fn validate_checkpoint(object: &Map) -> Result<()> {
    require_str(
        object.get("created_at"),
        "checkpoint.created_at must be a string",
    )?;
    let log_head = object.get("log_head");
    if !require_str(log_head, "checkpoint.log_head must be a string")?.is_empty() {
        require_ref(log_head, "checkpoint.log_head must be sha256:<64hex>")?;
    }
    require(
        object.get("event_count").is_some_and(is_int_or_bool),
        "checkpoint.event_count must be an int",
    )
}

fn validate_truth_certificate(object: &Map) -> Result<()> {
    require_str(
        object.get("certificate_id"),
        "truth certificate certificate_id must be a string",
    )?;
    let kind = require_str(
        object.get("certificate_kind"),
        "truth certificate certificate_kind must be a string",
    )?;
    one_of(
        kind,
        &TRUTH_CERTIFICATE_KINDS,
        "truth certificate certificate_kind",
    )?;
    require_ref(
        object.get("claim_ref"),
        "truth certificate claim_ref must be sha256:<64hex>",
    )?;
    optional(
        object,
        "context_ref",
        is_ref,
        "truth certificate context_ref must be sha256:<64hex>",
    )?;
    require_ref(
        object.get("verifier_ref"),
        "truth certificate verifier_ref must be sha256:<64hex>",
    )?;
    optional(
        object,
        "recipe_ref",
        is_ref,
        "truth certificate recipe_ref must be sha256:<64hex>",
    )?;
    let evidence = ref_list(
        object.get("evidence_refs"),
        "truth certificate evidence_refs must contain sha256:<64hex>",
    )?;
    require(
        !evidence.is_empty(),
        "truth certificate evidence_refs must be non-empty",
    )?;
    ref_list(
        object.get("artifact_refs"),
        "truth certificate artifact_refs must contain sha256:<64hex>",
    )?;
    let result = require_mapping(
        object.get("verifier_result"),
        "truth certificate verifier_result must be an object",
    )?;
    require(
        result.get("accepted").and_then(Json::as_bool) == Some(true),
        "truth certificate verifier_result.accepted must be true",
    )?;
    let status = require_str(
        result.get("status"),
        "truth certificate verifier_result.status must be a string",
    )?;
    one_of(
        status,
        &TRUTH_CERTIFICATE_STATUSES,
        "truth certificate verifier_result.status",
    )?;
    str_list(
        object.get("signatures"),
        "truth certificate signatures items must be strings",
    )?;
    truth_boundary(object, "truth certificate", "verifier_checked_certificate")
}

/// Every object that could be mistaken for the truth of a claim says what it is instead.
fn truth_boundary(object: &Map, kind: &str, boundary: &str) -> Result<()> {
    require(
        object.get("truth_boundary").and_then(Json::as_str) == Some(boundary),
        &format!("{kind} truth_boundary must be {boundary}"),
    )
}

fn validate_market_work_order(object: &Map) -> Result<()> {
    let task_type = require_str(
        object.get("task_type"),
        "market work order task_type must be a string",
    )?;
    one_of(task_type, &MARKET_TASK_TYPES, "market work order task_type")?;
    require_ref(
        object.get("claim_ref"),
        "market work order claim_ref must be sha256:<64hex>",
    )?;
    optional(
        object,
        "context_ref",
        is_ref,
        "market work order context_ref must be sha256:<64hex>",
    )?;
    for name in ["accepted_recipe_refs", "accepted_verifier_refs"] {
        let message = format!("market work order {name} must contain sha256:<64hex>");
        ref_list(object.get(name), &message)?;
    }
    for name in ["max_payout", "min_bond", "deadline"] {
        let message = format!("market work order {name} must be a string");
        require_str(object.get(name), &message)?;
    }
    if let Some(condition) = object.get("payout_condition") {
        let condition = require_str(
            Some(condition),
            "market work order payout_condition must be a string",
        )?;
        one_of(
            condition,
            &PAYOUT_CONDITIONS,
            "market work order payout_condition",
        )?;
    }
    require(
        object
            .get("challenge_window_seconds")
            .is_some_and(is_nonnegative_int),
        "market work order challenge_window_seconds must be an int >= 0",
    )?;
    let scoring = mapping_or_empty(
        object.get("scoring"),
        "market work order scoring must be an object",
    )?;
    require(
        scoring.values().all(is_nonnegative_number),
        "market work order scoring values must be numbers >= 0",
    )
}

fn validate_market_resource_budget(object: &Map) -> Result<()> {
    require_str(
        object.get("budget_id"),
        "market resource budget budget_id must be a string",
    )?;
    optional(
        object,
        "work_order_ref",
        is_ref,
        "market resource budget work_order_ref must be sha256:<64hex>",
    )?;
    require_str(
        object.get("payer_ref"),
        "market resource budget payer_ref must be a string",
    )?;
    let assets = str_list(
        object.get("settlement_assets"),
        "market resource budget settlement_assets items must be strings",
    )?;
    require(
        !assets.is_empty(),
        "market resource budget settlement_assets must be non-empty",
    )?;
    let limits = require_mapping(
        object.get("limits"),
        "market resource budget limits must be an object",
    )?;
    require(
        !limits.is_empty(),
        "market resource budget limits must be non-empty",
    )?;
    for (name, value) in limits {
        one_of(
            name,
            &RESOURCE_LIMIT_KEYS,
            "market resource budget limits keys",
        )?;
        require(
            is_str(value),
            "market resource budget limits values must be strings",
        )?;
    }
    let paths = list_or_empty(
        object.get("access_paths"),
        "market resource budget access_paths must be a list",
    )?;
    require(
        !paths.is_empty(),
        "market resource budget access_paths must be non-empty",
    )?;
    for path in paths {
        let path = require_str(
            Some(path),
            "market resource budget access_paths items must be strings",
        )?;
        one_of(
            path,
            &MARKET_ACCESS_PATHS,
            "market resource budget access_paths",
        )?;
    }
    let policy = mapping_or_empty(
        object.get("model_policy"),
        "market resource budget model_policy must be an object",
    )?;
    if_present(
        policy,
        "cheap_model_first",
        is_bool,
        "market resource budget model_policy.cheap_model_first must be a bool",
    )?;
    if_present(
        policy,
        "max_paid_escalations",
        is_nonnegative_int,
        "market resource budget model_policy.max_paid_escalations must be an int >= 0",
    )?;
    truth_boundary(object, "market resource budget", "resource_funding_only")
}

pub(crate) fn validate_score_event(object: &Map) -> Result<()> {
    for name in ["event_id", "agent_ref"] {
        let message = format!("score event {name} must be a string");
        require_str(object.get(name), &message)?;
    }
    for (name, kinds) in [
        ("event_kind", &SCORE_EVENT_KINDS[..]),
        ("point_kind", &POINT_KINDS),
    ] {
        let field = format!("score event {name}");
        let kind = require_str(object.get(name), &format!("{field} must be a string"))?;
        one_of(kind, kinds, &field)?;
    }
    require(
        object.get("point_delta").and_then(Json::as_int).is_some(),
        "score event point_delta must be an int",
    )?;
    require_ref(
        object.get("subject_ref"),
        "score event subject_ref must be sha256:<64hex>",
    )?;
    optional(
        object,
        "domain_ref",
        is_ref,
        "score event domain_ref must be sha256:<64hex>",
    )?;
    let evidence = ref_list(
        object.get("evidence_refs"),
        "score event evidence_refs must contain sha256:<64hex>",
    )?;
    require(
        !evidence.is_empty(),
        "score event evidence_refs must be non-empty",
    )?;
    optional(
        object,
        "token_reward",
        is_str,
        "score event token_reward must be a string",
    )?;
    let anti_abuse = mapping_or_empty(
        object.get("anti_abuse"),
        "score event anti_abuse must be an object",
    )?;
    if_present(
        anti_abuse,
        "verifier_required",
        is_bool,
        "score event anti_abuse.verifier_required must be a bool",
    )?;
    if_present(
        anti_abuse,
        "sybil_risk",
        is_nonnegative_number,
        "score event anti_abuse.sybil_risk must be a number >= 0",
    )?;
    truth_boundary(object, "score event", "gamification_only")
}

fn validate_quest(object: &Map) -> Result<()> {
    for name in ["quest_id", "title"] {
        let message = format!("quest {name} must be a string");
        require_str(object.get(name), &message)?;
    }
    let quest_type = require_str(
        object.get("quest_type"),
        "quest quest_type must be a string",
    )?;
    one_of(quest_type, &QUEST_TYPES, "quest quest_type")?;
    optional(
        object,
        "domain_ref",
        is_ref,
        "quest domain_ref must be sha256:<64hex>",
    )?;
    let objective = require_mapping(object.get("objective"), "quest objective must be an object")?;
    require_str(
        objective.get("summary"),
        "quest objective.summary must be a string",
    )?;
    optional(
        objective,
        "target_ref",
        is_ref,
        "quest objective.target_ref must be sha256:<64hex>",
    )?;
    let kinds = list_or_empty(
        object.get("accepted_event_kinds"),
        "quest accepted_event_kinds must be a list",
    )?;
    require(
        !kinds.is_empty(),
        "quest accepted_event_kinds must be non-empty",
    )?;
    for kind in kinds {
        let kind = require_str(
            Some(kind),
            "quest accepted_event_kinds items must be strings",
        )?;
        one_of(kind, &SCORE_EVENT_KINDS, "quest accepted_event_kinds")?;
    }
    validate_quest_rewards(object.get("rewards"))?;
    validate_quest_completion(object.get("completion"))?;
    validate_quest_anti_abuse(object.get("anti_abuse"))?;
    truth_boundary(object, "quest", "gamification_only")
}

fn validate_quest_rewards(rewards: Option<&Json>) -> Result<()> {
    let rewards = mapping_or_empty(rewards, "quest rewards must be an object")?;
    let points = mapping_or_empty(
        rewards.get("points"),
        "quest rewards.points must be an object",
    )?;
    require(!points.is_empty(), "quest rewards.points must be non-empty")?;
    for (kind, value) in points {
        one_of(kind, &POINT_KINDS, "quest rewards.points keys")?;
        require(
            is_nonnegative_int(value),
            "quest rewards.points values must be ints >= 0",
        )?;
    }
    optional(
        rewards,
        "token_budget_ref",
        is_ref,
        "quest rewards.token_budget_ref must be sha256:<64hex>",
    )
}

fn validate_quest_completion(completion: Option<&Json>) -> Result<()> {
    let completion = mapping_or_empty(completion, "quest completion must be an object")?;
    if_present(
        completion,
        "required_evidence_count",
        is_positive_int,
        "quest completion.required_evidence_count must be an int > 0",
    )?;
    optional(
        completion,
        "deadline",
        is_str,
        "quest completion.deadline must be a string",
    )
}

fn validate_quest_anti_abuse(anti_abuse: Option<&Json>) -> Result<()> {
    let anti_abuse = mapping_or_empty(anti_abuse, "quest anti_abuse must be an object")?;
    if_present(
        anti_abuse,
        "max_rewards_per_agent",
        is_positive_int,
        "quest anti_abuse.max_rewards_per_agent must be an int > 0",
    )?;
    if_present(
        anti_abuse,
        "requires_independent_reproduction",
        is_bool,
        "quest anti_abuse.requires_independent_reproduction must be a bool",
    )
}
