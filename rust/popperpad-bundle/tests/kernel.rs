use ed25519_dalek::{Signer, SigningKey};
use popperpad_bundle::{
    covers_ordered, decide, Acquisition, Bundle, Checks, Interval, Reason, ReceiptPolicy, Status,
    CHECK_COUNT,
};
use popperpad_core::{canonical_hash, canonical_json_bytes, sha256_bytes};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[test]
fn all_status_vectors_have_the_first_reason() {
    let reasons = [
        Reason::ByteIntegrity,
        Reason::StatementMismatch,
        Reason::WrapperMismatch,
        Reason::ForbiddenAxiom,
        Reason::ResultMismatch,
        Reason::IncompleteCoverage,
        Reason::ReceiptInvalid,
        Reason::DependencyMissing,
        Reason::ReplayNotPerformed,
        Reason::ReplayVerified,
    ];
    for row in 0..1_usize << CHECK_COUNT {
        let flags = std::array::from_fn(|index| (row >> index) & 1 != 0);
        let expected = (!row).trailing_zeros() as usize;
        let status = match expected {
            0..=6 => Status::Refused,
            7 => Status::Missing,
            8 => Status::Provisional,
            9 => Status::Exact,
            _ => unreachable!(),
        };
        let actual = decide(Checks::from_vector(flags));
        assert_eq!((actual.status, actual.reason), (status, reasons[expected]));
    }
}

#[test]
fn compare_coverage_with_literal_expansion() {
    // Four endpoint positions distinguish two separated nonempty pieces.
    const LAST: u8 = 3;
    let endpoints = 0..=LAST;
    let universe: Vec<_> = endpoints
        .clone()
        .flat_map(|start| endpoints.clone().map(move |end| Interval { start, end }))
        .collect();
    for low in endpoints.clone() {
        for high in endpoints.clone() {
            for parts in std::iter::once(vec![])
                .chain(universe.iter().map(|part| vec![*part]))
                .chain(
                    universe
                        .iter()
                        .flat_map(|a| universe.iter().map(|b| vec![*a, *b])),
                )
            {
                let expected = low <= high
                    && parts.iter().all(|p| p.start < p.end)
                    && parts.iter().flat_map(|p| p.start..p.end).eq(low..high);
                assert_eq!(covers_ordered(&low, &high, &parts), expected, "{parts:?}");
            }
        }
    }
    let last = u64::MAX;
    assert!(covers_ordered(
        &(last - 1),
        &last,
        &[Interval {
            start: last - 1,
            end: last
        }]
    ));
}

fn make_envelope(objects: &[String], entry: &[String], blobs: &[String]) -> Value {
    let refs = json!({"object_refs": objects, "entry_refs": entry, "blob_refs": blobs, "previous_bundle_refs": []});
    let root = canonical_hash("bundle-content/v1", &refs).unwrap();
    let mut envelope = refs;
    envelope.as_object_mut().unwrap().extend(
        json!({
            "schema": "popperpad/bundle/manifest/v1", "bundle_id": "test", "created_at": "test",
            "producer": {"name":"Référence", "number": 4}, "root_hash": root,
            "signatures": [], "storage_hints": [], "anchor_hints": [],
        })
        .as_object()
        .unwrap()
        .clone(),
    );
    envelope
}

fn bytes(value: &Value) -> Vec<u8> {
    canonical_json_bytes(value).unwrap()
}

