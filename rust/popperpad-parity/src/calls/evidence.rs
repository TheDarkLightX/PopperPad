use crate::arguments::{flag, list, map, optional_text, texts};
use crate::{rejected, text, Answer};
use popperpad_core::check::{decide_check_summary, recipe_applies, Category, RunIntent};
use popperpad_core::evidence::{
    object_ref, plan_check_objects, CapturedOutput, CheckExecution, ExecutionFields,
    ExecutionStatus, OutputFields, PlannedCheckObjects,
};
use popperpad_core::{object, Error, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    Ok(match call {
        "recipe_applies" => recipe_applies(text(first), intent(&arguments[1])).into(),
        "decide_check_summary" => {
            let categories: Option<Vec<Category>> = list(&arguments[1])
                .iter()
                .map(|category| Category::parse(text(category)))
                .collect();
            decide_check_summary(intent(first), &categories.expect("categories")).into()
        }
        "captured_output" => output(first)?.as_json(),
        "object_ref" => object_ref(first)?.into(),
        "plan_check_objects" => {
            plan_check_objects(&execution(first)?)?.map_or_else(rejected, planned)
        }
        _ => panic!("no such call: evidence.{call}"),
    })
}

fn intent(value: &Json) -> RunIntent {
    RunIntent::parse(text(value)).expect("an intent")
}

fn output(value: &Json) -> Result<CapturedOutput, Error> {
    let fields = map(value);
    CapturedOutput::new(OutputFields {
        name: text(&fields["name"]).to_owned(),
        blob_ref: text(&fields["ref"]).to_owned(),
        byte_size: fields["byte_size"].as_u64().expect("a size"),
        truncated: flag(&fields["truncated"]),
        path: text(&fields["path"]).to_owned(),
        media_type: text(&fields["media_type"]).to_owned(),
    })
}

fn execution(value: &Json) -> Result<CheckExecution, Error> {
    let fields = map(value);
    let owned = |name: &str| text(&fields[name]).to_owned();
    let outputs: Result<Vec<_>, Error> = list(&fields["outputs"]).iter().map(output).collect();
    CheckExecution::new(ExecutionFields {
        intent: intent(&fields["intent"]),
        recipe_ref: owned("recipe_ref"),
        hypothesis_ref: owned("hypothesis_ref"),
        context_ref: optional_text(&fields["context_ref"]).map(str::to_owned),
        created_at: owned("created_at"),
        status: ExecutionStatus::parse(text(&fields["status"])).expect("a status"),
        reason: owned("reason"),
        exit_code: fields["exit_code"]
            .as_int()
            .map(|code| i64::try_from(code).expect("an exit code")),
        stdout_ref: owned("stdout_ref"),
        stderr_ref: owned("stderr_ref"),
        outputs: outputs?,
        toolchain: map(&fields["toolchain"]).clone(),
        duration_ms: fields["duration_ms"].as_u64().expect("a duration"),
        argv: texts(&fields["argv"]),
        stdout_truncated: flag(&fields["stdout_truncated"]),
        stderr_truncated: flag(&fields["stderr_truncated"]),
    })
}

fn planned(planned: PlannedCheckObjects) -> Json {
    object! {
        "objects" => planned.objects,
        "evidence_ref" => planned.evidence_ref,
        "artifact_ref" => planned.artifact_ref,
        "edge_ref" => planned.edge_ref,
    }
}
