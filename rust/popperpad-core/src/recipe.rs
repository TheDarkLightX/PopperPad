//! What a recipe asks the shell to do, and whether a process did what the recipe expects.
//!
//! Recipes hold patterns in the dialect of Python's `re` module. No engine for it belongs to this crate, so the two
//! functions here stop at a pattern and say what they need to know. The shell finds out and calls again with the
//! answers so far. Patterns are asked for in the reference's order, and only when everything before them holds.

use crate::error::Error;
use crate::json::{Json, Map};
use crate::refs::{closed_text, CheckStatus};
use crate::result::Reject;
use num_bigint::BigInt;
use num_traits::Signed;
use std::collections::{BTreeMap, BTreeSet};
use std::slice::Iter;

closed_text!(
    /// Where bytes for the process come from: the store, the recipe itself or the caller's bindings.
    InputKind { Ref = "ref", Text = "text", Binding = "binding" }
);

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InputSpec {
    pub kind: InputKind,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ArtifactPlan {
    pub path: String,
    pub max_bytes: Option<BigInt>,
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Expectations {
    pub exit_code: BigInt,
    pub stdout_contains: Option<String>,
    pub stderr_contains: Option<String>,
    pub stdout_not_contains: Option<String>,
    pub stderr_not_contains: Option<String>,
    pub stdout_regex: Option<String>,
    pub stderr_regex: Option<String>,
    pub files_exist: Vec<String>,
    pub files_not_exist: Vec<String>,
}

/// The parts of a recipe the shell carries out. Only [`plan_recipe`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecipePlan {
    pub argv: Vec<String>,
    pub timeout_ms: BigInt,
    pub max_output_bytes: BigInt,
    pub max_capture_bytes: BigInt,
    pub expectations: Expectations,
    pub capture_paths: Vec<String>,
    pub artifacts: BTreeMap<String, ArtifactPlan>,
    pub stdin: Option<InputSpec>,
    /// `None` removes the variable.
    pub env: BTreeMap<String, Option<String>>,
    pub files: BTreeMap<String, InputSpec>,
    pub requires: Vec<String>,
    pub requires_paths: Vec<String>,
}

/// Whether Python's `re.compile` takes a pattern, and otherwise its error text.
pub type Compiled = std::result::Result<(), String>;

/// Why there is no plan.
#[derive(Debug, Clone, PartialEq)]
pub enum NoPlan {
    Rejected(Reject),
    /// The reference raises this instead of rejecting the recipe.
    Failed(Error),
    /// Call again with the answer for this pattern added to `compiled`.
    Compile(String),
}

impl From<Reject> for NoPlan {
    fn from(reject: Reject) -> Self {
        Self::Rejected(reject)
    }
}

impl From<Error> for NoPlan {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

type Checked<T> = std::result::Result<T, Reject>;
type Planned<T> = std::result::Result<T, NoPlan>;

/// `compiled` answers each [`NoPlan::Compile`] so far, in order.
pub fn plan_recipe(recipe: &Json, compiled: &[Compiled]) -> Planned<RecipePlan> {
    let recipe = recipe
        .as_object()
        .ok_or_else(|| invalid("recipe", "must be an object"))?;
    let argv = strings(recipe.get("argv"), "argv")?;
    if argv.is_empty() {
        return Err(invalid("argv", "must be non-empty").into());
    }
    let limit = |field: &str, default: u32| -> Checked<BigInt> {
        let value = positive(recipe.get(field), field)?;
        Ok(value.unwrap_or_else(|| default.into()))
    };
    let paths = |field: &str| -> Checked<Vec<String>> {
        normalized(&strings(recipe.get(field), field)?, field)
    };
    // The fields stand in the order in which the reference checks them.
    Ok(RecipePlan {
        argv,
        timeout_ms: limit("timeout_ms", 30_000)?,
        max_output_bytes: limit("max_output_bytes", 65_536)?,
        max_capture_bytes: limit("max_capture_bytes", 1_048_576)?,
        expectations: expectations(recipe.get("expect"), compiled)?,
        capture_paths: paths("capture_paths")?,
        files: files(entries(recipe, "files")?)?,
        stdin: match recipe.get("stdin") {
            None | Some(Json::Null) => None,
            Some(value) => Some(input_spec(value, "stdin")?),
        },
        env: env(entries(recipe, "env")?)?,
        artifacts: artifacts(entries(recipe, "artifacts")?)?,
        requires: strings(recipe.get("requires"), "requires")?,
        requires_paths: strings(recipe.get("requires_paths"), "requires_paths")?,
    })
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> Reject {
    Reject::new("INVALID_RECIPE")
        .with("field", field.into())
        .with("reason", reason.into())
}

fn positive(value: Option<&Json>, field: &str) -> Checked<Option<BigInt>> {
    match value {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Int(number)) if number.is_positive() => Ok(Some(number.clone())),
        Some(_) => Err(invalid(field, "must be a positive integer")),
    }
}

fn strings(value: Option<&Json>, field: &str) -> Checked<Vec<String>> {
    match value {
        None | Some(Json::Null) => Ok(Vec::new()),
        Some(Json::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(|| invalid(field, "must contain only strings")),
        Some(_) => Err(invalid(field, "must be an array of strings")),
    }
}

/// The entries of an object. Every false value counts as an empty one.
fn entries<'a>(
    recipe: &'a Map,
    field: &str,
) -> Checked<impl Iterator<Item = (&'a String, &'a Json)>> {
    let map = match recipe.get(field) {
        Some(Json::Object(map)) => Some(map),
        Some(value) if value.is_truthy() => return Err(invalid(field, "must be an object")),
        _ => None,
    };
    Ok(map.into_iter().flatten())
}

fn normalized(paths: &[String], field: &str) -> Checked<Vec<String>> {
    paths
        .iter()
        .enumerate()
        .map(|(index, path)| normalize_relative_path(path, &format!("{field}[{index}]")))
        .collect()
}

pub fn normalize_relative_path(path: &str, field: &str) -> Checked<String> {
    let path = path.trim_matches(is_python_space).replace('\\', "/");
    if path.is_empty() {
        return Err(invalid(field, "must be a non-empty relative path"));
    }
    if path.starts_with('/') || path.split('/').any(|part| part == "..") {
        return Err(invalid(field, "must not be absolute or contain '..'"));
    }
    Ok(path)
}

/// Python's `str.isspace` also counts the four separators of ASCII.
fn is_python_space(character: char) -> bool {
    character.is_whitespace() || matches!(character, '\x1c'..='\x1f')
}

fn expectations(value: Option<&Json>, compiled: &[Compiled]) -> Planned<Expectations> {
    let empty = Map::new();
    let expect = match value {
        None | Some(Json::Null) => &empty,
        Some(Json::Object(expect)) => expect,
        Some(_) => return Err(invalid("expect", "must be an object").into()),
    };
    let exit_code = match expect.get("exit_code") {
        None => BigInt::ZERO,
        Some(Json::Int(code)) => code.clone(),
        Some(_) => return Err(invalid("expect.exit_code", "must be an integer").into()),
    };
    let mut compiled = compiled.iter();
    let mut expectations = Expectations {
        exit_code,
        stdout_contains: text(expect, "stdout_contains")?,
        stderr_contains: text(expect, "stderr_contains")?,
        stdout_not_contains: text(expect, "stdout_not_contains")?,
        stderr_not_contains: text(expect, "stderr_not_contains")?,
        stdout_regex: pattern(expect, "stdout_regex", &mut compiled)?,
        stderr_regex: pattern(expect, "stderr_regex", &mut compiled)?,
        files_exist: strings(expect.get("files_exist"), "expect.files_exist")?,
        files_not_exist: strings(expect.get("files_not_exist"), "expect.files_not_exist")?,
    };
    expectations.files_exist = normalized(&expectations.files_exist, "expect.files_exist")?;
    expectations.files_not_exist =
        normalized(&expectations.files_not_exist, "expect.files_not_exist")?;
    Ok(expectations)
}

fn text(expect: &Map, key: &str) -> Checked<Option<String>> {
    match expect.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Str(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid(format!("expect.{key}"), "must be a string")),
    }
}

fn pattern(expect: &Map, key: &str, compiled: &mut Iter<'_, Compiled>) -> Planned<Option<String>> {
    let Some(pattern) = text(expect, key)? else {
        return Ok(None);
    };
    match compiled.next() {
        None => Err(NoPlan::Compile(pattern)),
        Some(Ok(())) => Ok(Some(pattern)),
        Some(Err(problem)) => {
            Err(invalid(format!("expect.{key}"), format!("invalid regex: {problem}")).into())
        }
    }
}

fn input_spec(value: &Json, field: &str) -> Planned<InputSpec> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid(field, "must be an object"))?;
    let mut present = InputKind::ALL
        .iter()
        .filter_map(|kind| Some((*kind, object.get(kind.as_str())?)));
    let (Some((kind, value)), None) = (present.next(), present.next()) else {
        return Err(invalid(field, "must contain exactly one of ref, text, binding").into());
    };
    let value = value
        .as_str()
        .ok_or_else(|| invalid(format!("{field}.{}", kind.as_str()), "must be a string"))?;
    if value.is_empty() {
        return Err(Error::wrong_type("value must be a non-empty string").into());
    }
    Ok(InputSpec {
        kind,
        value: value.to_owned(),
    })
}

