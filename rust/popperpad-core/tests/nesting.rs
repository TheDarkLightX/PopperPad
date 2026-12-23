//! The deepest effects and receipts that fit into their files, which nest them a few levels deeper.

use popperpad_core::commit::{plan_commit, CommitHeader};
use popperpad_core::json::Map;
use popperpad_core::log::{append_prepared, verify, VerifiedLog};
use popperpad_core::outbox::{append_idempotent, read_acknowledgements, CommittedEffect};
use popperpad_core::values::{FrozenDict, MAX_NESTING};
use popperpad_core::{object, Json};

/// An object with this many containers, one in the other.
fn nested(levels: usize) -> Json {
    let inner = (1..levels).fold(Json::Null, |inner, _| Json::Array(vec![inner]));
    object! {"schema" => "s", "x" => inner}
}

#[test]
fn a_planned_commit_can_be_read_from_the_log() {
    let header = CommitHeader::new("", "t");
    let plan = |object, effect| {
        let effects = [("notify".to_owned(), nested(effect))];
        plan_commit(&header, &[nested(object)], Vec::new(), &effects)
    };

    let planned = plan(MAX_NESTING, MAX_NESTING - 3).expect("the deepest that is allowed");
    let append = append_prepared(&VerifiedLog::default(), Vec::new(), &planned, "")
        .expect("an append to an empty log");
    let line = String::from_utf8(append.line).expect("JSON text");
    assert_eq!(
        verify(&line).expect("a sound log").head,
        planned.record_hash()
    );

    for (object, effect) in [
        (MAX_NESTING + 1, 1),
        (1, MAX_NESTING - 2),
        (1, MAX_NESTING + 1),
    ] {
        let reject = plan(object, effect).expect_err("one level more");
        assert_eq!(reject.code, "INVALID_OBJECT");
        assert_eq!(
            reject.details["reason"],
            Json::from("object is nested too deeply")
        );
    }
}

#[test]
fn an_acknowledgement_can_be_read_from_the_journal() {
    let hash = |digit: &str| format!("sha256:{}", digit.repeat(64));
    let payload = FrozenDict::new(&Map::new()).expect("an empty object");
    let effect = CommittedEffect::new(hash("a"), hash("b"), "notify".to_owned(), payload)
        .expect("a sound effect");
    let acknowledge = |levels| {
        let receipt = nested(levels);
        let receipt = receipt.as_object().expect("an object");
        append_idempotent("", &effect, "handler", "t", receipt)
    };

    let (planned, line) = acknowledge(MAX_NESTING - 1).expect("the deepest that is allowed");
    let journal = String::from_utf8(line.expect("a new line")).expect("JSON text");
    assert_eq!(read_acknowledgements(&journal), Ok(vec![planned]));

    for levels in [MAX_NESTING, MAX_NESTING + 1] {
        let error = acknowledge(levels).expect_err("one level more");
        assert_eq!(error.class, "NestedTooDeeply");
    }
}
