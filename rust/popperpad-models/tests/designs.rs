//! The table of whole designs, and why each rejected one is rejected.

use popperpad_models::designs::Check::*;
use popperpad_models::designs::{
    all, judge, rise, second_key, Access, Answers, Check, Design, Pay, Rise, STEP,
};

/// The checks that a design fails, worked out by hand from how it pays and who gets work.
fn wanted(design: &Design) -> Vec<Check> {
    let (pay, access) = (design.pay, design.access);
    let mut out = Vec::new();
    // More keys help where a seat goes with a key, unless the winner takes everything.
    if access == Access::PerKey && pay != Pay::Winner {
        out.push(SplittingNeverPays);
    }
    if pay == Pay::Quadratic {
        out.push(PoolingNeverPays);
    }
    // A copy of a small answer never wins, and in a race there is nothing left for the copier.
    let nothing = pay == Pay::Winner || pay == Pay::PerUnit && access == Access::Race;
    if design.answers == Answers::Open && !nothing {
        out.push(CopyingNeverPays);
    }
    // The large machine takes the work, the prize, or most of the pot.
    let small = matches!(pay, Pay::PotShare | Pay::PerUnit) && access != Access::Race;
    if !small {
        out.push(ASmallPlayerKeepsItsPlace);
    }
    out
}

#[test]
fn four_of_forty_eight_designs_pass_every_check() {
    let found: Vec<_> = all().into_iter().map(judge).collect();
    assert_eq!(found.len(), 48);
    for one in &found {
        assert_eq!(one.fails, wanted(&one.design), "{:?}", one.design);
    }
    let passed: Vec<_> = found.iter().filter(|one| one.fails.is_empty()).collect();
    assert_eq!(passed.len(), 4);
    for one in passed {
        let design = one.design;
        assert_eq!(
            (design.access, design.answers),
            (Access::PerSeat, Answers::Sealed)
        );
        // Only a price for each piece of work leaves the laptop with all it had before the large machine came.
        let lost = if design.pay == Pay::PerUnit { 0 } else { 200 };
        assert_eq!(
            (one.laptop.hundredths(), one.lost.hundredths()),
            (400, lost)
        );
    }
}

#[test]
fn a_contest_makes_people_work_for_nothing() {
    for one in all().into_iter().map(judge) {
        let contest = one.design.access == Access::Race && one.design.pay != Pay::PerUnit;
        assert_eq!(
            one.unpaid,
            if contest { 780 } else { 0 },
            "{:?}",
            one.design
        );
    }
}

/// Every group of up to three people with scores up to 8.
#[test]
fn a_second_key_pays_only_where_every_margin_is_paid() {
    let mut gains = 0;
    for mine in 1..=8 {
        for one in 0..=8 {
            for other in 0..=8 {
                let others = [one, other];
                assert_eq!(second_key(Rise::Best, mine, &others), None);
                let below = others
                    .iter()
                    .filter(|score| **score < mine)
                    .max()
                    .unwrap_or(&0);
                let gain = second_key(Rise::Margins, mine, &others);
                gains += u64::from(gain.is_some());
                // Two scores below mine that are not next to each other leave room for a key in between.
                if *below > 0 && mine > *below {
                    assert!(gain.is_some(), "{mine} against {others:?}");
                }
            }
        }
    }
    assert!(gains > 0);
    // One person with 9, others with 7 and 4: a 3 under a second key takes most of what the 4 would have had.
    let (gain, score) = second_key(Rise::Margins, 9, &[7, 4]).unwrap();
    assert_eq!((gain / STEP, score), (3, 3));
    // Both ways pay out the whole rise and no more.
    for rule in [Rise::Best, Rise::Margins] {
        assert_eq!(rise(rule, &[9, 7, 4]).iter().sum::<u64>(), 9 * STEP);
    }
}
