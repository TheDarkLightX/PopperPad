use crate::{bytes, rejected, text, Answer};
use popperpad_core::commit::{
    logical_authority_scope, plan_commit, plan_prevalidated_commit, validate_commit_bundle,
    validate_commit_record, BlobWrite, CommitBundle, CommitHeader, ObjectWrite, OutboxEffect,
    Payload, ReceiptDraft, ValidatedCommitRecord,
};
use popperpad_core::result::Reject;
use popperpad_core::values::FrozenDict;
use popperpad_core::{object, Json, Result};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    Ok(match call {
        "scope" => first.as_str().and_then(logical_authority_scope).into(),
        "plan" => plan(first).map_or_else(rejected, |bundle| show_bundle(&bundle)),
        "plan_prevalidated" => {
            plan_prevalidated(first).map_or_else(rejected, |bundle| show_bundle(&bundle))
        }
        "plan_built" => plan_built(text(first), &arguments[1]),
        "validate_record" => validate_record(first, &arguments[1]),
        "validate_size" => validate_size(first),
        "validate_changed_record" => {
            let planned = plan(first).expect("fields of a valid commit");
            let record = changed(planned.record().into(), &arguments[1]);
            validate_record(&record, &arguments[2])
        }
        "validate_changed_bundle" => validate_commit_bundle(&bundle(first, &arguments[1])?)
            .map_or_else(rejected, show_validated),
        "logical_records" => bundle(first, &arguments[1])?.logical_records()?.into(),
        _ => panic!("no such call: commit.{call}"),
    })
}

fn validate_record(record: &Json, allow_legacy: &Json) -> Json {
    validate_commit_record(record, allow_legacy.is_truthy()).map_or_else(rejected, show_validated)
}

/// Set a value at each place of `[[path, value], ...]`, or remove what is there if the value is missing.
fn changed(mut value: Json, changes: &Json) -> Json {
    for change in changes.as_array().expect("a list of changes") {
        let change = change.as_array().expect("a change is an array");
        let path = change[0].as_array().expect("a path is an array");
        let (last, places) = path.split_last().expect("a path is not empty");
        let inner = places.iter().fold(&mut value, |inner, place| match inner {
            Json::Object(map) => map.get_mut(text(place)).expect("a field"),
            Json::Array(items) => &mut items[index(place)],
            _ => panic!("no places in {inner:?}"),
        });
        match (inner, change.get(1)) {
            (Json::Object(map), Some(new)) => {
                map.insert(text(last).to_owned(), new.clone());
            }
            (Json::Object(map), None) => {
                map.shift_remove(text(last));
            }
            (Json::Array(items), Some(new)) if index(last) == items.len() => {
                items.push(new.clone());
            }
            (Json::Array(items), Some(new)) => items[index(last)] = new.clone(),
            (Json::Array(items), None) => {
                items.remove(index(last));
            }
            (other, _) => panic!("no places in {other:?}"),
        }
    }
    value
}

fn index(value: &Json) -> usize {
    value.as_u64().expect("an index") as usize
}

/// Plan a commit from the JSON of its fields.
pub fn plan(fields: &Json) -> Result<CommitBundle, Reject> {
    let header = CommitHeader::new(field(fields, "expected_head"), field(fields, "created_at"));
    let outbox: Vec<(String, Json)> = list(fields, "outbox")
        .iter()
        .map(|effect| (text(at(effect, 0)).to_owned(), at(effect, 1).clone()))
        .collect();
    plan_commit(
        &with_versions(header, fields),
        list(fields, "objects"),
        payloads(fields, "blobs"),
        &outbox,
    )
}

fn plan_prevalidated(fields: &Json) -> Result<CommitBundle, Reject> {
    let header =
        CommitHeader::for_import(field(fields, "expected_head"), field(fields, "created_at"));
    plan_prevalidated_commit(
        &with_versions(header, fields),
        payloads(fields, "prevalidated"),
        payloads(fields, "blobs"),
    )
}

fn with_versions(mut header: CommitHeader, fields: &Json) -> CommitHeader {
    for (name, place) in [
        ("evidence_root", &mut header.evidence_root),
        ("policy_version", &mut header.policy_version),
        ("core_version", &mut header.core_version),
    ] {
        if let Some(value) = fields.get(name) {
            text(value).clone_into(place);
        }
    }
    header
}