fn files<'a>(
    entries: impl Iterator<Item = (&'a String, &'a Json)>,
) -> Planned<BTreeMap<String, InputSpec>> {
    let mut files = BTreeMap::new();
    for (name, value) in entries {
        let field = format!("files.{name}");
        let path = normalize_relative_path(name, &field)?;
        if files.contains_key(&path) {
            return Err(invalid(field, "duplicates a normalized file path").into());
        }
        files.insert(path, input_spec(value, &field)?);
    }
    Ok(files)
}

fn env<'a>(
    entries: impl Iterator<Item = (&'a String, &'a Json)>,
) -> Checked<BTreeMap<String, Option<String>>> {
    entries
        .map(|(name, value)| match value {
            _ if name.is_empty() => Err(invalid("env", "keys must be non-empty strings")),
            Json::Null => Ok((name.clone(), None)),
            Json::Str(text) => Ok((name.clone(), Some(text.clone()))),
            _ => Err(invalid(format!("env.{name}"), "must be a string or null")),
        })
        .collect()
}

fn artifacts<'a>(
    entries: impl Iterator<Item = (&'a String, &'a Json)>,
) -> Checked<BTreeMap<String, ArtifactPlan>> {
    entries
        .map(|(id, value)| {
            if id.is_empty() {
                return Err(invalid("artifacts", "keys must be non-empty strings"));
            }
            Ok((id.clone(), artifact(value, &format!("artifacts.{id}"))?))
        })
        .collect()
}

