//! A line that a page leaves out: every way that up to eight witnesses can treat it.
//!
//! This counts cases directly and shares nothing with the game in `popperpad_models::host`.

/// The host publishes without the line as soon as this allows it.
#[derive(Clone, Copy, PartialEq)]
enum Waits {
    ForSomeTime,
    ByCount,
}

struct Group {
    named: u8,
    honest: u8,
}

impl Group {
    const fn most(&self) -> u8 {
        self.named / 2 + 1
    }

    const fn few(&self) -> u8 {
        self.named - self.most() + 1
    }
}

fn groups(right: impl Fn(&Group) -> bool) -> Vec<Group> {
    let all = (1..=8).flat_map(|named| (0..=named).map(move |honest| Group { named, honest }));
    all.filter(right).collect()
}

/// In how many cases an honest host is stopped for leaving out a line. `stories`: the stamps of a witness count
/// although the page quotes another story of the same witness.
fn stopped(group: &Group, waits: Waits, stories: bool) -> u64 {
    let (honest, bad) = (group.honest, group.named - group.honest);
    let mut count = 0;
    // Honest witnesses who stamped it in time, those of them the host has heard, and the others it has heard.
    for stamped in 0..=honest {
        for with in 0..=stamped {
            for without in 0..=honest - stamped {
                for bad_with in 0..=bad {
                    for bad_without in 0..=bad - bad_with {
                        let heard = with + without + bad_with + bad_without;
                        let blamed = with + bad_with + group.named - heard >= group.few();
                        if heard < group.most() || waits == Waits::ByCount && blamed {
                            continue;
                        }
                        // Whoever was silent can still stamp it with an old date.
                        let later = stamped + bad - bad_without;
                        let turned = if stories { 0..=bad_without } else { 0..=0 };
                        let proofs = turned.filter(|more| later + more >= group.few());
                        count += proofs.count() as u64;
                    }
                }
            }
        }
    }
    count
}

fn total(right: impl Fn(&Group) -> bool, waits: Waits, stories: bool) -> u64 {
    let all = groups(right);
    all.iter().map(|group| stopped(group, waits, stories)).sum()
}

#[test]
fn an_honest_host_is_never_stopped_if_it_waits_by_count() {
    let mostly = |group: &Group| group.honest >= group.most();
    assert_eq!(total(mostly, Waits::ByCount, false), 0);
    assert!(total(mostly, Waits::ForSomeTime, false) > 0);
    assert!(total(mostly, Waits::ByCount, true) > 0);
    // Even with half of them honest, but then it may have to wait for ever.
    assert_eq!(
        total(
            |group| 2 * group.honest == group.named,
            Waits::ByCount,
            false
        ),
        0
    );
}

/// The other side of the same number: honest witnesses alone can prove that a line was left out.
#[test]
fn a_line_that_every_honest_witness_stamped_cannot_be_left_out() {
    for group in groups(|_| true) {
        let proven = group.honest >= group.few();
        let half = 2 * group.honest >= group.named;
        assert_eq!(proven, half, "{} of {}", group.honest, group.named);
    }
}
