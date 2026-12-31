//! The objects that record one run of a recipe: evidence, a counterexample and a truth edge.

use crate::check::RunIntent;
use crate::codec::{canonical_json_bytes, sha256_bytes};
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::object;
use crate::refs::is_ref;
use crate::result::Reject;
use crate::values::freeze_json;

pub use crate::refs::CheckStatus as ExecutionStatus;

/// A file that the run left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFields {
    pub name: String,
    pub blob_ref: String,
    pub byte_size: u64,
    pub truncated: bool,
    pub path: String,
    pub media_type: String,
}

/// [`OutputFields`] without empty texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedOutput(OutputFields);

impl CapturedOutput {
    pub fn new(output: OutputFields) -> Result<Self> {
        require_texts(&[
            ("name", &output.name),
            ("ref", &output.blob_ref),
            ("path", &output.path),
            ("media_type", &output.media_type),
        ])?;
        Ok(Self(output))
    }

    #[must_use]
    pub const fn fields(&self) -> &OutputFields {
        &self.0
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "bytes" => self.0.byte_size,
            "media_type" => &self.0.media_type,
            "name" => &self.0.name,
            "path" => &self.0.path,
            "ref" => &self.0.blob_ref,
            "truncated" => self.0.truncated,
        }
    }
}

/// What the shell observed: its clock, the process, the toolchain and the refs of the stored bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionFields {
    pub intent: RunIntent,
    pub recipe_ref: String,
    pub hypothesis_ref: String,
    pub context_ref: Option<String>,
    pub created_at: String,
    pub status: ExecutionStatus,
    pub reason: String,
    pub exit_code: Option<i64>,
    /// Empty when the process wrote nothing.
    pub stdout_ref: String,
    pub stderr_ref: String,
    pub outputs: Vec<CapturedOutput>,
    pub toolchain: Map,
    pub duration_ms: u64,
    pub argv: Vec<String>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
}

/// [`ExecutionFields`] without empty texts, and with a toolchain that has a canonical form.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckExecution(ExecutionFields);

impl CheckExecution {
    pub fn new(execution: ExecutionFields) -> Result<Self> {
        freeze_json(&Json::Object(execution.toolchain.clone()))?;
        require_texts(&[
            ("recipe_ref", &execution.recipe_ref),
            ("hypothesis_ref", &execution.hypothesis_ref),
            ("created_at", &execution.created_at),
            ("reason", &execution.reason),
        ])?;
        Ok(Self(execution))
    }

    #[must_use]
    pub const fn fields(&self) -> &ExecutionFields {
        &self.0
    }
}

fn require_texts(fields: &[(&str, &String)]) -> Result<()> {
    match fields.iter().find(|(_, text)| text.is_empty()) {
        Some((field, _)) => Err(Error::wrong_type(format!(
            "{field} must be a non-empty string"
        ))),
        None => Ok(()),
    }
}

/// Everything one commit has to publish together.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedCheckObjects {
    pub objects: Vec<Json>,
    pub evidence_ref: String,
    pub artifact_ref: Option<String>,
    pub edge_ref: Option<String>,
}

pub fn object_ref(value: &Json) -> Result<String> {
    Ok(sha256_bytes(&canonical_json_bytes(value)?))
}

/// The outer error is for a toolchain that nests as deep as a value may, so that no evidence can hold it.
pub fn plan_check_objects(
    execution: &CheckExecution,
) -> Result<std::result::Result<PlannedCheckObjects, Reject>> {
    let run = &execution.0;
    if let Err(reject) = check_refs(run) {
        return Ok(Err(reject));
    }

    let (evidence, evidence_ref) = identified(evidence(run))?;
    let mut planned = PlannedCheckObjects {
        objects: vec![evidence],
        evidence_ref,
        artifact_ref: None,
        edge_ref: None,
    };
    if run.status != ExecutionStatus::Pass {
        return Ok(Ok(planned));
    }
    if let (RunIntent::Refute, Some(first)) = (run.intent, run.outputs.first()) {
        let (artifact, artifact_ref) = identified(counterexample(first))?;
        planned.objects.push(artifact);
        planned.artifact_ref = Some(artifact_ref);
    }
    let (edge, edge_ref) = identified(edge(run, &planned))?;
    planned.objects.push(edge);
    planned.edge_ref = Some(edge_ref);
    Ok(Ok(planned))
}

