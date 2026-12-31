use crate::arguments::{list, texts};
use crate::{rejected, text, Answer};
use popperpad_core::recipe::{
    evaluate_observation, normalize_relative_path, plan_recipe, ArtifactPlan, Compiled, Evaluation,
    Expectations, InputSpec, NoPlan, ProcessObservation, RecipePlan,
};
use popperpad_core::result::Reject;
use popperpad_core::{object, Error, Json, Map};
use std::collections::BTreeMap;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    match call {
        "normalize_relative_path" => {
            let path = arguments[0].as_str().unwrap_or_default();
            let normalized = normalize_relative_path(path, text(&arguments[1]));
            Ok(normalized.map_or_else(rejected, Json::from))
        }
        "plan_recipe" => {
            let (planned, asked) = plan(&arguments[0], &arguments[1])?;
            let result = planned.map_or_else(rejected, |plan| shown_plan(&plan));
            Ok(object! {"asked" => asked, "result" => result})
        }
        "evaluate_observation" => evaluate(&arguments[0], &arguments[1], &arguments[2]),
        _ => panic!("no such call: recipe.{call}"),
    }
}

/// The loop of the shell, with the answers of Python's `re` that came with the call.
fn plan(recipe: &Json, engine: &Json) -> Result<(Result<RecipePlan, Reject>, Vec<Json>), Error> {
    let mut asked = Vec::new();
    let mut compiled: Vec<Compiled> = Vec::new();
    loop {
        let pattern = match plan_recipe(recipe, &compiled) {
            Ok(plan) => return Ok((Ok(plan), asked)),
            Err(NoPlan::Rejected(reject)) => return Ok((Err(reject), asked)),
            Err(NoPlan::Failed(error)) => return Err(error),
            Err(NoPlan::Compile(pattern)) => pattern,
        };
        asked.push(vec!["compile", pattern.as_str()].into());
        let answers = engine.get("compile").expect("answers for patterns");
        let answer = answers.get(&pattern).expect("an answer for the pattern");
        if let Some(problem) = answer.get("raised") {
            return Err(Error::value(text(problem)));
        }
        compiled.push(match answer.get("refused") {
            Some(problem) => Err(text(problem).to_owned()),
            None => Ok(()),
        });
    }
}

fn evaluate(recipe: &Json, observed: &Json, engine: &Json) -> Answer {
    let plan = plan(recipe, engine)?.0.expect("a valid recipe");
    let part = |name| observed.get(name).expect("a part of the observation");
    let observation = ProcessObservation {
        exit_code: i64::try_from(part("exit_code").as_int().expect("an integer"))
            .expect("an exit code"),
        stdout_text: text(part("stdout_text")).to_owned(),
        stderr_text: text(part("stderr_text")).to_owned(),
        existing_paths: texts(part("existing_paths")),
        stdout_cut: *part("stdout_cut") == Json::Bool(true),
        stderr_cut: *part("stderr_cut") == Json::Bool(true),
    };
    let mut asked: Vec<Json> = Vec::new();
    let mut found = Vec::new();
    loop {
        let (pattern, searched) = match evaluate_observation(&plan, &observation, &found) {
            Evaluation::Search { pattern, text } => (pattern, text),
            Evaluation::Done(evaluation) => {
                let status = evaluation.status.as_str();
                let result = object! {"status" => status, "reason" => evaluation.reason};
                return Ok(object! {"asked" => asked, "result" => result});
            }
        };
        asked.push(vec!["search", pattern, searched].into());
        let answers = list(engine.get("search").expect("answers for searches"));
        let answer = answers.iter().map(list).find(|answer| {
            answer[0].as_str() == Some(pattern) && answer[1].as_str() == Some(searched)
        });
        found.push(answer.expect("an answer for the search")[2] == Json::Bool(true));
    }
}

fn shown_plan(plan: &RecipePlan) -> Json {
    object! {
        "argv" => plan.argv.clone(),
        "timeout_ms" => plan.timeout_ms.clone(),
        "max_output_bytes" => plan.max_output_bytes.clone(),
        "max_capture_bytes" => plan.max_capture_bytes.clone(),
        "expectations" => shown_expectations(&plan.expectations),
        "capture_paths" => plan.capture_paths.clone(),
        "artifacts" => shown_map(&plan.artifacts, shown_artifact),
        "stdin" => plan.stdin.as_ref().map(shown_input),
        "env" => shown_map(&plan.env, |value| value.clone().into()),
        "files" => shown_map(&plan.files, shown_input),
        "requires" => plan.requires.clone(),
        "requires_paths" => plan.requires_paths.clone(),
    }
}

fn shown_map<T>(map: &BTreeMap<String, T>, shown: impl Fn(&T) -> Json) -> Json {
    let entries = map.iter().map(|(key, value)| (key.clone(), shown(value)));
    Json::Object(entries.collect::<Map>())
}

fn shown_expectations(expect: &Expectations) -> Json {
    object! {
        "exit_code" => expect.exit_code.clone(),
        "stdout_contains" => expect.stdout_contains.clone(),
        "stderr_contains" => expect.stderr_contains.clone(),
        "stdout_not_contains" => expect.stdout_not_contains.clone(),
        "stderr_not_contains" => expect.stderr_not_contains.clone(),
        "stdout_regex" => expect.stdout_regex.clone(),
        "stderr_regex" => expect.stderr_regex.clone(),
        "files_exist" => expect.files_exist.clone(),
        "files_not_exist" => expect.files_not_exist.clone(),
    }
}

fn shown_artifact(artifact: &ArtifactPlan) -> Json {
    object! {
        "path" => &artifact.path,
        "max_bytes" => artifact.max_bytes.clone(),
        "media_type" => &artifact.media_type,
    }
}

fn shown_input(input: &InputSpec) -> Json {
    object! {"kind" => input.kind, "value" => &input.value}
}