fn artifact(value: &Json, field: &str) -> Checked<ArtifactPlan> {
    let artifact = value
        .as_object()
        .ok_or_else(|| invalid(field, "must be an object"))?;
    let path = artifact.get("path").and_then(Json::as_str);
    Ok(ArtifactPlan {
        path: normalize_relative_path(path.unwrap_or_default(), &format!("{field}.path"))?,
        max_bytes: positive(artifact.get("max_bytes"), &format!("{field}.max_bytes"))?,
        media_type: match artifact.get("media_type") {
            None => "application/octet-stream".to_owned(),
            Some(Json::Str(text)) if !text.is_empty() => text.clone(),
            Some(_) => return Err(invalid(format!("{field}.media_type"), "must be a string")),
        },
    })
}

/// What a finished process left behind. A text that was cut holds only the first part of the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessObservation {
    pub exit_code: i64,
    pub stdout_text: String,
    pub stderr_text: String,
    /// Those of the expected paths that exist.
    pub existing_paths: BTreeSet<String>,
    pub stdout_cut: bool,
    pub stderr_cut: bool,
}

/// [`CheckStatus::Pass`] or [`CheckStatus::Fail`], with the first expectation that does not hold, whatever followed the
/// part of the output that was kept. Otherwise [`CheckStatus::Error`], with the first that only the rest can decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeEvaluation {
    pub status: CheckStatus,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evaluation<'a> {
    Done(RecipeEvaluation),
    /// Call again with whether Python's `re.search` finds the pattern in the text added to `found`.
    Search {
        pattern: &'a str,
        text: &'a str,
    },
}

/// `found` answers each [`Evaluation::Search`] so far, in order.
#[must_use]
pub fn evaluate_observation<'a>(
    plan: &'a RecipePlan,
    observation: &'a ProcessObservation,
    found: &[bool],
) -> Evaluation<'a> {
    let done = |status, reason| Evaluation::Done(RecipeEvaluation { status, reason });
    let fail = |reason| done(CheckStatus::Fail, reason);
    let expected = &plan.expectations;
    let stdout = (&observation.stdout_text, observation.stdout_cut);
    let stderr = (&observation.stderr_text, observation.stderr_cut);
    let mut undecided = None;

    if expected.exit_code != BigInt::from(observation.exit_code) {
        return fail(format!(
            "exit_code {} != {}",
            observation.exit_code, expected.exit_code
        ));
    }
    for (needle, (text, cut), wanted, label) in [
        (&expected.stdout_contains, stdout, true, "stdout_contains"),
        (&expected.stderr_contains, stderr, true, "stderr_contains"),
        (
            &expected.stdout_not_contains,
            stdout,
            false,
            "stdout_not_contains",
        ),
        (
            &expected.stderr_not_contains,
            stderr,
            false,
            "stderr_not_contains",
        ),
    ] {
        let Some(needle) = needle else { continue };
        let present = text.contains(needle);
        if cut && !present {
            undecided.get_or_insert(label);
        } else if present != wanted {
            return fail(format!("{label} mismatch"));
        }
    }
    let mut found = found.iter();
    for (pattern, (text, cut), label) in [
        (&expected.stdout_regex, stdout, "stdout_regex"),
        (&expected.stderr_regex, stderr, "stderr_regex"),
    ] {
        let Some(pattern) = pattern else { continue };
        if cut {
            // `$`, `\b` and lookahead can change their mind when more text follows, so even a match decides nothing.
            undecided.get_or_insert(label);
            continue;
        }
        match found.next() {
            None => return Evaluation::Search { pattern, text },
            Some(true) => {}
            Some(false) => return fail(format!("{label} mismatch")),
        }
    }
    for (paths, wanted, label) in [
        (&expected.files_exist, true, "files_exist"),
        (&expected.files_not_exist, false, "files_not_exist"),
    ] {
        let exists = |path: &&String| observation.existing_paths.contains(*path);
        if let Some(path) = paths.iter().find(|path| exists(path) != wanted) {
            return fail(format!("{label} mismatch: {path}"));
        }
    }
    match undecided {
        Some(label) => done(
            CheckStatus::Error,
            format!(
                "{label} undecided: output was cut after {} bytes (max_output_bytes)",
                plan.max_output_bytes
            ),
        ),
        None => done(CheckStatus::Pass, "pass".to_owned()),
    }
}
