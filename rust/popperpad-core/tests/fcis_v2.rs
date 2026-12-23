//! `vectors/fcis-v2.json` holds hashes that both implementations have to keep.

use popperpad_core::codec::{canonical_hash, canonical_json_bytes, sha256_bytes};
use popperpad_core::commit::{plan_commit, CommitHeader};
use popperpad_core::{json, object, Json};

fn vectors() -> Json {
    json::loads(include_str!("../../../vectors/fcis-v2.json")).expect("the vectors are JSON")
}

fn field<'a>(value: &'a Json, name: &str) -> &'a Json {
    value
        .get(name)
        .unwrap_or_else(|| panic!("{name} is missing"))
}

fn text<'a>(value: &'a Json, name: &str) -> &'a str {
    field(value, name).as_str().expect("a text")
}

fn items<'a>(value: &'a Json, name: &str) -> &'a [Json] {
    field(value, name).as_array().expect("an array")
}

#[test]
fn canonical_bytes() {
    let vectors = vectors();
    assert_eq!(text(&vectors, "schema"), "popperpad/fcis-vectors/v2");
    for case in items(&vectors, "canonical_cases") {
        let name = text(case, "name");
        let bytes = canonical_json_bytes(field(case, "value")).expect("a value without floats");
        assert_eq!(bytes, text(case, "canonical_utf8").as_bytes(), "{name}");
        assert_eq!(sha256_bytes(&bytes), text(case, "raw_sha256"), "{name}");
    }
}

#[test]
fn domain_hashes() {
    for case in items(&vectors(), "domain_hash_cases") {
        let hash = canonical_hash(text(case, "domain"), field(case, "value"));
        assert_eq!(
            hash.as_deref(),
            Ok(text(case, "hash")),
            "{}",
            text(case, "name")
        );
    }
}

#[test]
fn commits() {
    for case in items(&vectors(), "commit_cases") {
        let input = field(case, "input");
        let header = CommitHeader {
            expected_head: text(input, "expected_head").to_owned(),
            created_at: text(input, "created_at").to_owned(),
            evidence_root: text(input, "evidence_root").to_owned(),
            policy_version: text(input, "policy_version").to_owned(),
            core_version: text(input, "core_version").to_owned(),
        };
        let blobs = items(input, "blobs")
            .iter()
            .map(|blob| (payload_bytes(blob), text(blob, "media_type").to_owned()))
            .collect();
        let outbox: Vec<(String, Json)> = items(input, "outbox")
            .iter()
            .map(|effect| {
                (
                    text(effect, "kind").to_owned(),
                    field(effect, "payload").clone(),
                )
            })
            .collect();
        let planned = plan_commit(&header, items(input, "objects"), blobs, &outbox)
            .expect("a commit that can be planned");

        let record = canonical_json_bytes(planned.record().as_json()).expect("a frozen record");
        let receipt = planned.receipt().as_json();
        let refs = |refs: Vec<&str>| Json::from(refs);
        let summary = object! {
            "object_refs" => refs(planned.objects().iter().map(|item| item.reference()).collect()),
            "blob_refs" => refs(planned.blobs().iter().map(|item| item.reference()).collect()),
            "effect_ids" => refs(planned.outbox().iter().map(|item| item.effect_id()).collect()),
            "command_hash" => text(&receipt, "command_hash"),
            "replay_id" => text(&receipt, "replay_id"),
            "effect_plan_hash" => text(&receipt, "effect_plan_hash"),
            "commit_root" => planned.commit_root(),
            "record_hash" => planned.record_hash(),
            "record_canonical_utf8" => String::from_utf8(record).expect("JSON text"),
        };
        assert_eq!(&summary, field(case, "expected"), "{}", text(case, "name"));
    }
}

fn payload_bytes(blob: &Json) -> Vec<u8> {
    items(blob, "payload_bytes")
        .iter()
        .map(|byte| u8::try_from(byte.as_u64().expect("a number")).expect("a byte"))
        .collect()
}