/// Plan a commit with one object, or one effect, that JSON text could not hold.
fn plan_built(place: &str, shape: &Json) -> Json {
    let size = at(shape, 1).as_u64().expect("a size");
    let value = match text(at(shape, 0)) {
        "depth" => (0..size).fold(Json::from(0), |inner, _| Json::Array(vec![inner])),
        "digits" => integer_with_digits(size),
        other => panic!("no such shape: {other}"),
    };
    let body = object! {"schema" => "s", "x" => value};
    let header = CommitHeader::new("", "t");
    let planned = match place {
        "object" => plan_commit(&header, &[body], Vec::new(), &[]),
        _ => plan_commit(&header, &[], Vec::new(), &[("notify".to_owned(), body)]),
    };
    planned.map_or_else(rejected, |bundle| bundle.record_hash().into())
}

/// A record that gives its first object a size with this many digits.
fn validate_size(digits: &Json) -> Json {
    let size = integer_with_digits(digits.as_u64().expect("a size"));
    let fields = object! {
        "expected_head" => "",
        "created_at" => "t",
        "objects" => vec![object! {"schema" => "s", "x" => 1}],
    };
    let planned = plan(&fields).expect("fields of a valid commit");
    let path: Vec<Json> = vec!["objects".into(), 0.into(), "bytes".into()];
    let changes = vec![Json::from(vec![path.into(), size])];
    validate_record(
        &changed(planned.record().into(), &changes.into()),
        &Json::Null,
    )
}

fn integer_with_digits(digits: u64) -> Json {
    let ten = num_bigint::BigInt::from(10);
    ten.pow(u32::try_from(digits).expect("a small size") - 1)
        .into()
}

fn field<'a>(fields: &'a Json, name: &str) -> &'a str {
    text(fields.get(name).expect("a field"))
}

pub fn at(value: &Json, index: usize) -> &Json {
    &value.as_array().expect("an array")[index]
}

fn list<'a>(fields: &'a Json, name: &str) -> &'a [Json] {
    fields.get(name).and_then(Json::as_array).unwrap_or(&[])
}

fn payloads(fields: &Json, name: &str) -> Vec<Payload> {
    list(fields, name)
        .iter()
        .map(|pair| (bytes(at(pair, 0)), text(at(pair, 1)).to_owned()))
        .collect()
}

/// `freeze_json` of an argument that is an object.
pub fn frozen(value: &Json) -> Result<FrozenDict> {
    FrozenDict::new(value.as_object().expect("an object argument"))
}

/// A planned bundle, taken apart, changed and put together again.
pub fn bundle(fields: &Json, changes: &Json) -> Result<CommitBundle> {
    let planned = plan(fields).expect("fields of a valid commit");
    let shown = &changed(show_bundle(&planned), changes);
    let word = |row: &Json, index| text(at(row, index)).to_owned();
    CommitBundle::new(
        field(shown, "expected_head").to_owned(),
        field(shown, "commit_root").to_owned(),
        field(shown, "record_hash").to_owned(),
        list(shown, "objects")
            .iter()
            .map(|row| ObjectWrite::new(word(row, 0), word(row, 1), bytes(at(row, 2))))
            .collect::<Result<_>>()?,
        list(shown, "blobs")
            .iter()
            .map(|row| BlobWrite::new(word(row, 0), word(row, 1), bytes(at(row, 2))))
            .collect::<Result<_>>()?,
        list(shown, "outbox")
            .iter()
            .map(|row| OutboxEffect::new(word(row, 0), word(row, 1), frozen(at(row, 2))?))
            .collect::<Result<_>>()?,
        ReceiptDraft::from_json(shown.get("receipt").expect("a receipt"))?,
        frozen(shown.get("record").expect("a record"))?,
    )
}

fn show_bundle(bundle: &CommitBundle) -> Json {
    let row = |reference: &str, kind: &str, payload: &[u8]| {
        vec![reference.to_owned(), kind.to_owned(), hex::encode(payload)]
    };
    let objects = bundle.objects().iter();
    let blobs = bundle.blobs().iter();
    let outbox = bundle.outbox().iter().map(|effect| {
        vec![
            effect.effect_id().into(),
            effect.kind().into(),
            Json::from(effect.payload()),
        ]
    });
    object! {
        "expected_head" => bundle.expected_head(),
        "commit_root" => bundle.commit_root(),
        "record_hash" => bundle.record_hash(),
        "objects" => objects
            .map(|item| row(item.reference(), item.schema(), item.payload()))
            .collect::<Vec<_>>(),
        "blobs" => blobs
            .map(|item| row(item.reference(), item.media_type(), item.payload()))
            .collect::<Vec<_>>(),
        "outbox" => outbox.collect::<Vec<_>>(),
        "receipt" => bundle.receipt().as_json(),
        "record" => bundle.record(),
    }
}

fn show_validated(validated: ValidatedCommitRecord) -> Json {
    object! {
        "expected_head" => validated.expected_head(),
        "receipt_version" => validated.receipt_version(),
        "record_hash" => validated.record_hash(),
        "record" => validated.record(),
    }
}
