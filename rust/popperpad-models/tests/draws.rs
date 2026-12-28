//! The draw of a level field, acted out part by part. Every witness knows only the lines that have reached it, and
//! shows its value when its real program says so.

#[path = "../../popperpad-commons/tests/common/mod.rs"]
mod common;
mod table;

use common::games::{field, open_all, seal, Sealed};
use common::world::Setup;
use popperpad_commons::entry::Entry;
use popperpad_commons::moves;
use popperpad_commons::pages::{Settle, Void};
use popperpad_commons::replay::{replay, Broke};
use popperpad_commons::rounds::gather;
use popperpad_commons::terms::Clock;
use popperpad_commons::{object, Ref};
use popperpad_models::arena::Game;
use popperpad_models::draw::{Draw, Move, Phase, State, DRAW};
use std::collections::{BTreeMap, BTreeSet};
use table::{resting_on, ways, Old, Table};

struct Play {
    table: Table,
    model: Draw,
    sealed: Sealed,
    /// What has reached each honest witness.
    seen: BTreeMap<&'static str, BTreeSet<Ref>>,
    /// Lines of the bad witnesses that are out, though perhaps not everywhere.
    given: usize,
    old: Old,
}

impl Play {
    /// Everything up to a lock that nobody but the host has seen.
    fn new(model: Draw) -> Self {
        // Long enough for every part of the second half to have seconds of its own.
        let clock = Clock {
            ask: 40,
            ..field().clock
        };
        let setup = Setup { clock, ..field() };
        let mut table = Table::new(setup, model.named, model.honest, 2);
        let (span, all, game) = (table.span(), table.everybody(), table.game.clone());
        table.world.now = span.start + 5;
        let sealed = seal(&mut table.world, &game, 0, &[("ana", 8)]);
        table.stamp(&all);
        table.world.now = span.close;
        table.check_in(&all);
        let before: BTreeSet<Ref> = table.world.lines().map(|line| line.id).collect();
        assert_eq!(table.host(), ["lock 0"]);
        let old = table.heads(&table.good);
        let seen = table
            .good
            .iter()
            .map(|name| (*name, before.clone()))
            .collect();
        // The bad witnesses have their values ready.
        table.drop(&table.bad.clone());
        Self {
            table,
            model,
            sealed,
            seen,
            given: 0,
            old,
        }
    }

    /// One line reaches one witness.
    fn show(&mut self, who: &'static str, line: Ref) {
        self.seen.get_mut(who).unwrap().insert(line);
    }

    /// The honest witnesses tell each other all they know.
    fn meet(&mut self) {
        let mut all: BTreeSet<Ref> = self.seen.values().flatten().copied().collect();
        let good = &self.table.good;
        let own = good
            .iter()
            .flat_map(|name| &self.table.world.people[*name].feed);
        all.extend(own.map(|line| line.id));
        self.seen.values_mut().for_each(|seen| seen.extend(&all));
    }

    /// The program of one honest witness runs once.
    fn run(&mut self, who: &'static str, drops: bool) {
        let (id, secret) = (
            self.table.world.id(who),
            self.table.world.person(who).secret,
        );
        loop {
            let (world, seen) = (&self.table.world, &self.seen[who]);
            let known = |line: &&Entry| line.feed == id || seen.contains(&line.id);
            let facts = gather(
                self.table.game.clone(),
                world.lines().filter(known),
                &world.split,
            );
            let read = replay(&facts, world);
            let mut due = moves::stamps(&facts, &read, id, world.now, world);
            if drops {
                due.extend(moves::drops(&facts, &read, id, &secret, world.now));
            }
            if due.is_empty() {
                return;
            }
            for step in due {
                self.table.world.publish(who, step);
            }
        }
    }

    fn act(&mut self, step: Move, before: &State) {
        let Move::Pass { stamp, drop, give } = step else {
            return self.settle(step, before);
        };
        let Phase::Part(part) = before.phase else {
            panic!("no part of the window")
        };
        let span = self.table.span();
        let last = self.model.few() + 1;
        let good = self.table.good.clone();
        // Each part of the second half is a few seconds long, and something can happen in its last one.
        let length = (span.drop - span.shown) / u64::from(last);
        let start = if part == 0 {
            span.close
        } else {
            span.shown + u64::from(part - 1) * length
        };
        self.table.world.now = start;
        if part > 0 {
            self.meet();
            good.iter().for_each(|name| self.run(name, true));
        }
        self.table.world.now = start + length - 1;
        if part == 0 {
            self.table.world.now = span.shown - 1;
        }
        let lock = self.table.lines(&["host"], "lock")[0];
        for (at, name) in good[..stamp.into()].iter().enumerate() {
            self.show(name, lock);
            // Those who see it in the last second stamp it, and show their value in the next part.
            self.run(name, at < drop.into());
        }
        for at in self.given..give.into() {
            let line = self.table.lines(&[self.table.bad[at]], "drop")[0];
            self.show(good[0], line);
            self.run(good[0], false);
        }
        self.given = give.into();
        assert_eq!(
            self.dropped(),
            usize::from(before.known + before.alone + drop),
            "{before:?} {step:?}"
        );
    }

    fn dropped(&self) -> usize {
        self.table.lines(&self.table.good, "drop").len()
    }

