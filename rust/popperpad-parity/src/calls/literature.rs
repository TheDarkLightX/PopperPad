use crate::damage::problems;
use crate::{map, padded, text, texts, Answer};
use popperpad_core::discovery::code_and_detail;
use popperpad_core::discovery::literature::{
    self, normalize_literature_export, validate_literature_batch, validate_literature_candidate,
    validate_literature_failure, validate_literature_relation, LiteratureBatch,
};
use popperpad_core::error::Result;
use popperpad_core::json::{dumps, Layout};
use popperpad_core::{object, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match (call, arguments) {
        ("import", [provider, body, path]) => show(&import(provider, body, path)?),
        ("import", [provider, body, path, spaces]) => {
            let raw = padded(body, spaces);
            show(&normalize_literature_export(
                raw,
                text(provider),
                text(path),
            )?)
        }
        ("failure", [provider, body, path]) => match import(provider, body, path) {
            Ok(_) => Json::Null,
            Err(error) => {
                let (code, detail) = code_and_detail(&error);
                literature::build_failure_object(text(provider), text(path), code, detail)
            }
        },
        ("batch_object", [provider, body, candidate_refs, relation_refs]) => {
            let batch = import(provider, body, &"dir/export.json".into())?;
            literature::build_batch_object(&batch, &texts(candidate_refs), &texts(relation_refs))?
        }
        ("receipt_ref", [candidate]) => literature::candidate_receipt_ref(map(candidate))?.into(),
        ("check", [kind, value]) => {
            check(text(kind), value)?;
            Json::Null
        }
        ("problems", [kind, value, damages]) => {
            problems(value, damages, |value| check(text(kind), value))
        }
        _ => panic!("no such call: literature.{call}"),
    })
}

fn import(provider: &Json, body: &Json, path: &Json) -> Result<LiteratureBatch> {
    let raw = text(body).as_bytes().to_vec();
    normalize_literature_export(raw, text(provider), text(path))
}

fn show(batch: &LiteratureBatch) -> Json {
    object! {
        "provider" => &batch.provider,
        "candidates" => batch.candidates.clone(),
        "relations" => batch.relations.clone(),
        "warnings" => batch.warnings.clone(),
        "raw_export" => batch.raw_export.len(),
        "raw_export_ref" => &batch.raw_export_ref,
        "snapshot_ref" => &batch.snapshot_ref,
        "source_path" => &batch.source_path,
    }
}

fn check(kind: &str, value: &Json) -> Result<()> {
    match kind {
        "candidate" => validate_literature_candidate(map(value)),
        "relation" => validate_literature_relation(map(value)),
        "batch" => validate_literature_batch(map(value)),
        "failure" => validate_literature_failure(map(value)),
        export => {
            let provider = export.strip_suffix(" export").expect("an export");
            let raw = dumps(value, Layout::Line)?.into_bytes();
            normalize_literature_export(raw, provider, "").map(drop)
        }
    }
}
