//! Independent arithmetic, reachability and failure precedence checks.
use popperpad_core::decisions::{
    service_plan, Control, Evidence, Gate, Intent, JournalFacts, ServiceError, ServicePlan,
    Verdict, MAX_PRICE, MAX_UNITS,
};

fn reference(credit: u64, spent: u64, price: u64, facts: JournalFacts) -> ServicePlan {
    if facts.original && facts.verified {
        if let Some(left) = credit.checked_sub(spent) {
            if facts.repeated {
                return ServicePlan::Replay { spent };
            }
            if price > 0 && price <= left {
                return ServicePlan::Charge {
                    next_spent: credit - (left - price),
                    remaining: left - price,
                };
            }
        }
    }
    ServicePlan::Refuse { spent }
}

#[test]
fn service_includes_large_amounts_zero_and_exhausted_replay() {
    let numbers = [
        0,
        1,
        2,
        3,
        4,
        MAX_PRICE - 1,
        MAX_PRICE,
        MAX_PRICE + 1,
        MAX_UNITS - MAX_PRICE,
        MAX_UNITS - 1,
        MAX_UNITS,
    ];
    let mut decisions = [0; 3];
    for credit in numbers {
        for spent in numbers {
            for price in numbers.into_iter().filter(|p| *p <= MAX_PRICE) {
                for flags in 0..8 {
                    let facts = JournalFacts {
                        original: flags & 4 != 0,
                        repeated: flags & 2 != 0,
                        verified: flags & 1 != 0,
                    };
                    let actual = service_plan(credit, spent, price, facts).unwrap();
                    assert_eq!(actual, reference(credit, spent, price, facts));
                    match actual {
                        ServicePlan::Refuse { .. } => decisions[0] += 1,
                        ServicePlan::Replay { .. } => decisions[1] += 1,
                        ServicePlan::Charge {
                            next_spent,
                            remaining,
                        } => {
                            assert_eq!(next_spent, spent + price);
                            assert_eq!(next_spent + remaining, credit);
                            assert!(spent < next_spent);
                            decisions[2] += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(decisions.iter().all(|count| *count > 0));
    assert_eq!(decisions.iter().sum::<usize>(), 6776);
}

#[test]
fn invalid_amounts_fail_even_on_replay_or_missing_authority() {
    for original in [true, false] {
        let facts = JournalFacts {
            original,
            repeated: true,
            verified: true,
        };
        for (credit, spent, price) in [
            (MAX_UNITS + 1, 0, 1),
            (0, MAX_UNITS + 1, 1),
            (0, 0, MAX_PRICE + 1),
            (0, u64::MAX, u64::MAX),
        ] {
            assert_eq!(
                service_plan(credit, spent, price, facts),
                Err(ServiceError::OutOfRange)
            );
        }
    }
}

#[test]
fn two_new_positive_readings_are_required_after_every_hold() {
    assert_eq!(Control::from_local("unknown"), Control::Disabled);
    for state in [Gate::Hold, Gate::FirstClear, Gate::Ready, Gate::Stopped] {
        for control in [Control::Disabled, Control::Paused, Control::Enabled] {
            for live in [false, true] {
                for clear in [None, Some(false), Some(true)] {
                    let next = state.poll(control, live, clear).unwrap();
                    let terminated =
                        state == Gate::Stopped || !live || control == Control::Disabled;
                    let good = control == Control::Enabled && clear == Some(true);
                    assert_eq!(next == Gate::Stopped, terminated);
                    assert_eq!(next == Gate::Hold, !terminated && !good);
                    assert_eq!(
                        next == Gate::FirstClear,
                        !terminated && good && state == Gate::Hold
                    );
                    assert_eq!(next.permitted(), !terminated && good && state != Gate::Hold);
                }
            }
        }
    }
}

#[test]
fn aggregation_order_repetition_and_mixed_outcomes() {
    use Verdict::{Fail, Inconclusive, Pass};
    for intent in [Intent::Prove, Intent::Refute] {
        assert!(!intent.applies("neutral"));
        assert!(!intent.applies(""));
        assert_eq!(intent.applies("support"), intent == Intent::Prove);
        assert_eq!(intent.applies("refute"), intent == Intent::Refute);
        for len in 0..=6 {
            for mut pattern in 0..3_usize.pow(len) {
                let mut categories = Vec::new();
                for _ in 0..len {
                    categories.push([Pass, Fail, Inconclusive][pattern % 3]);
                    pattern /= 3;
                }
                let actual = categories
                    .iter()
                    .copied()
                    .fold(Evidence::default(), Evidence::observe)
                    .decide(intent);
                let priority = match intent {
                    Intent::Prove => [Fail, Pass, Inconclusive],
                    Intent::Refute => [Pass, Inconclusive, Fail],
                };
                let expected = priority
                    .into_iter()
                    .find(|v| categories.contains(v))
                    .unwrap_or(Inconclusive);
                assert_eq!(actual, Ok(expected));
            }
        }
    }
}
