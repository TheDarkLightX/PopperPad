//! Who gets work, by the real rules: nobody with a seat waits longer than the model says, and a request that is left
//! out is proven or leaves a mark.

#[path = "../../popperpad-commons/tests/common/mod.rs"]
mod common;
mod table;

use common::games::{ask, sweep};
use common::world::{Setup, World};
use popperpad_commons::replay::Broke;
use popperpad_commons::rounds::{deal_page, History, Seating};
use popperpad_commons::terms::Terms;
use popperpad_commons::{object, Key, Ref};
use std::collections::BTreeMap;
use table::{Old, Table};

struct Queue {
    terms: Terms,
    ana: Key,
    others: Vec<Key>,
    seating: Seating,
    /// Changes the lines, and with them who comes first among those who waited equally long.
    luck: u64,
    /// Longest wait so far, in rounds.
    longest: u64,
}

impl Queue {
    /// Ana asks in every round, and the host lets any of the others ask as well. Returns when Ana gets work.
    fn play(&mut self, n: u64, history: &History) {
        for some in 0..1_usize << self.others.len() {
            let chosen = (0..self.others.len()).filter(|at| some >> at & 1 == 1);
            let people = chosen.map(|at| self.others[at]).chain([self.ana]);
            // Everybody else asks for all there is.
            let row = |who: Key| {
                (
                    who,
                    (9, Ref::of(format!("{who} {n} {}", self.luck).as_bytes())),
                )
            };
            let asks: BTreeMap<Key, (u64, Ref)> = people.map(row).collect();
            let page = deal_page(&self.terms, n, &asks, history, &self.seating);
            if page.dealt.iter().any(|(who, _)| *who == self.ana) {
                self.longest = self.longest.max(n + 1);
                continue;
            }
            let mut after = history.clone();
            after.dealt(&page);
            assert!(n < 9, "nobody waits as long as this");
            self.play(n + 1, &after);
        }
    }
}

/// Every choice of the host in every round.
#[test]
fn nobody_with_a_seat_waits_longer_than_the_model_says() {
    for (budget, others) in [(1, 0), (1, 1), (1, 2), (1, 3), (2, 1), (2, 3), (3, 4)] {
        let mut world = World::new();
        let reward = object! {"unit" => "credits", "rate" => 2, "budget" => budget};
        let terms = world.open("host", &Setup { reward, ..sweep() });
        let ana = world.id("ana");
        let others: Vec<Key> = (0..others)
            .map(|k| world.id(&format!("other {k}")))
            .collect();
        let own = others.iter().copied().chain([ana]).collect();
        let seating = Seating {
            own,
            ..Seating::default()
        };
        let count = others.len() as u64;
        let mut queue = Queue {
            terms,
            ana,
            others,
            seating,
            luck: 0,
            longest: 0,
        };
        // Enough for Ana to come last among four once.
        while queue.luck < 8 {
            queue.play(0, &History::default());
            queue.luck += 1;
        }
        // Everybody ahead of Ana is served once, and then it is her turn.
        assert_eq!(
            queue.longest,
            count / budget + 1,
            "{budget} for {count} others"
        );
    }
}

/// Ana's request reaches the honest witnesses, and the deal does not name it.
#[test]
fn a_request_that_is_left_out_leaves_a_mark() {
    for (named, honest) in [(1, 1), (3, 2), (5, 3)] {
        for stamped in [false, true] {
            let mut table = Table::new(sweep(), named, honest, 2);
            let (span, terms, good) = (table.span(), table.game.clone(), table.good.clone());
            table.world.now = span.start - 10;
            let before = table.heads(&good);
            ask(&mut table.world, &terms, 0, &[("ana", 1), ("cam", 1)]);
            table.stamp(&good);
            // The bad ones confirm everybody but her.
            let cam = object! {"game" => terms.id, "seen" => table.lines(&["cam"], "ask")};
            for name in table.bad.clone() {
                table.world.say(name, "stamp", cam.clone());
            }
            if stamped {
                table.stamp(&["host"]);
            }
            table.world.now = span.start;
            table.check_in(&table.everybody());
            // As few honest witnesses are quoted as it takes.
            let needed = (usize::from(named) / 2 + 1).saturating_sub(table.bad.len());
            let old: Old = before
                .iter()
                .skip(needed.min(good.len() - 1))
                .copied()
                .collect();
            let hide = table.lines(&["ana"], "ask");
            table.world.now = span.start + common::world::PATIENCE;
            let due = table.would(&table.without(&old, &hide)).expect("a deal");
            table.publish("deal", &Table::page_of(&due));
            let faults: Vec<Broke> = table.read().faults.iter().map(|fault| fault.what).collect();
            let wanted = if stamped {
                Broke::LeftOut
            } else {
                Broke::Unheard
            };
            assert_eq!(faults, [wanted], "{named} {honest}");
        }
    }
}