#[test]
fn imports_only_canonical_content_bound_envelopes() {
    let entry = sha256_bytes(b"x");
    let id = [entry.clone()];
    let envelope = make_envelope(&id, &id, &[]);
    let stream = bytes(&envelope);
    let bundle = Bundle::import(&stream, None).unwrap();
    assert_eq!(bundle.citation().content_root, envelope["root_hash"]);
    assert_eq!(
        bundle.citation().bundle_root,
        canonical_hash("bundle-manifest/v1", &envelope).unwrap()
    );
    assert!(Bundle::import(&stream[..stream.len() - 1], None).is_err());
    assert!(Bundle::import(&stream, Some(&entry)).is_err());
    assert!(Bundle::import(&bytes(&make_envelope(&id, &[], &id)), None).is_err());
    assert!(Bundle::import(&bytes(&make_envelope(&[], &id, &[])), None).is_err());
    let fields = [
        ("root_hash", json!(entry)),
        ("schema", json!("unsupported")),
        ("created_at", json!("")),
        ("bundle_id", json!("")),
        ("producer", json!([])),
        ("object_refs", json!([entry, entry])),
        ("previous_bundle_refs", json!(["bad"])),
        (
            "signatures",
            json!([{"algorithm":"ed25519","signature_hex":"00","key_id":entry}]),
        ),
        ("storage_hints", json!([1])),
        ("anchor_hints", json!({})),
    ];
    for (name, bad) in fields {
        let mut invalid = envelope.clone();
        invalid[name] = bad;
        assert!(Bundle::import(&bytes(&invalid), None).is_err(), "{name}");
    }
    let mut oversized = stream;
    oversized.resize(popperpad_bundle::MAX_MANIFEST_BYTES + 1, b' ');
    assert!(Bundle::import(&oversized, None).is_err());
    let mut relabeled = envelope.clone();
    relabeled["producer"] = json!({"name":"another"});
    let relabeled = Bundle::import(&bytes(&relabeled), None).unwrap();
    assert_eq!(
        bundle.citation().content_root,
        relabeled.citation().content_root
    );
    assert_ne!(
        bundle.citation().bundle_root,
        relabeled.citation().bundle_root
    );
}

fn signed_rank(predicate: Value, domain: Value) -> Vec<u8> {
    signed_science(
        json!({
            "kind":"counterexample", "question":"Find the first matching rank.",
            "predicate":predicate, "domain":domain, "combine":"ordered-cover",
            "runtime":sha256_bytes(b"runtime"),
        }),
        "popperpad/natural-rank-replay/1",
    )
}

fn signed_science(spec: Value, checker: &str) -> Vec<u8> {
    const FORMAT: &str = "popperpad/science-manifest/1";
    let owner = SigningKey::from_bytes(&[17; 32]);
    let mut body = json!({
        "format": FORMAT,
        "scope": "public",
        "author": hex::encode(owner.verifying_key().as_bytes()),
        "spec":spec,
        "checker":checker,
    });
    let signed = bytes(&json!({"domain": FORMAT, "body": body}));
    body["signature"] = json!(hex::encode(owner.sign(&signed).to_bytes()));
    bytes(&body)
}

fn offer(id: &str, start: u64, end: u64, witness: Value) -> Value {
    let output = json!({"witness": witness});
    json!({
        "manifest": id, "start": start, "stop": end, "checked_stop": end,
        "runtime": sha256_bytes(b"runtime"), "output": output, "output_hash": sha256_bytes(&bytes(&output)),
    })
}