fn check_refs(run: &ExecutionFields) -> std::result::Result<(), Reject> {
    let refused = |field: String, reason: &str| {
        Err(Reject::new("INVALID_CHECK_EXECUTION")
            .with("field", field)
            .with("reason", reason))
    };
    for (field, value) in [
        ("recipe_ref", &run.recipe_ref),
        ("hypothesis_ref", &run.hypothesis_ref),
    ] {
        if !is_ref(value) {
            return refused(field.to_owned(), "must be sha256:<64hex>");
        }
    }
    if !run.context_ref.as_deref().is_none_or(is_ref) {
        return refused("context_ref".to_owned(), "must be null or sha256:<64hex>");
    }
    for (field, value) in streams(run) {
        if !value.is_empty() && !is_ref(value) {
            return refused(field.to_owned(), "must be empty or sha256:<64hex>");
        }
    }
    match run
        .outputs
        .iter()
        .position(|output| !is_ref(&output.0.blob_ref))
    {
        Some(index) => refused(format!("outputs[{index}].ref"), "must be sha256:<64hex>"),
        None => Ok(()),
    }
}

/// The value with sorted keys, and its content address.
fn identified(value: Json) -> Result<(Json, String)> {
    let value = freeze_json(&value)?;
    let reference = object_ref(&value)?;
    Ok((value, reference))
}

fn evidence(run: &ExecutionFields) -> Json {
    let outputs: Vec<Json> = run.outputs.iter().map(CapturedOutput::as_json).collect();
    let mut evidence = object! {
        "schema" => "popperpad/evidence/v1",
        "evidence_kind" => "check",
        "created_at" => &run.created_at,
        "recipe_ref" => &run.recipe_ref,
        "context_ref" => run.context_ref.clone(),
        "subject_refs" => vec![&run.hypothesis_ref],
        "result" => object! {
            "status" => run.status.as_str().to_lowercase(),
            "exit_code" => run.exit_code,
        },
        "reason" => &run.reason,
        "toolchain" => run.toolchain.clone(),
        "duration_ms" => run.duration_ms,
        "argv" => run.argv.clone(),
        "stdout_truncated" => run.stdout_truncated,
        "stderr_truncated" => run.stderr_truncated,
        "outputs" => outputs,
    };
    if let Json::Object(fields) = &mut evidence {
        for (field, reference) in streams(run) {
            if !reference.is_empty() {
                fields.insert(field.to_owned(), reference.into());
            }
        }
    }
    evidence
}

fn streams(run: &ExecutionFields) -> [(&'static str, &String); 2] {
    [
        ("stdout_ref", &run.stdout_ref),
        ("stderr_ref", &run.stderr_ref),
    ]
}

fn counterexample(output: &CapturedOutput) -> Json {
    object! {
        "schema" => "popperpad/artifact/v1",
        "name" => &output.0.name,
        "kind" => "counterexample",
        "media_type" => &output.0.media_type,
        "blob_ref" => &output.0.blob_ref,
    }
}

/// The edge starts at the counterexample if there is one, and otherwise at the evidence.
fn edge(run: &ExecutionFields, planned: &PlannedCheckObjects) -> Json {
    let edge_type = match run.intent {
        RunIntent::Prove => "supports",
        RunIntent::Refute => "refutes",
    };
    let from_ref = planned
        .artifact_ref
        .as_ref()
        .unwrap_or(&planned.evidence_ref);
    object! {
        "schema" => "popperpad/edge/v1",
        "edge_type" => edge_type,
        "from_ref" => from_ref,
        "to_ref" => &run.hypothesis_ref,
        "context_ref" => run.context_ref.clone(),
        "evidence_refs" => vec![&planned.evidence_ref],
    }
}
