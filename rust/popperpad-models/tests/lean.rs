//! The sealed game in `formal/commons/Commons/Rounds.lean` is the sealed game of this crate.
//!
//! Lean proves its theorems for any number of witnesses and rounds. `vectors.json` lists every state and every move of
//! its game for fifteen sets of rules, and here the same game is walked in Rust.

use popperpad_core::json::loads_bytes;
use popperpad_core::Json;
use popperpad_models::arena::Game;
use popperpad_models::sealed::{Broken, Missing, Sealed, State, Unclear};

fn list(value: &Json) -> &[Json] {
    value.as_array().expect("a list")
}

fn number(value: &Json) -> u8 {
    let n = value.as_u64().expect("a number");
    u8::try_from(n).expect("a small number")
}

fn rules(row: &[Json]) -> Sealed {
    Sealed {
        named: number(&row[0]),
        honest: number(&row[1]),
        spare: number(&row[2]),
        unclear: match row[3].as_str() {
            Some("WaitsForOpened") => Unclear::WaitsForOpened,
            Some("PutsOffExceptTheLast") => Unclear::PutsOffExceptTheLast,
            Some("PutsOff") => Unclear::PutsOff,
            other => panic!("{other:?}"),
        },
        drawn: match row[4].as_str() {
            None => None,
            Some("ScoredAnyway") => Some(Missing::ScoredAnyway),
            Some("PutsOff") => Some(Missing::PutsOff),
            other => panic!("{other:?}"),
        },
        broken: match row[5].as_str() {
            None => None,
            Some("TrustsThePage") => Some(Broken::TrustsThePage),
            Some("LateLock") => Some(Broken::LateLock),
            other => panic!("{other:?}"),
        },
    }
}

fn same(mine: &State, theirs: &Json) -> bool {
    let [phase, spare, public, entitled, proof] = list(theirs) else {
        panic!("five fields")
    };
    let flags = [public, entitled, proof].map(|flag| flag.as_bool().expect("yes or no"));
    // Lean leaves this one out, because no move ever sets it.
    assert!(!mine.hidden);
    Some(format!("{:?}", mine.phase).as_str()) == phase.as_str()
        && mine.spare == number(spare)
        && [mine.public, mine.entitled, mine.proof] == flags
}

#[test]
fn every_move_of_the_sealed_game_is_the_same_in_lean() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../formal/commons/vectors.json"
    );
    let raw = std::fs::read(file).expect("the outputs of the model");
    let all = loads_bytes(&raw).expect("JSON");
    let rows = list(all.get("round").expect("a part of that name"));
    assert_eq!(rows.len(), 15);
    for row in rows {
        let row = list(row);
        let (game, nodes) = (rules(row), list(&row[6]));
        // The states of Lean in Rust, found by walking the same moves from the same start.
        let mut found: Vec<Option<State>> = vec![None; nodes.len()];
        found[0] = Some(game.start());
        let mut todo = vec![0];
        while let Some(i) = todo.pop() {
            let state = found[i].expect("a state on the way");
            let [theirs, moves] = list(&nodes[i]) else {
                panic!("a state and its moves")
            };
            assert!(same(&state, theirs), "{game:?}: {state:?} {theirs:?}");
            let (_, mine) = game.moves(&state);
            assert_eq!(mine.len(), list(moves).len(), "{game:?} {state:?}");
            for ((name, to), theirs) in mine.into_iter().zip(list(moves)) {
                let [other, at] = list(theirs) else {
                    panic!("a move and where it leads")
                };
                assert_eq!(Some(format!("{name:?}").as_str()), other.as_str());
                let at = usize::from(number(at));
                match found[at] {
                    None => {
                        found[at] = Some(to);
                        todo.push(at);
                    }
                    Some(known) => assert_eq!(known, to, "{game:?} {name:?}"),
                }
            }
        }
        assert!(found.iter().all(Option::is_some), "{game:?}");
    }
}

/// `same_verdicts` in Rounds.lean states the answer to each sealed case of this crate. A new case needs a line there.
#[test]
fn no_sealed_case_is_new() {
    let cases = popperpad_models::sealed::cases();
    let sealed = cases
        .iter()
        .filter(|case| case.name.starts_with("sealed-") || case.name.starts_with("turn-"));
    assert_eq!(sealed.count(), 15);
}
