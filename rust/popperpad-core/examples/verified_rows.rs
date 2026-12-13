//! Emit observations, never proof text. The replay script admits only the
//! bounded decimal lists and Lean supplies the statements and proof method.
#![forbid(unsafe_code)]

use popperpad_core::decisions::{Control, Evidence, Gate, Intent, Verdict};

// Exercise every fact combination, including combinations which cannot be
// projected from a concrete journal. No public API accepts raw flags in lieu
// of checking the amounts.
#[path = "../src/generated/service.rs"]
mod service;

fn main() {
    let mut codes = Vec::new();
    for i in 0_i128..64 {
        let bits: Vec<i128> = (0..6).rev().map(|bit| (i >> bit) & 1).collect();
        let [action] = service::transition(&bits).expect("admitted flags");
        codes.push(action);
    }
    println!("{codes:?}");

    let mut states = Vec::new();
    for state in [Gate::Hold, Gate::FirstClear, Gate::Ready, Gate::Stopped] {
        for control in [Control::Disabled, Control::Paused, Control::Enabled] {
            for live in [false, true] {
                for clear in [false, true] {
                    let next = state
                        .poll(control, live, Some(clear))
                        .expect("admitted poll");
                    states.push(next as u8);
                }
            }
        }
    }
    println!("{states:?}");

    let mut results = Vec::new();
    for intent in [Intent::Prove, Intent::Refute] {
        for mask in 0..8 {
            let mut evidence = Evidence::default();
            for (bit, category) in [
                (4, Verdict::Pass),
                (2, Verdict::Fail),
                (1, Verdict::Inconclusive),
            ] {
                if mask & bit != 0 {
                    evidence = evidence.observe(category);
                }
            }
            results.push(match evidence.decide(intent).expect("admitted sequence") {
                Verdict::Inconclusive => 0,
                Verdict::Pass => 1,
                Verdict::Fail => 2,
            });
        }
    }
    println!("{results:?}");
}
