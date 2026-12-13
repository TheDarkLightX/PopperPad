use popperpad_core::next::{choose, Mode, Prices, Selection, Upgrade, MAX_LIMIT};
use std::cmp::Reverse;

fn oracle(rows: &[Prices], limit: usize, budget: u128) -> Selection {
    // Every base-3 word is a distinct labelled plan. Materialize the full
    // feasible set without prefix pruning, including the unaffordable plans.
    let mut plans = vec![];
    'word: for mut word in 0..3usize.pow(rows.len() as u32) {
        let mut picks = vec![];
        let mut cost = 0;
        let mut refutes = 0;
        for (index, row) in rows.iter().enumerate() {
            let digit = word % 3;
            word /= 3;
            if digit == 2 {
                continue;
            }
            let Some(price) = row[digit] else {
                continue 'word;
            };
            cost += price;
            refutes += usize::from(digit == 0);
            picks.push((
                index,
                if digit == 0 {
                    Mode::Refute
                } else {
                    Mode::Prove
                },
            ));
        }
        if picks.len() <= limit {
            plans.push(((picks.len(), refutes, Reverse(cost)), picks));
        }
    }
    let best = plans
        .iter()
        .map(|p| p.0)
        .filter(|(_, _, Reverse(c))| *c <= budget)
        .max()
        .unwrap();
    let winners: Vec<_> = plans.iter().filter(|p| p.0 == best).map(|p| &p.1).collect();
    let next_budget = plans
        .iter()
        .map(|p| p.0)
        .filter(|&score| score > best)
        .map(|(n, r, Reverse(cost))| (cost, Reverse((n, r))))
        .min()
        .map(|(budget_ms, Reverse((commands, refutations)))| Upgrade {
            budget_ms,
            commands,
            refutations,
        });
    Selection {
        timeout_ms: best.2 .0,
        tied_plans: winners.len().to_string(),
        picks: winners.into_iter().min().unwrap().clone(),
        next_budget,
    }
}

#[test]
fn all_10752_small_cases_match_unpruned_enumeration_including_ties_and_upgrades() {
    let prices = [
        [None, None],
        [None, Some(1)],
        [Some(1), None],
        [None, Some(3)],
        [Some(3), None],
        [Some(1), Some(1)],
        [Some(3), Some(1)],
        [Some(1), Some(3)],
    ];
    for code in 0..512 {
        let rows = [prices[code / 64], prices[code / 8 % 8], prices[code % 8]];
        for limit in 1..=3 {
            for cap in 0..=6 {
                assert_eq!(
                    choose(&rows, limit, Some(cap)).unwrap(),
                    oracle(&rows, limit, cap),
                    "rows {rows:?}, limit {limit}, budget {cap}"
                );
            }
        }
    }
}

#[test]
fn upgrades_respect_coverage_before_falsification() {
    let rows = [[None, Some(1)], [Some(3), Some(1)]];
    let plan = choose(&rows, 2, Some(3)).unwrap();
    assert_eq!(plan.picks, [(0, Mode::Prove), (1, Mode::Prove)]);
    assert_eq!(
        plan.next_budget,
        Some(Upgrade {
            budget_ms: 4,
            commands: 2,
            refutations: 1
        })
    );
    assert_eq!(
        choose(&rows, 2, None).unwrap().picks,
        [(0, Mode::Prove), (1, Mode::Refute)]
    );
    assert_eq!(
        choose(&rows, 1, Some(3)).unwrap().picks,
        [(1, Mode::Refute)]
    );
}

#[test]
fn exact_multiplicity_exceeds_machine_words() {
    // Pascal's triangle, independent of the scheduling recurrence.
    let mut counts = vec![num_bigint::BigUint::from(0u8); MAX_LIMIT + 1];
    counts[0] = 1u8.into();
    for _ in 0..400 {
        for i in (1..=MAX_LIMIT).rev() {
            counts[i] = &counts[i] + &counts[i - 1];
        }
    }
    let result = choose(&[[Some(1), Some(1)]; 400], MAX_LIMIT, None).unwrap();
    assert!(counts[MAX_LIMIT].bits() > 128);
    assert_eq!(result.tied_plans, counts[MAX_LIMIT].to_string());
    assert!(result
        .picks
        .iter()
        .enumerate()
        .all(|(i, p)| *p == (i, Mode::Refute)));
}

#[test]
fn bad_domains_and_overflow_return_errors() {
    assert!(choose(&[], 0, None).is_err());
    assert!(choose(&[], MAX_LIMIT + 1, None).is_err());
    assert!(choose(&[[Some(0), None]], 1, None).is_err());
    assert!(choose(&[[Some(u128::MAX), None], [Some(1), None]], 2, None).is_err());
    assert_eq!(choose(&[], 1, Some(0)).unwrap(), oracle(&[], 1, 0));
}

#[test]
fn admission_requires_one_complete_derivation_in_the_exact_scope() {
    use popperpad_core::next::{Request, State};
    use serde_json::json;
    let [h, r, e, edge, other] = [1, 2, 3, 4, 5].map(|n| format!("sha256:{n:064x}"));
    let request = json!({
        "schema":"popperpad/next-request/v1", "head":h, "limit":1,
        "budget_ms":null, "challenge":false, "context_ref":null, "contexts":[other],
        "hypotheses": {&h: {"context_ref":null, "check_recipe_refs":[r,r]}},
        "recipes": {
            &r: {"verdict_on_pass":"support","timeout_ms":1},
        },
        "evidence": {&e: {"recipe_ref":r, "subject_refs":[h], "context_ref":null,
            "evidence_kind":"check","status":"PASS"}},
        "edges": {&edge: {"to_ref":h,"edge_type":"supports","context_ref":null,"evidence_refs":[e,e]}},
        "quarantined":[]
    });
    let state = |input| {
        let request: Request = serde_json::from_value(input).unwrap();
        let report = request.plan().unwrap();
        assert_eq!(report.claims.len(), 1);
        report.claims[0].state
    };
    assert_eq!(state(request.clone()), State::Supported);
    for change in 0..9 {
        let mut altered = request.clone();
        match change {
            0 => altered["edges"][&edge]["context_ref"] = json!(other),
            1 => altered["evidence"][&e]["context_ref"] = json!(other),
            2 => altered["evidence"][&e]["subject_refs"] = json!([]),
            3 => altered["evidence"][&e]["status"] = json!("skip"),
            4 => altered["recipes"][&r]["verdict_on_pass"] = json!("refute"),
            5 => altered["quarantined"] = json!([edge]),
            6 => altered["quarantined"] = json!([e]),
            7 => altered["quarantined"] = json!([r]),
            _ => {
                let unlisted = format!("sha256:{:064x}", 6);
                altered["recipes"][&unlisted] = altered["recipes"][&r].clone();
                altered["evidence"][&e]["recipe_ref"] = json!(unlisted);
            }
        }
        assert_eq!(state(altered), State::Unknown, "change {change}");
    }
}