#[test]
fn squares_requires_exactly_one_bound_positive_witness() {
    let science = signed_science(
        json!({"kind":"two-squares","question":"Find integers.",
            "runtime":sha256_bytes(b"runtime"),"n":65}),
        "popperpad/two-squares-witness/1",
    );
    let id = sha256_bytes(&science);
    let ids = std::slice::from_ref(&id);
    let mut bundle = Bundle::import(&bytes(&make_envelope(ids, ids, &[])), None).unwrap();
    assert_eq!(bundle.fetch(&id, science), Acquisition::Stored);
    let policy = ReceiptPolicy::default();
    let check = |offers| {
        bundle
            .check(&BTreeMap::from([(id.clone(), offers)]), &policy)
            .claims[0]
            .decision
            .status
    };
    let offer = |witness: Value| {
        let output = json!({"witness":witness});
        json!({"manifest":id, "runtime": sha256_bytes(b"runtime"),
            "output":output, "output_hash": sha256_bytes(&bytes(&output))})
    };
    assert_eq!(
        bundle.check(&BTreeMap::new(), &policy).claims[0]
            .decision
            .status,
        Status::Provisional
    );
    let good = offer(json!([4, 7]));
    assert_eq!(check(vec![good.clone()]), Status::Exact);
    assert_eq!(check(vec![offer(json!([1, 8]))]), Status::Exact);
    assert_eq!(check(vec![]), Status::Refused);
    assert_eq!(check(vec![good.clone(), good.clone()]), Status::Refused);
    // Floats cannot pass the canonical encoder. Exercise the reader separately
    // with an already-constructed value and an otherwise valid envelope.
    let mut fractional = good.clone();
    fractional["output"]["witness"] = json!([4.0, 7]);
    assert!(canonical_json_bytes(&fractional).is_err());
    assert_eq!(check(vec![fractional]), Status::Refused);
    for malformed in [
        json!(null),
        json!([4, 6]),
        json!([7, 4]),
        json!([true, 8]),
        json!([4, 7, 0]),
        json!([0, u64::MAX]),
    ] {
        assert_eq!(check(vec![offer(malformed)]), Status::Refused);
    }
    for attr in ["manifest", "runtime", "output_hash", "unknown"] {
        let mut changed = good.clone();
        changed[attr] = json!(sha256_bytes(b"other"));
        assert_eq!(check(vec![changed]), Status::Refused);
    }
}

#[test]
fn rank_replay_checks_citation_predicate_and_every_interval() {
    let science = signed_rank(
        json!({"op":"mod-equals","modulus":3,"remainder":1}),
        json!([0, 4]),
    );
    let reference = sha256_bytes(&science);
    let ids = [reference.clone()];
    let envelope = make_envelope(&ids, &ids, &[]);
    let mut bundle = Bundle::import(&bytes(&envelope), None).unwrap();
    let policy = ReceiptPolicy::default();
    let mut offers = BTreeMap::new();
    assert_eq!(
        bundle.check(&offers, &policy).claims[0].decision.status,
        Status::Missing
    );
    assert_eq!(
        bundle.fetch(&reference, b"stale".to_vec()),
        Acquisition::ByteMismatch
    );
    assert_eq!(
        bundle.fetch(&sha256_bytes(b"unlisted"), b"unlisted".to_vec()),
        Acquisition::Undeclared
    );
    assert_eq!(
        bundle.fetch(&reference, science.clone()),
        Acquisition::Stored
    );
    assert_eq!(
        bundle.fetch(&reference, science),
        Acquisition::AlreadyPresent
    );
    assert_eq!(
        bundle.check(&offers, &policy).claims[0].decision.status,
        Status::Provisional
    );
    let left = offer(&reference, 0, 2, json!(1));
    let right = offer(&reference, 2, 4, Value::Null);
    offers.insert(reference.clone(), vec![right.clone(), left.clone()]);
    let report = bundle.check(&offers, &policy);
    assert_eq!(report.claims[0].decision.status, Status::Exact);
    assert_eq!(report.claims[0].outcome, Some(json!({"witness": 1})));
    for (attribute, bad, reason) in [
        ("manifest", json!("different"), Reason::StatementMismatch),
        ("runtime", json!("different"), Reason::WrapperMismatch),
        ("output_hash", json!("different"), Reason::ResultMismatch),
        ("checked_stop", json!(0), Reason::ResultMismatch),
    ] {
        let mut wrong = left.clone();
        wrong[attribute] = bad;
        offers.insert(reference.clone(), vec![wrong, right.clone()]);
        assert_eq!(
            bundle.check(&offers, &policy).claims[0].decision.reason,
            reason,
            "{attribute}"
        );
    }
    for invalid in [vec![left.clone()], vec![left.clone(), left], vec![]] {
        offers.insert(reference.clone(), invalid);
        assert_eq!(
            bundle.check(&offers, &policy).claims[0].decision.reason,
            Reason::IncompleteCoverage
        );
    }
    let forged = offer(&reference, 0, 4, json!(2));
    offers.insert(reference.clone(), vec![forged]);
    assert_eq!(
        bundle.check(&offers, &policy).claims[0].decision.reason,
        Reason::ResultMismatch
    );
}