    /// The host publishes the page it likes best.
    fn settle(&mut self, step: Move, before: &State) {
        let span = self.table.span();
        let (good, bad) = (self.table.good.clone(), self.table.bad.clone());
        if let Move::Name { others, .. } = step {
            // The bad witnesses agree on what they had seen in time, and date it back.
            self.table.world.now = span.shown - 1;
            let lock = self.table.lines(&["host"], "lock")[0];
            let extra = usize::from(self.model.most()).saturating_sub(before.stamped.into());
            for name in &bad[..extra] {
                self.back(name, vec![lock]);
            }
            // They leave no trace of a value that shall not count.
            for name in bad.iter().take(others.into()) {
                let value = self.table.lines(&[name], "drop");
                let friend = bad.iter().find(|other| *other != name);
                if let Some(friend) = friend {
                    self.back(friend, value);
                }
            }
        }
        self.table.world.now = span.due;
        let all = [good.as_slice(), &bad].concat();
        self.table.check_in(&all);
        let page = self.page(step, before);
        self.table.publish("settle", &page.json());
    }

    /// A stamp with a date from before.
    fn back(&mut self, who: &str, seen: Vec<Ref>) {
        let body = object! {"game" => self.table.game.id, "seen" => seen};
        self.table.world.now = self.table.world.person(who).last().at;
        self.table.world.say(who, "stamp", body);
    }

    fn page(&self, step: Move, before: &State) -> Settle {
        let all = self.table.world.facts(&self.table.game);
        let hide: Vec<Ref> = match step {
            Move::Name { others, .. } => {
                let quiet = &self.table.bad[others.into()..];
                self.table.lines(quiet, "drop")
            }
            _ => Vec::new(),
        };
        let page = self.table.would(&self.table.without(&Old::new(), &hide));
        let page = Settle::read(&Table::page_of(&page.expect("a settlement"))).unwrap();
        let _ = before;
        resting_on(page, all.everything().upto)
    }
}

/// Every page that the model lets a dishonest host publish is accepted by readers, and the round is scored or put off
/// as the model says. So the choice that the model counts is really there.
#[test]
fn a_draw_goes_as_the_model_says() {
    for (named, honest) in [(1, 1), (3, 3), (3, 2), (5, 3)] {
        let game = Draw {
            named,
            honest,
            ..DRAW
        };
        let (mut seeds, mut counted) = (BTreeSet::new(), BTreeSet::new());
        for (state, way) in ways(&game) {
            if state.phase != Phase::Page {
                continue;
            }
            for (step, end) in game.moves(&state).1 {
                let mut play = Play::new(game);
                let mut now = game.start();
                for step in way.iter().chain([&step]) {
                    let moves = game.moves(&now).1;
                    let next = moves.iter().find(|(other, _)| other == step).unwrap().1;
                    play.act(*step, &now);
                    now = next;
                }
                let read = play.table.read();
                let what = format!("{game:?} {way:?} {step:?} {:?}", read.faults);
                assert!(!play.table.proof(), "{what}");
                let Some(Settle::Scored(page)) = read.rounds[0].settle.clone() else {
                    panic!("not settled: {what}")
                };
                let scored = matches!(end.phase, Phase::Scored { .. });
                assert_eq!(page.void.is_none(), scored, "{what}");
                if let Phase::Scored { honest, others } = end.phase {
                    assert_eq!(page.drops.len(), usize::from(honest + others), "{what}");
                    let struck = page.struck.len();
                    assert_eq!(struck, usize::from(named - honest - others), "{what}");
                }
                seeds.insert(page.seed);
                counted.insert(page.drops.len());
            }
        }
        // Another number of values is another seed, and no seed stands for a round that was put off.
        let rounds_off = usize::from(seeds.contains(&None));
        assert_eq!(seeds.len(), counted.len(), "{game:?}");
        assert_eq!(rounds_off, usize::from(counted.contains(&0)), "{game:?}");
    }
}

/// An honest value cannot be left out, and a round in which it counts is not put off.
#[test]
fn leaving_out_an_honest_value_is_proven() {
    for (named, honest) in [(3, 2), (5, 3)] {
        let game = Draw {
            named,
            honest,
            ..DRAW
        };
        let mut play = Play::new(game);
        play.act(
            Move::Pass {
                stamp: honest,
                drop: honest,
                give: 0,
            },
            &game.start(),
        );
        let mut state = State {
            stamped: honest,
            known: honest,
            phase: Phase::Part(1),
            ..game.start()
        };
        for part in 1..=game.few() + 1 {
            state.phase = Phase::Part(part);
            play.act(
                Move::Pass {
                    stamp: 0,
                    drop: 0,
                    give: 0,
                },
                &state,
            );
        }
        let terms = play.table.game.clone();
        play.table.world.now = play.table.span().drop;
        open_all(&mut play.table.world, &terms, 0, &play.sealed);
        play.table.stamp(&play.table.good.clone());
        play.table.world.now = play.table.span().due;
        play.table.check_in(&play.table.everybody());
        let hide = play.table.lines(&[play.table.good[0]], "drop");
        for old in [Old::new(), play.old[1..].to_vec()] {
            let facts = play.table.without(&old, &hide);
            let page = play
                .table
                .would(&facts)
                .or_else(|| play.table.would(&play.table.without(&Old::new(), &hide)));
            let page = Settle::read(&Table::page_of(&page.unwrap())).unwrap();
            let mut world = play.table.world.people["host"].feed.len();
            play.table
                .publish("settle", &resting_on(page, facts.everything().upto).json());
            let faults = play.table.read().faults;
            assert!(
                faults
                    .iter()
                    .any(|fault| matches!(fault.what, Broke::LeftOut | Broke::TooSoon)),
                "{faults:?}"
            );
            play.table
                .world
                .person("host")
                .feed
                .truncate(std::mem::take(&mut world));
        }
        let _ = Void::Draw;
    }
}
