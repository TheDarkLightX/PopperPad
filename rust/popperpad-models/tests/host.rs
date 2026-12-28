//! An honest host who misses a line. In every state of the model its real program waits or publishes as the model says,
//! and nothing that bad witnesses can still write afterwards makes it look guilty.

#[path = "../../popperpad-commons/tests/common/mod.rs"]
mod common;
mod table;

use common::games::{relay, seal};
use popperpad_commons::object;
use popperpad_models::arena::{reach, Game};
use popperpad_models::host::{Host, Phase, State, HOST};
use table::{Old, Table};

const DAYS: u64 = 86_400;

/// Eve seals an answer in the last moment, and only some witnesses get it. This is what everybody has written, and
/// what of it has reached the host.
struct Scene {
    table: Table,
    host_has: Old,
    without_line: bool,
}

fn scene(game: &Host, state: &State) -> Scene {
    let mut table = Table::new(relay(), game.named, game.honest, 2);
    let (span, terms) = (table.span(), table.game.clone());
    let (good, bad) = (table.good.clone(), table.bad.clone());
    table.world.now = span.start + 5;
    seal(&mut table.world, &terms, 0, &[("eve", 8)]);
    table.stamp(&good[..state.stamped.into()]);
    table.stamp(&bad[..state.bad_with.into()]);
    table.world.now = span.close;
    table.check_in(&good);
    let heard = usize::from(state.bad_with + state.bad_without);
    table.check_in(&bad[..heard]);
    // A feed of which nothing has arrived is an old copy that ends before its first line in this game.
    let (with, without) = good.split_at(state.stamped.into());
    let unheard = with.iter().skip(state.heard_with.into());
    let unheard = unheard.chain(without.iter().skip(state.heard_without.into()));
    let nothing = |name: &&'static str| (*name, u64::MAX);
    let host_has = unheard.map(nothing).collect();
    if state.late {
        table.world.now = span.close + 10 * DAYS;
    }
    Scene {
        table,
        host_has,
        without_line: !state.has_line,
    }
}

impl Scene {
    /// What the host's own program does with what it has.
    fn publishes(&mut self) -> bool {
        // People who have written nothing have no last line that could be cut off, so their lines are hidden by name.
        let quiet: Vec<&str> = self.host_has.iter().map(|(name, _)| *name).collect();
        let mut hide = self.table.lines(&quiet, "stamp");
        if self.without_line {
            hide.extend(self.table.lines(&["eve"], "seal"));
        }
        let facts = self.table.known(&Old::new(), &hide);
        let Some(due) = self.table.would(&facts) else {
            return false;
        };
        assert_eq!(due.kind, "lock");
        self.table.world.publish("host", due);
        true
    }

    /// Bad witnesses who were silent stamp the line with a date from before the deadline, and those who were heard
    /// tell a second story in which they had stamped it all along.
    fn revenge(&mut self, state: &State) {
        let eve = self.table.lines(&["eve"], "seal");
        let body = object! {"game" => self.table.game.id, "seen" => eve};
        let bad = self.table.bad.clone();
        let heard = usize::from(state.bad_with + state.bad_without);
        let before = self.table.span().close - 1;
        let now = std::mem::replace(&mut self.table.world.now, before);
        for name in &bad[heard..] {
            self.table.world.say(name, "stamp", body.clone());
        }
        for name in &bad[state.bad_with.into()..heard] {
            // Another line under the number of their only one.
            let first = std::mem::take(&mut self.table.world.person(name).feed);
            self.table.world.say(name, "stamp", body.clone());
            self.table.world.person(name).feed.extend(first);
        }
        self.table.world.now = now;
    }
}

#[test]
fn an_honest_host_waits_as_the_model_says_and_is_never_blamed() {
    let (mut published, mut waited) = (0, 0);
    for (named, honest) in [(1, 1), (3, 2), (4, 3)] {
        let game = Host {
            named,
            honest,
            ..HOST
        };
        let (states, _) = reach(&game);
        for state in states.iter().filter(|state| state.phase == Phase::Deciding) {
            let mut scene = scene(&game, state);
            let (_, moves) = game.moves(state);
            let wanted = moves[0].1.phase != Phase::Listening;
            assert_eq!(scene.publishes(), wanted, "{game:?} {state:?}");
            if wanted {
                published += 1;
                scene.revenge(state);
                let faults = scene.table.read().faults;
                assert!(!scene.table.proof(), "{game:?} {state:?} {faults:?}");
            } else {
                waited += 1;
            }
        }
    }
    println!("published in {published} states and waited in {waited}");
    assert!(published > 0 && waited > 0);
}