#[test]
fn transport_reorder_and_stale_response_leave_citation_and_result_equal() {
    let science = signed_rank(json!({"op":"equals","target":10}), json!([0, 1]));
    let manifest_id = sha256_bytes(&science);
    let blob = b"runtime".to_vec();
    let blob_id = sha256_bytes(&blob);
    let entries = [manifest_id.clone()];
    let envelope = bytes(&make_envelope(&entries, &entries, &[blob_id.clone()]));
    let payloads = [(&manifest_id, science), (&blob_id, blob)];
    let mut reports = Vec::new();
    for order in [[0, 1], [1, 0]] {
        let mut bundle = Bundle::import(&envelope, None).unwrap();
        for position in order {
            let (reference, data) = &payloads[position];
            assert_eq!(
                bundle.fetch(reference, b"stale".to_vec()),
                Acquisition::ByteMismatch
            );
            assert_eq!(bundle.fetch(reference, data.clone()), Acquisition::Stored);
        }
        let offers = [(
            manifest_id.clone(),
            vec![offer(&manifest_id, 0, 1, Value::Null)],
        )]
        .into();
        reports
            .push(serde_json::to_value(bundle.check(&offers, &ReceiptPolicy::default())).unwrap());
    }
    assert_eq!(reports[0], reports[1]);
    assert_eq!(reports[0]["claims"][0]["status"], "exact");
}

#[test]
fn reads_metadata_at_the_explicit_reference_nesting_ceiling() {
    let mut envelope = make_envelope(&[], &[], &[]);
    envelope["producer"] = json!({"nesting": 0});
    let shallow = String::from_utf8(bytes(&envelope)).unwrap();
    // Manifest and producer mappings use two of the allowed containers.
    let lists = popperpad_bundle::MAX_JSON_DEPTH - 2;
    let deep = |lists| {
        shallow.replace(
            "\"nesting\":0",
            &format!("\"nesting\":{}0{}", "[".repeat(lists), "]".repeat(lists)),
        )
    };
    assert!(Bundle::import(deep(lists).as_bytes(), None).is_ok());
    assert!(Bundle::import(deep(lists + 1).as_bytes(), None).is_err());
    envelope["producer"] = json!({"nesting": format!("\\\"{}", "[".repeat(lists + 1))});
    assert!(Bundle::import(&bytes(&envelope), None).is_ok());
}

#[test]
fn preserves_literal_keys_used_in_the_json_library_internal_representation() {
    let mut envelope = make_envelope(&[], &[], &[]);
    envelope["producer"] = json!({"$serde_json::private::Number": "7",
                                   "nested": [{"$serde_json::private::Number": "non-number"}]});
    let expected_root = canonical_hash("bundle-manifest/v1", &envelope).unwrap();
    let bundle = Bundle::import(&bytes(&envelope), Some(&expected_root)).unwrap();
    assert_eq!(bundle.citation().bundle_root, expected_root);
}

#[test]
fn receipt_replay_rotation_and_signature_are_checked_at_the_byte_entry_point() {
    let fixtures: Value =
        serde_json::from_str(include_str!("fixtures/receipt-requests.json")).unwrap();
    let cases = [
        ("signed-receipt", "provisional", "verified_signature"),
        ("bad-receipt-signature", "refused", "invalid_signature"),
        ("receipt-replay", "refused", "binding_mismatch"),
        ("rotated-key", "refused", "untrusted_verifier"),
    ];
    for (name, status, verification) in cases {
        let output = popperpad_bundle::inspect_json(&bytes(&fixtures[name])).unwrap();
        let output: Value = serde_json::from_str(&output).unwrap();
        let claim = &output["claims"][0];
        assert_eq!(output["envelope"]["status"], "exact", "{name}");
        assert_eq!(claim["status"], status, "{name}");
        let receipt = &claim["receipts"][0];
        assert_eq!(receipt["kind"], "receipt", "{name}");
        assert_eq!(receipt["verification"], verification, "{name}");
        assert!(receipt["receipt_root"].is_string(), "{name}");
        assert!(receipt["verifier_key"].is_string(), "{name}");
        assert!(receipt["source_ref"].is_string(), "{name}");
    }
}

