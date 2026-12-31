//! The table in `popperpad_commons::verdicts` against its rule and against the program derived from it.

use popperpad_commons::verdicts::{decide, Outcome};
use popperpad_models::verdict::{changed, costs, found, known, orders, row, rules, When};
use std::collections::BTreeSet;

/// The outcomes that a rule allows for one input.
fn allowed(rules: &[(Outcome, When)], row: &[bool; 7]) -> Vec<Outcome> {
    let fits = rules.iter().filter(|(_, when)| when.holds(row));
    fits.map(|(outcome, _)| *outcome).collect()
}

#[test]
fn the_code_does_what_the_rule_says_on_every_input() {
    let rules = rules();
    for row in (0..128).map(row) {
        let said = decide(&known(row));
        assert_eq!(allowed(&rules, &row), [said], "{row:?}");
        let [number] = found::transition(&row.map(i128::from)).expect("seven bits");
        assert_eq!(rules[number as usize].0, said, "{row:?}");
    }
}

#[test]
fn every_outcome_occurs() {
    let said: BTreeSet<Outcome> = (0..128).map(|at| decide(&known(row(at)))).collect();
    let all = Outcome::ALL.into_iter();
    assert_eq!(said, all.filter(|it| *it != Outcome::Stopped).collect());
}

/// If the rule could change without anybody noticing, that part of it would say nothing.
#[test]
fn every_word_of_the_rule_matters() {
    let changed = changed();
    assert_eq!(changed.len(), 51);
    for rules in changed {
        let noticed = (0..128)
            .map(row)
            .any(|row| allowed(&rules, &row) != [decide(&known(row))]);
        assert!(noticed);
    }
}

#[test]
fn no_other_order_of_the_questions_is_better() {
    let answers = std::array::from_fn(|at| decide(&known(row(at))));
    let all = orders();
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), 5_040);
    let costs: Vec<_> = all.iter().map(|order| costs(order, &answers)).collect();
    let mine = costs[0];
    assert_eq!(all[0], [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(mine, (13, 440));
    // Best in both respects at once, so nothing has to be weighed against anything.
    assert!(costs
        .iter()
        .all(|other| mine.0 <= other.0 && mine.1 <= other.1));
    assert_eq!(costs.iter().filter(|other| **other == mine).count(), 2);
}
