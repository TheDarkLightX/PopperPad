//! A game with honest and bad witnesses, who do and see what a test tells them.
//!
//! Honest people use the real programs. A dishonest host does not, so its pages are made here: with the real rules,
//! as if some lines did not exist.
#![allow(dead_code)]

use crate::common::world::{Setup, World, PATIENCE};
use popperpad_commons::entry::Entry;
use popperpad_commons::moves::{self, Desk, Move};
use popperpad_commons::pages::{First, Lock, Settle};
use popperpad_commons::replay::{replay, Game};
use popperpad_commons::rounds::{gather, window, Facts, Upto, Window};
use popperpad_commons::terms::{Clock, Terms};
use popperpad_commons::verdicts::on_record;
use popperpad_commons::{object, page, Json, Ref};
use popperpad_models::arena::Game as Model;
use std::collections::BTreeMap;

const GOOD: [&str; 5] = ["wit", "wit2", "wit3", "wit4", "wit5"];
const BAD: [&str; 4] = ["bad", "bad2", "bad3", "bad4"];

/// An old copy: what this person wrote after the line with this number is not in it.
pub type Old = Vec<(&'static str, u64)>;

pub struct Table {
    pub world: World,
    pub game: Terms,
    pub good: Vec<&'static str>,
    pub bad: Vec<&'static str>,
    /// The round under way.
    pub n: u64,
}

impl Table {
    pub fn new(setup: Setup, named: u8, honest: u8, rounds: u64) -> Self {
        let good = GOOD[..usize::from(honest)].to_vec();
        let bad = BAD[..usize::from(named - honest)].to_vec();
        let clock = Clock {
            rounds,
            ..setup.clock
        };
        let setup = Setup {
            witnesses: [good.clone(), bad.clone()].concat(),
            clock,
            ..setup
        };
        let mut world = World::new();
        // Everybody has written something, so there is an old copy of every feed.
        world.note(&setup.witnesses);
        let game = world.open("host", &setup);
        if game.drawn() {
            world.pledge(&game, &setup.witnesses);
        }
        for name in ["ana", "cam", "host"] {
            world.person(name);
        }
        Self {
            world,
            game,
            good,
            bad,
            n: 0,
        }
    }

    pub fn span(&self) -> Window {
        window(&self.game, self.n)
    }

    pub fn everybody(&self) -> Vec<&'static str> {
        [&self.good[..], &self.bad[..]].concat()
    }

    pub fn stamp(&mut self, who: &[&str]) {
        self.world.stamp(&self.game, who);
    }

    pub fn drop(&mut self, who: &[&str]) {
        self.world.drop(&self.game, who);
    }

    /// Everybody who is a witness writes that a deadline is over.
    pub fn check_in(&mut self, who: &[&str]) {
        self.world.check_in(&self.game, who);
    }

    /// The number of the last line of each of these people.
    pub fn heads(&self, who: &[&'static str]) -> Old {
        let last = |name: &&str| {
            self.world.people[*name]
                .feed
                .last()
                .map_or(0, |line| line.seq)
        };
        who.iter().map(|name| (*name, last(name))).collect()
    }

    /// What somebody knows who has only old copies of some feeds, and not these lines. A liar does not mention that
    /// others speak of lines it lacks, so that is left out.
    pub fn without(&self, old: &Old, hide: &[Ref]) -> Facts {
        let mut facts = self.known(old, hide);
        facts.lacking.clear();
        facts
    }

    pub fn known(&self, old: &Old, hide: &[Ref]) -> Facts {
        let old: Vec<_> = old
            .iter()
            .map(|(name, last)| (self.world.people[*name].id, *last))
            .collect();
        let known = |line: &&Entry| {
            let cut = old
                .iter()
                .any(|(who, last)| line.feed == *who && line.seq > *last);
            !cut && !hide.contains(&line.id)
        };
        let lines = self.world.lines().filter(known);
        gather(self.game.clone(), lines, &self.world.split)
    }

    /// What the real program of the host does now.
    pub fn host(&mut self) -> Vec<String> {
        self.world.host(&self.game, "host")
    }

    /// What that program would publish if it knew only this much.
    pub fn would(&self, facts: &Facts) -> Option<Move> {
        let desk = Desk {
            now: self.world.now,
            invited: &self.world.invited,
            settlements: &self.world.settlements,
            patience: PATIENCE,
        };
        moves::host_move(facts, &replay(facts, &self.world), &desk, &self.world)
    }

    pub fn publish(&mut self, kind: &str, page: &Json) {
        let (name, raw) = page::write(page).unwrap();
        self.world.put_bytes(raw);
        let body = object! {"game" => self.game.id, "round" => self.n, "page" => name};
        self.world.say("host", kind, body);
    }

    pub fn read(&self) -> Game {
        self.world.read(&self.game)
    }

    /// The host broke a rule, for everybody to see.
    pub fn proof(&self) -> bool {
        self.read().faults.iter().any(|fault| fault.what.stops())
    }

    /// By the host's pages, or by the lines alone where it wrote none that count.
    pub fn owed(&self, who: &str) -> bool {
        let (facts, read, who) = (
            self.world.facts(&self.game),
            self.read(),
            self.world.people[who].id,
        );
        let record = on_record(&facts, &read, &self.world, self.world.now);
        read.owed.contains_key(&who) || record.contains_key(&who)
    }

    /// The lock that is out, as readers accept it.
    pub fn lock(&self) -> (Ref, Lock) {
        let read = self.read();
        let round = read.rounds.last().expect("a lock");
        match &round.first {
            First::Lock(page) => (round.first_line, page.clone()),
            First::Deal(_) => panic!("not a sealed game"),
        }
    }

    /// Lines of one kind by these people.
    pub fn lines(&self, who: &[&str], kind: &str) -> Vec<Ref> {
        let feeds = who.iter().map(|name| &self.world.people[*name].feed);
        let lines = feeds.flatten().filter(|line| line.kind == kind);
        lines.map(|line| line.id).collect()
    }

    /// The bytes of the page that a move of the host publishes.
    pub fn page_of(due: &Move) -> Json {
        let name = Ref::parse(due.body.get("page").unwrap().as_str().unwrap()).unwrap();
        page::read(due.page.as_ref().unwrap(), &name).unwrap()
    }
}

/// Let a page rest on other lines than it did.
#[must_use]
pub fn resting_on(page: Settle, upto: Upto) -> Settle {
    match page {
        Settle::Paid(page) => Settle::Paid(popperpad_commons::pages::Paid { upto, ..page }),
        Settle::Scored(page) => Settle::Scored(popperpad_commons::pages::Scored { upto, ..page }),
    }
}

/// One way to reach each state of a game.
#[must_use]
pub fn ways<G: Model>(game: &G) -> BTreeMap<G::State, Vec<G::Move>> {
    let mut out = BTreeMap::from([(game.start(), Vec::new())]);
    let mut next = vec![game.start()];
    while let Some(state) = next.pop() {
        let way = out[&state].clone();
        for (step, to) in game.moves(&state).1 {
            if !out.contains_key(&to) {
                out.insert(to.clone(), [way.as_slice(), &[step]].concat());
                next.push(to);
            }
        }
    }
    out
}
