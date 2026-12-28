//! Every question has the answer it claims, and could have had the other one.

use popperpad_commons::Json;
use popperpad_models::arena::{Case, Kind};
use popperpad_models::cases;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn every_question_has_the_answer_it_claims() {
    for case in cases() {
        assert_eq!(case.arena.holds(), case.kind.holds(), "{}", case.name);
    }
}

/// A question that no variant fails might be one that cannot be failed.
#[test]
fn every_rule_has_a_variant_that_loses() {
    let all = cases();
    let names: BTreeSet<&str> = all.iter().map(|case| case.name).collect();
    assert_eq!(names.len(), all.len());
    let mut asked: BTreeMap<&str, Vec<Kind>> = BTreeMap::new();
    for Case { asks, kind, .. } in all {
        asked.entry(asks).or_default().push(kind);
    }
    for (asks, kinds) in asked {
        assert!(kinds.iter().any(|kind| !kind.holds()), "{asks}");
    }
}

/// What the arena tool reads: every move leads somewhere, and every state is reached.
#[test]
fn the_exported_games_are_whole() {
    for case in cases() {
        let json = case.arena.json();
        let nodes = json.get("nodes").and_then(Json::as_array).unwrap();
        let mut reached = BTreeSet::from([0]);
        for node in nodes {
            let edges = node.get("edges").and_then(Json::as_array).unwrap();
            assert!(!edges.is_empty());
            for edge in edges {
                reached.insert(edge.as_array().unwrap()[1].as_u64().unwrap() as usize);
            }
        }
        assert_eq!(reached.len(), nodes.len(), "{}", case.name);
        assert!(reached.last() < Some(&nodes.len()));
    }
}