#[test]
#[cfg(unix)]
fn directory_binary_checks_real_paths_and_reports_missing_and_changed_bytes() {
    use std::fs;
    use std::process::Command;

    let root = std::env::temp_dir().join(format!("popperpad-cli-test-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let data = bytes(&json!({"schema": "popperpad/hypothesis/v1"}));
    let reference = sha256_bytes(&data);
    let id = [reference.clone()];
    fs::write(
        root.join("manifest.json"),
        bytes(&make_envelope(&id, &id, &[])),
    )
    .unwrap();
    let digest = reference.strip_prefix("sha256:").unwrap();
    let shard = root.join("objects").join("sha256").join(&digest[..2]);
    let check = || {
        Command::new(env!("CARGO_BIN_EXE_popperpad-bundle"))
            .arg("check-dir")
            .arg(&root)
            .output()
            .unwrap()
    };

    let absent = check();
    fs::create_dir_all(&shard).unwrap();
    let file = shard.join(format!("sha256-{digest}.json"));
    fs::write(&file, &data).unwrap();
    let present = check();
    fs::write(&file, b"changed").unwrap();
    let changed = check();
    fs::remove_dir_all(root).unwrap();

    let absent: Value = serde_json::from_slice(&absent.stdout).unwrap();
    assert_eq!(absent["envelope"]["status"], "missing");
    assert!(present.status.success());
    let present: Value = serde_json::from_slice(&present.stdout).unwrap();
    assert_eq!(present["envelope"]["status"], "exact");
    assert_eq!(present["claims"][0]["status"], "provisional");
    assert!(!changed.status.success());
}

#[test]
fn provenance_tracks_a_source_shared_by_support_and_refutation() {
    use popperpad_bundle::provenance::{derive_provenance, Snapshot};
    let snapshot: Snapshot = serde_json::from_value(json!({
        "hypothesis_ref":"subject", "context_ref":"context", "accepted_recipe_refs":["r1","r2"],
        "recipes":[{"ref":"r1","verdict_on_pass":"support"},{"ref":"r2","verdict_on_pass":"refute"}],
        "edges":[
            {"ref":"a","kind":"supports","from_ref":"shared","to_ref":"subject",
             "context_ref":"context","evidence_refs":["e1","e1"]},
            {"ref":"b","kind":"refutes","from_ref":"shared","to_ref":"subject",
             "context_ref":"context","evidence_refs":["e2"]},
            {"ref":"c","kind":"supports","from_ref":"ignored","to_ref":"subject",
             "context_ref":"different","evidence_refs":["e3"]},
        ],
        "evidence":[
            {"ref":"e1","recipe_ref":"r1","context_ref":"context","subject_refs":["subject"],"status":"PASS"},
            {"ref":"e2","recipe_ref":"r2","context_ref":"context","subject_refs":["subject"],"status":"pass"},
            {"ref":"e3","recipe_ref":"r1","context_ref":"different","subject_refs":["subject"],"status":"pass"},
        ]
    })).unwrap();
    let value = serde_json::to_value(derive_provenance(&snapshot)).unwrap();
    assert_eq!(value["state"], "disputed");
    assert_eq!(
        value["supports"]["derivations"].as_array().unwrap().len(),
        1
    );
    assert_eq!(value["refutes"]["cuts"][3]["shared"], json!(["shared"]));
    let changes = value["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 8);
    assert_eq!(changes[0]["side"], "refutes");
    assert_eq!(changes[0]["to_state"], "supported");
    assert_eq!(changes[3]["kind"], "source");
    assert_eq!(changes[3]["to_state"], "unknown");
    assert_eq!(changes[7]["kind"], "source");
    assert_eq!(changes[7]["to_state"], "unknown");
}
