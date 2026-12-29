//! Whole games in a network with delays, played by honest and dishonest people who draw their tactics by lot.
//!
//! Lines and bytes need a second or two between honest computers, which pass on whatever they get. Dishonest people
//! decide who gets what and when, and work together. More than half of the witnesses are honest and awake. Then:
//!
//! - an honest host is never stopped, whoever looks and however little they have,
//! - every round of an honest host is settled, and nothing in it changes when a reader learns more,
//! - an honest player's line that the honest witnesses had in time is counted, or the host is stopped or marked,
//! - nobody honest is blamed for anything, and two readers with the same lines agree.

mod common;

use common::dice::Dice;
use popperpad_commons::entry::{self, Draft, Entry};
use popperpad_commons::moves::{self, Desk, Move};
use popperpad_commons::pages::{First, Settle};
use popperpad_commons::replay::{replay, Broke, Game, Settlements};
use popperpad_commons::rounds::{gather, window, Facts, Invited, World};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::{self, Play, Terms};
use popperpad_commons::value::{decode, encode, uint, Bounds, MAX_INT};
use popperpad_commons::{object, plan, Error, Json, Key, Keys, Ref, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

const NEVER: u64 = u64::MAX;
/// Seconds an honest host waits before it deals without witnesses.
const PATIENCE: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Host,
    Witness,
    Player,
}

struct Person {
    id: Key,
    role: Role,
    honest: bool,
    /// The end of the feed: name, number and date.
    last: Option<(Ref, u64, u64)>,
    /// Seal -> (answer, salt)
    kept: BTreeMap<Ref, (Ref, Bytes)>,
    /// The rounds sealed for, and how often.
    tries: BTreeMap<u64, usize>,
    view: Option<View>,
}

#[derive(Clone)]
struct View {
    /// How many lines and answers it was made from. Nothing ever goes away.
    from: (usize, usize),
    facts: Rc<Facts>,
    game: Rc<Game>,
}

/// Something on its way: when each person has it.
struct Sent<T> {
    what: T,
    at: Vec<u64>,
}

/// Something a dishonest person will do later.
struct Plan {
    when: u64,
    who: usize,
    step: Move,
    answer: Option<Vec<u8>>,
    to: Vec<usize>,
    dated: u64,
}

struct Arena {
    dice: Dice,
    now: u64,
    people: Vec<Person>,
    lines: Vec<Sent<Entry>>,
    place: BTreeMap<Ref, usize>,
    bytes: BTreeMap<Ref, Sent<Arc<[u8]>>>,
    plans: Vec<Plan>,
    game: Option<Terms>,
}

/// What one person can look up, or everything there is.
struct Eyes<'a>(&'a Arena, Option<usize>);

impl World for Eyes<'_> {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        let sent = self.0.bytes.get(name)?;
        let here = self.1.is_none_or(|who| sent.at[who] <= self.0.now);
        here.then(|| sent.what.clone())
    }

    fn score(
        &self,
        _: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        _: Option<&Bytes>,
    ) -> Result<u64> {
        let bounds = Bounds {
            bytes: 200,
            depth: 1,
            nodes: 5,
        };
        let value = decode(answer, bounds)?;
        if value.get("shard").and_then(Json::as_u64) != shard {
            return Err(Error::value("the answer to another question"));
        }
        uint(value.get("score").unwrap_or(&Json::Null), MAX_INT)
    }

    /// These tests give a reader every line.
    fn gap(&self, _: &Ref) -> Option<Ref> {
        None
    }
}

/// The way to every number in a value: which entry to take at each level.
fn numbers(value: &Json, way: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    let inside: Vec<&Json> = match value {
        Json::Object(map) => map.values().collect(),
        Json::Array(rows) => rows.iter().collect(),
        _ => Vec::new(),
    };
    if value.as_u64().is_some() {
        out.push(way.clone());
    }
    for (i, value) in inside.into_iter().enumerate() {
        way.push(i);
        numbers(value, way, out);
        way.pop();
    }
}

fn right(shard: Option<u64>, score: u64) -> Vec<u8> {
    let value = match shard {
        Some(shard) => object! {"score" => score, "shard" => shard},
        None => object! {"score" => score},
    };
    encode(&value).unwrap()
}

fn of(body: &Json, name: &str) -> u64 {
    body.get(name).and_then(Json::as_u64).unwrap_or(0)
}

impl Arena {
    // --- the network ---------------------------------------------------------------------------------------------

    /// Honest people pass everything on within two seconds.
    fn spread(&mut self, mut at: Vec<u64>, before: Option<&[u64]>) -> Vec<u64> {
        if let Some(before) = before {
            // Nobody takes a line without the one it follows.
            at.iter_mut()
                .zip(before)
                .for_each(|(at, before)| *at = (*at).max(*before));
        }
        let honest = self
            .people
            .iter()
            .zip(&at)
            .filter(|(person, _)| person.honest);
        let first = honest.map(|(_, at)| *at).min().unwrap_or(NEVER);
        for at in &mut at {
            *at = (*at).min(first.saturating_add(1 + self.dice.below(2) as u64));
        }
        at
    }

    /// Only the people in `to` get something, and whoever wrote it has it at once.
    fn reach(&mut self, who: usize, to: &[usize]) -> Vec<u64> {
        let mut at = vec![NEVER; self.people.len()];
        for other in to {
            at[*other] = self.now + self.dice.below(2) as u64;
        }
        at[who] = self.now;
        at
    }

    fn everybody(&self) -> Vec<usize> {
        (0..self.people.len()).collect()
    }

    fn put(&mut self, who: usize, raw: Vec<u8>, to: &[usize]) -> Ref {
        let name = Ref::of(&raw);
        let mut at = self.reach(who, to);
        if let Some(old) = self.bytes.get(&name) {
            at.iter_mut()
                .zip(&old.at)
                .for_each(|(at, old)| *at = (*at).min(*old));
        }
        let at = self.spread(at, None);
        self.bytes.insert(
            name,
            Sent {
                what: raw.into(),
                at,
            },
        );
        name
    }

    /// Writes a line after the last one of its author.
    fn say(&mut self, who: usize, kind: &str, body: Json, to: &[usize], dated: u64) -> Ref {
        let last = self.people[who].last;
        self.say_after(who, last, kind, body, to, dated)
    }

    /// The same after any earlier line, so there can be two with one number.
    fn say_after(
        &mut self,
        who: usize,
        last: Option<(Ref, u64, u64)>,
        kind: &str,
        body: Json,
        to: &[usize],
        dated: u64,
    ) -> Ref {
        let dated = last.map_or(dated, |(_, _, at)| dated.max(at));
        let seq = last.map_or(0, |(_, seq, _)| seq + 1);
        let feed = self.people[who].id;
        let draft = Draft {
            keys: Keys {
                line: feed.0,
                bind: feed.0,
            },
            seq,
            prev: last.map(|(id, _, _)| id),
            at: dated,
            kind,
            body,
        };
        // The store checks keys and signatures. The rules never look at them.
        let line = entry::write(draft, |_| [0; 64]).expect("a line");
        let line = Entry { feed, ..line };
        let id = line.id;
        if self.place.contains_key(&id) {
            return id;
        }
        let before = last.map(|(id, _, _)| self.lines[self.place[&id]].at.clone());
        let at = self.reach(who, to);
        let at = self.spread(at, before.as_deref());
        self.place.insert(id, self.lines.len());
        self.lines.push(Sent { what: line, at });
        self.people[who].last = Some((id, seq, dated));
        id
    }

    fn view(&mut self, who: usize) -> View {
        let here = |sent: &&Sent<Entry>| sent.at[who] <= self.now;
        let from = (
            self.lines.iter().filter(here).count(),
            self.bytes
                .values()
                .filter(|sent| sent.at[who] <= self.now)
                .count(),
        );
        if let Some(view) = self.people[who]
            .view
            .as_ref()
            .filter(|view| view.from == from)
        {
            return view.clone();
        }
        let lines = self.lines.iter().filter(here).map(|sent| &sent.what);
        let facts = gather(self.game.clone().unwrap(), lines, &BTreeSet::new());
        let game = replay(&facts, &Eyes(self, Some(who)));
        self.nobody_is_framed(&facts, &game);
        let before = self.people[who]
            .view
            .iter()
            .flat_map(|view| &view.game.rounds);
        let honest = self.honest(&facts.terms.host);
        for (old, new) in before.zip(&game.rounds).filter(|_| honest) {
            assert_eq!(old.first, new.first);
            assert!(
                old.settle.is_none() || old.settle == new.settle,
                "a round changed for {who}"
            );
        }
        let view = View {
            from,
            facts: Rc::new(facts),
            game: Rc::new(game),
        };
        self.people[who].view = Some(view.clone());
        view
    }

    // --- what always has to be true ------------------------------------------------------------------------------

    fn honest(&self, who: &Key) -> bool {
        self.people
            .iter()
            .any(|person| person.id == *who && person.honest)
    }

    fn nobody_is_framed(&self, facts: &Facts, game: &Game) {
        for fault in &game.faults {
            // The marks of a host only say that something did not arrive, not whose doing that was.
            let mark = fault.who == facts.terms.host && !fault.what.stops();
            assert!(
                mark || !self.honest(&fault.who),
                "somebody honest is blamed: {fault:?}"
            );
        }
        let stopped = game.halted && self.honest(&facts.terms.host);
        assert!(!stopped, "an honest host was stopped: {:?}", game.faults);
    }

    // --- honest people -------------------------------------------------------------------------------------------

    fn send(&mut self, who: usize, step: Move) -> Ref {
        let everybody = self.everybody();
        if let Some(page) = step.page {
            self.put(who, page, &everybody);
        }
        self.say(who, step.kind, step.body, &everybody, self.now)
    }

    /// What somebody would do now by the rules, with the answer that belongs to it.
    fn due(&mut self, who: usize) -> Vec<(Move, Option<Vec<u8>>)> {
        let (view, now, me) = (self.view(who), self.now, self.people[who].id);
        let (facts, game) = (&*view.facts, &*view.game);
        let plain = |step: Move| (step, None);
        let mut out = Vec::new();
        match self.people[who].role {
            Role::Host | Role::Witness => {
                let (eyes, secret) = (Eyes(self, Some(who)), secret(&me));
                out.extend(
                    moves::stamps(facts, game, me, now, &eyes)
                        .into_iter()
                        .map(plain),
                );
                out.extend(moves::drops(facts, game, me, &secret, now).map(plain));
                out.extend(moves::check_in(facts, game, me, now).map(plain));
                if self.people[who].role == Role::Host && out.is_empty() {
                    let (invited, settlements) = (Invited::new(), Settlements::new());
                    let desk = Desk {
                        now,
                        invited: &invited,
                        settlements: &settlements,
                        patience: PATIENCE,
                    };
                    out.extend(moves::host_move(facts, game, &desk, &eyes).map(plain));
                }
            }
            Role::Player if facts.terms.dealt() => {
                let wanted = 1 + self.dice.below(4) as u64;
                out.extend(plan::ask(facts, game, me, wanted, now).map(plain));
                for task in plan::work(facts, game, me, now) {
                    let raw = right(Some(task.shard), facts.terms.size);
                    let body = object! {
                        "game" => task.game, "round" => task.round, "shard" => task.shard, "answer" => Ref::of(&raw),
                    };
                    out.push((Move::plain("result", body), Some(raw)));
                }
            }
            Role::Player => out.extend(self.sealed(who, facts, game)),
        }
        out
    }

    fn sealed(
        &mut self,
        who: usize,
        facts: &Facts,
        game: &Game,
    ) -> Option<(Move, Option<Vec<u8>>)> {
        let (now, me) = (self.now, self.people[who].id);
        let kept = |seal: &Ref| self.people[who].kept.get(seal).copied();
        if let Some(step) = plan::opening(facts, game, me, now, kept) {
            let answer = Ref::parse(step.body.get("answer")?.as_str()?).ok()?;
            let raw = (0..=10)
                .map(|score| right(None, score))
                .find(|raw| Ref::of(raw) == answer);
            return Some((step, raw));
        }
        let n = plan::sealing(facts, game, me, now)?;
        let tries = self.people[who].tries.get(&n).copied().unwrap_or(0);
        // Early enough for the way to the witnesses. A few come back with something better.
        if now + 5 > window(&facts.terms, n).close || self.dice.below(8) >= [3, 1, 0][tries.min(2)]
        {
            return None;
        }
        self.people[who].tries.insert(n, tries + 1);
        let salt = [self.dice.below(256) as u8; 32];
        let answer = Ref::of(&right(None, self.dice.below(11) as u64));
        let step = plan::seal(facts, me, n, &answer, &salt);
        let seal = (answer, salt);
        // The name of the line is not known before it is said, so remember by the commitment.
        let commit = Ref::parse(step.body.get("commit")?.as_str()?).ok()?;
        self.people[who].kept.insert(commit, seal);
        Some((step, None))
    }

    /// A seal is kept under the name of its line once that is known.
    fn remember(&mut self, who: usize, step: &Move, line: Ref) {
        let commit = step
            .body
            .get("commit")
            .and_then(Json::as_str)
            .map(Ref::parse);
        if let (Some(Ok(commit)), "seal") = (commit, step.kind) {
            if let Some(seal) = self.people[who].kept.get(&commit).copied() {
                self.people[who].kept.insert(line, seal);
            }
        }
    }

    fn turn(&mut self, who: usize) {
        for _ in 0..6 {
            let due = self.due(who);
            if due.is_empty() {
                return;
            }
            for (step, answer) in due {
                // What a dishonest host stamps matters less than what it publishes.
                let plain = self.people[who].role == Role::Host && !self.dice.one_in(30);
                if step.page.is_some() && !self.people[who].honest {
                    if !self.cheat(who, step) {
                        return;
                    }
                } else if self.people[who].honest || plain {
                    let everybody = self.everybody();
                    if let Some(raw) = answer {
                        self.put(who, raw, &everybody);
                    }
                    let line = self.send(who, step.clone());
                    self.remember(who, &step, line);
                } else if !self.twist(who, step, answer) {
                    return;
                }
            }
        }
    }

    // --- dishonest people ----------------------------------------------------------------------------------------

    fn some(&mut self, role: Role, honest: bool) -> Vec<usize> {
        let all = self.everybody().into_iter();
        let fit: Vec<usize> = all
            .filter(|who| self.people[*who].role == role && self.people[*who].honest == honest)
            .collect();
        if fit.is_empty() {
            Vec::new()
        } else {
            vec![self.dice.pick(&fit)]
        }
    }

    /// The moment a line has to arrive before.
    fn deadline(&self, step: &Move) -> u64 {
        let span = window(self.game.as_ref().unwrap(), of(&step.body, "round"));
        match step.kind {
            "ask" | "seal" => span.close,
            "drop" => span.drop,
            _ => span.due,
        }
    }

    /// Do something else than the rules ask for. False if nothing was said now.
    fn twist(&mut self, who: usize, step: Move, answer: Option<Vec<u8>>) -> bool {
        let everybody = self.everybody();
        let accomplice = self.some(Role::Witness, false);
        let (now, deadline) = (self.now, self.deadline(&step));
        let mut answer_to = everybody.clone();
        match self.dice.below(16) {
            // Say nothing, now or for good.
            0 | 1 => return false,
            // Only an accomplice gets the line, and everybody else much later.
            2 | 3 => {
                if let Some(raw) = answer {
                    self.put(who, raw, &accomplice);
                }
                let line = self.say(who, step.kind, step.body.clone(), &accomplice, now);
                self.remember(who, &step, line);
                let later = now + 5 + self.dice.below(200) as u64;
                if !self.dice.one_in(4) {
                    let at = &mut self.lines[self.place[&line]].at;
                    at.iter_mut().for_each(|at| *at = (*at).min(later));
                }
                return true;
            }
            // One honest witness gets it in the last second.
            4 | 5 => {
                let to = self.some(Role::Witness, true);
                self.plans.push(Plan {
                    when: deadline - 1,
                    who,
                    step,
                    answer,
                    to,
                    dated: deadline - 1,
                });
                return false;
            }
            // It comes too late, with an old date.
            6 => {
                let when = deadline + self.dice.below(60) as u64;
                self.plans.push(Plan {
                    when,
                    who,
                    step,
                    answer,
                    to: everybody,
                    dated: deadline - 1,
                });
                return false;
            }
            // Two lines with one number, for different people.
            7 | 8 => {
                let (last, half) = (self.people[who].last, everybody.len() / 2);
                let mut mixed = everybody.clone();
                self.dice.shuffle(&mut mixed);
                let other = self.another(&step);
                self.say_after(who, last, step.kind, other, &mixed[half..], now);
                answer_to = mixed[..half].to_vec();
                if let Some(raw) = answer {
                    self.put(who, raw, &answer_to);
                }
                let line = self.say_after(who, last, step.kind, step.body.clone(), &answer_to, now);
                self.remember(who, &step, line);
                return true;
            }
            // The line without the answer.
            9 | 10 => answer_to = accomplice,
            // Something else than it should be.
            11 | 12 => {
                let other = self.another(&step);
                self.say(who, step.kind, other, &everybody, now);
                return true;
            }
            // Confirm everything there is, late or not, with the oldest date that still fits.
            13 if step.kind == "stamp" => {
                let view = self.view(who);
                let me = self.people[who].id;
                let known = |line: &Ref| {
                    let mut marks = view.facts.stamps.get(line).into_iter().flatten();
                    marks.any(|mark| mark.by == me)
                };
                let lines: Vec<Ref> = view
                    .facts
                    .lines
                    .keys()
                    .filter(|line| !known(line))
                    .copied()
                    .take(100)
                    .collect();
                let body = object! {"game" => view.facts.terms.id, "seen" => lines};
                self.say(who, "stamp", body, &everybody, 0);
                return true;
            }
            _ => {}
        }
        if let Some(raw) = answer {
            self.put(who, raw, &answer_to);
        }
        let line = self.send(who, step.clone());
        self.remember(who, &step, line);
        true
    }

    /// The same line with something else in it.
    fn another(&mut self, step: &Move) -> Json {
        let mut body = step.body.clone();
        let Json::Object(map) = &mut body else {
            unreachable!()
        };
        let junk = Ref([self.dice.below(256) as u8; 32]);
        let copied = self
            .lines
            .iter()
            .rev()
            .find(|sent| sent.what.kind == "seal");
        let (name, value): (&str, Json) = match step.kind {
            "ask" => ("units", (1 + self.dice.below(1_000) as u64).into()),
            "result" | "open" => (
                "answer",
                self.bytes.keys().next().copied().unwrap_or(junk).into(),
            ),
            "seal" => (
                "commit",
                copied.map_or(junk.into(), |sent| {
                    sent.what.body.get("commit").unwrap().clone()
                }),
            ),
            "stamp" if self.dice.one_in(2) => ("seen", Vec::<Ref>::new().into()),
            "stamp" => ("seen", vec![junk, Ref([255; 32])].into()),
            "drop" => ("value", hex::encode(junk.0).into()),
            _ => ("page", junk.into()),
        };
        map.insert(name.to_owned(), value);
        body
    }

    /// A host who publishes something else than the page that is due, or for somebody else. False for nothing.
    fn cheat(&mut self, who: usize, due: Move) -> bool {
        let mut to = self.everybody();
        let step = match self.dice.below(12) {
            0..=4 => Some(due),
            // As if it had never heard of some people, or only of a part of what they said.
            5..=7 => self.pretend(who, self.now),
            8 => self.forge(due),
            9 => {
                to = self.some(Role::Witness, true);
                Some(due)
            }
            10 => {
                // Two different pages, sometimes even with one number.
                let last = self.people[who].last;
                self.publish(who, due.clone(), &to);
                if self.dice.one_in(2) {
                    self.people[who].last = last;
                }
                self.forge(due)
            }
            _ => None,
        };
        let said = step.is_some();
        if let Some(step) = step {
            self.publish(who, step, &to);
        }
        said
    }

    fn publish(&mut self, who: usize, step: Move, to: &[usize]) {
        self.put(who, step.page.expect("a host publishes pages"), to);
        self.say(who, step.kind, step.body, to, self.now);
    }

    /// What an honest host would publish at a moment if it did not have some of the lines.
    fn pretend(&mut self, who: usize, moment: u64) -> Option<Move> {
        let view = self.view(who);
        let mut hidden: BTreeMap<Key, u64> = BTreeMap::new();
        for _ in 0..1 + self.dice.below(2) {
            let other = 1 + self.dice.below(self.people.len() - 1);
            let feed = self.people[other]
                .last
                .map_or(0, |(_, seq, _)| seq as usize + 1);
            hidden.insert(self.people[other].id, self.dice.below(feed + 1) as u64);
        }
        let here = self.lines.iter().filter(|sent| sent.at[who] <= self.now);
        let kept = here
            .map(|sent| &sent.what)
            .filter(|line| hidden.get(&line.feed).is_none_or(|keep| line.seq < *keep));
        let mut facts = gather(view.facts.terms.clone(), kept, &BTreeSet::new());
        // An honest host would wait for these.
        facts.lacking.clear();
        let (invited, settlements) = (Invited::new(), Settlements::new());
        let desk = Desk {
            now: moment,
            invited: &invited,
            settlements: &settlements,
            patience: 0,
        };
        // What it published before stands, whatever it pretends now.
        moves::host_move(&facts, &view.game, &desk, &Eyes(self, Some(who)))
    }

    /// One number of a page a little higher or lower, such as somebody's pay.
    fn forge(&mut self, mut step: Move) -> Option<Move> {
        let raw = step.page.take()?;
        let mut page = popperpad_core::json::loads(std::str::from_utf8(&raw).ok()?).ok()?;
        let mut places = Vec::new();
        numbers(&page, &mut Vec::new(), &mut places);
        let place = &places[self.dice.below(places.len())];
        let more = self.dice.one_in(2);
        let at = place.iter().fold(&mut page, |at, step| match at {
            Json::Object(map) => map.values_mut().nth(*step).expect("a place in this page"),
            Json::Array(rows) => &mut rows[*step],
            _ => unreachable!("only lists and objects have places"),
        });
        let old = at.as_u64().expect("a number");
        *at = Json::from(if more { old + 1 } else { old.saturating_sub(1) });
        let raw = encode(&page).ok()?;
        let Json::Object(body) = &mut step.body else {
            unreachable!("every line has an object")
        };
        body.insert("page".to_owned(), Ref::of(&raw).into());
        step.page = Some(raw);
        Some(step)
    }

    // --- a whole game --------------------------------------------------------------------------------------------

    fn step(&mut self) {
        self.now += 1 + self.dice.below(3) as u64;
        let now = self.now;
        let (due, rest) = std::mem::take(&mut self.plans)
            .into_iter()
            .partition(|plan| plan.when <= now);
        self.plans = rest;
        for plan in due {
            if let Some(raw) = plan.answer {
                self.put(plan.who, raw, &plan.to);
            }
            let line = self.say(
                plan.who,
                plan.step.kind,
                plan.step.body.clone(),
                &plan.to,
                plan.dated,
            );
            self.remember(plan.who, &plan.step, line);
        }
        let mut order = self.everybody();
        self.dice.shuffle(&mut order);
        for who in order {
            let person = &self.people[who];
            if person.role == Role::Host && !person.honest && self.dice.one_in(100) {
                // A page before its time.
                let moment = self.now + 60;
                if let Some(step) = self.pretend(who, moment) {
                    let everybody = self.everybody();
                    self.publish(who, step, &everybody);
                }
            }
            self.turn(who);
        }
    }

    /// What somebody makes of the game who has these lines.
    fn read<'a>(&'a self, lines: impl Iterator<Item = &'a Entry>) -> Game {
        let facts = gather(self.game.clone().unwrap(), lines, &BTreeSet::new());
        replay(&facts, &Eyes(self, None))
    }

    fn all(&self) -> impl Iterator<Item = &Entry> {
        self.lines.iter().map(|sent| &sent.what)
    }
}

fn secret(who: &Key) -> Bytes {
    who.0.map(|byte| byte ^ 0x55)
}

/// What a game was like, to see that the tactics really happened.
#[derive(Debug, Default)]
struct Tale {
    games: usize,
    settled: usize,
    paid: usize,
    marks: usize,
    stopped: BTreeMap<Broke, usize>,
}

fn play(seed: u64, play: Play, honest_host: bool, tale: &mut Tale) {
    let mut dice = Dice::new(seed);
    let witnesses = dice.pick(&[1, 2, 3, 3, 4, 5]);
    // Fewer than half are dishonest, and as many as that allows most of the time.
    let bad = (witnesses - 1) / 2;
    let bad = if dice.one_in(4) {
        dice.below(bad + 1)
    } else {
        bad
    };
    let mut people = Vec::new();
    let mut add = |role, honest| {
        let id = Key([people.len() as u8 + 1; 32]);
        let (last, view) = (None, None);
        people.push(Person {
            id,
            role,
            honest,
            last,
            kept: BTreeMap::new(),
            tries: BTreeMap::new(),
            view,
        });
    };
    add(Role::Host, honest_host);
    (0..witnesses).for_each(|n| add(Role::Witness, n >= bad));
    (0..4).for_each(|n| add(Role::Player, n < 2));
    let mut arena = Arena {
        dice,
        now: 1_000,
        people,
        lines: Vec::new(),
        place: BTreeMap::new(),
        bytes: BTreeMap::new(),
        plans: Vec::new(),
        game: None,
    };
    let (named, rounds) = ((1..=witnesses).map(|n| arena.people[n].id), 3);
    let reward = match play {
        Play::Sweep => {
            object! {"unit" => "credits", "rate" => 5, "budget" => 1 + arena.dice.below(9)}
        }
        Play::Duel => object! {"unit" => "credits", "pot" => 1_000, "start" => 0, "target" => 1},
        _ => object! {"unit" => "credits", "pot" => 1_000, "start" => 0, "target" => 10},
    };
    let body = object! {
        "title" => "A game", "about" => "", "play" => play.name(),
        "task" => object! {"family" => "toy", "params" => object! {}, "size" => 3, "count" => 1_000},
        "reward" => reward,
        "clock" => object! {"opens" => 1_100, "ask" => 40, "work" => 40, "open" => 40, "rounds" => rounds},
        "witnesses" => named.collect::<Vec<_>>(),
        "seats" => object! {"lobby" => 2, "bar" => 3, "honors" => Vec::<Key>::new()},
    };
    let everybody = arena.everybody();
    arena.say(0, "game", body, &everybody, 1_000);
    let game = terms::read(&arena.lines[0].what).expect("a game");
    arena.game = Some(game.clone());
    if game.drawn() {
        for who in 1..=witnesses {
            let view = arena.view(who);
            let id = arena.people[who].id;
            let step = moves::pledge(&view.facts, id, &secret(&id), 1_000).expect("a pledge");
            let line = arena.send(who, step);
            if !arena.people[who].honest && arena.dice.one_in(3) {
                // Shown to nobody until the game is under way.
                let when = 1_100 + arena.dice.below(300) as u64;
                let at = &mut arena.lines[arena.place[&line]].at;
                at.iter_mut().for_each(|at| *at = when);
            }
        }
    }
    let end = window(&game, rounds - 1).due + 60;
    while arena.now < end {
        arena.step();
    }
    judge(&mut arena, &game, honest_host, tale);
}

/// Look at the finished game with everything there is, and with less.
fn judge(arena: &mut Arena, game: &Terms, honest_host: bool, tale: &mut Tale) {
    let whole = arena.read(arena.all());
    let facts = gather(game.clone(), arena.all(), &BTreeSet::new());
    arena.nobody_is_framed(&facts, &whole);
    let settled = whole
        .rounds
        .iter()
        .filter(|round| round.settle.is_some())
        .count();
    if honest_host {
        assert!(
            settled as u64 == game.clock.rounds
                || (whole.finished(game) && settled == whole.rounds.len()),
            "a round was not settled: {:?}",
            whole.needs
        );
        let void = |settle: &Settle| matches!(settle, Settle::Scored(page) if page.void.is_some());
        let mut settles = whole
            .rounds
            .iter()
            .filter_map(|round| round.settle.as_ref());
        assert!(!settles.any(void), "a round of an honest host was void");
    }
    everybody_honest_is_counted(arena, &facts, &whole);
    if honest_host {
        nothing_changes_afterwards(arena, &whole);
    }

    // The same lines in another order.
    let mut lines: Vec<&Entry> = arena.all().collect();
    let mut dice = Dice::new(arena.lines.len() as u64);
    dice.shuffle(&mut lines);
    assert_eq!(arena.read(lines.iter().copied()), whole);
    // Readers who have only a part of some feeds.
    for _ in 0..6 {
        let mut keep: BTreeMap<Key, u64> = BTreeMap::new();
        for person in &arena.people {
            let feed = person.last.map_or(0, |(_, seq, _)| seq as usize + 1);
            if dice.one_in(3) {
                keep.insert(person.id, dice.below(feed + 1) as u64);
            }
        }
        let short = |line: &&&Entry| keep.get(&line.feed).is_none_or(|keep| line.seq < *keep);
        let got = arena.read(lines.iter().filter(short).copied());
        arena.nobody_is_framed(&facts, &got);
        for (mine, all) in got.rounds.iter().zip(&whole.rounds).filter(|_| honest_host) {
            assert!(
                mine.settle.is_none() || mine.settle == all.settle,
                "two readers disagree"
            );
        }
    }
    tale.games += 1;
    tale.settled += settled;
    tale.paid += usize::from(!whole.owed.is_empty());
    tale.marks += whole
        .faults
        .iter()
        .filter(|fault| !fault.what.stops())
        .count();
    for fault in whole.faults.iter().filter(|fault| fault.what.stops()) {
        *tale.stopped.entry(fault.what).or_insert(0) += 1;
    }
}

/// When all is over, the dishonest people tell other stories: old numbers, any dates, stamps on anything, and their own
/// lines once more. What an honest host has settled stays as it is, for everybody who hears of it.
fn nothing_changes_afterwards(arena: &Arena, whole: &Game) {
    let all: Vec<&Entry> = arena.all().collect();
    let mut dice = Dice::new(all.len() as u64);
    let from = all.iter().map(|line| line.at).min().unwrap_or(0);
    let span = all.iter().map(|line| line.at - from).max().unwrap_or(0) as usize;
    for _ in 0..4 {
        let mut more = Vec::new();
        for person in arena.people.iter().filter(|person| !person.honest) {
            let mine: Vec<&&Entry> = all.iter().filter(|line| line.feed == person.id).collect();
            for _ in 0..dice.below(8) {
                if mine.is_empty() {
                    break;
                }
                let old = mine[dice.below(mine.len())];
                let (kind, body) = if dice.one_in(3) {
                    (old.kind.clone(), old.body.clone())
                } else {
                    let seen = (0..=dice.below(20)).map(|_| all[dice.below(all.len())].id);
                    let seen: BTreeSet<Ref> = seen.collect();
                    let seen: Vec<Ref> = seen.into_iter().collect();
                    let game = whole.rounds.first().map(|round| round.first.json());
                    let game = game.and_then(|page| page.get("game").cloned());
                    let body = object! {"game" => game.unwrap_or(Json::Null), "seen" => seen};
                    ("stamp".to_owned(), body)
                };
                let draft = Draft {
                    keys: Keys {
                        line: person.id.0,
                        bind: person.id.0,
                    },
                    seq: old.seq,
                    prev: old.prev,
                    at: from + dice.below(span + 1) as u64,
                    kind: &kind,
                    body,
                };
                let line = entry::write(draft, |_| [0; 64]).expect("a line");
                more.push(Entry {
                    feed: person.id,
                    ..line
                });
            }
        }
        let got = arena.read(all.iter().copied().chain(&more));
        let stopped = got.faults.iter().find(|fault| fault.what.stops());
        assert!(stopped.is_none() && !got.halted, "{stopped:?}");
        assert!(got.rounds == whole.rounds && got.owed == whole.owed);
        arena.nobody_is_framed(
            &gather(
                arena.game.clone().unwrap(),
                all.iter().copied().chain(&more),
                &BTreeSet::new(),
            ),
            &got,
        );
    }
}

/// Every line of an honest player that all honest witnesses confirmed in time is named by the page it belongs to, or
/// the host is stopped, or for a request at least marked.
fn everybody_honest_is_counted(arena: &Arena, facts: &Facts, game: &Game) {
    let witnesses = arena
        .people
        .iter()
        .filter(|person| person.role == Role::Witness && person.honest);
    let witnesses: BTreeSet<Key> = witnesses.map(|person| person.id).collect();
    let honest = arena
        .people
        .iter()
        .filter(|person| person.role == Role::Player && person.honest);
    let mut owed: BTreeMap<Key, u64> = honest.map(|person| (person.id, 0)).collect();
    let confirmed = |line: &Ref, before: u64| {
        let stamps = facts.stamps.get(line).into_iter().flatten();
        let who = stamps.filter(|mark| mark.at < before).map(|mark| mark.by);
        who.filter(|who| witnesses.contains(who))
            .collect::<BTreeSet<_>>()
            == witnesses
    };
    for round in &game.rounds {
        let (n, span) = (round.n, window(&facts.terms, round.n));
        let first = match &round.first {
            First::Deal(page) => page.asks.iter().map(|row| row.0).collect::<BTreeSet<Key>>(),
            First::Lock(page) => page.seals.iter().map(|row| row.0).collect(),
        };
        let marked = game
            .faults
            .iter()
            .any(|fault| fault.round == n && fault.what == Broke::Unheard);
        for who in owed.keys() {
            let lines = |id: Option<Ref>| id.is_some_and(|id| confirmed(&id, span.close));
            let ask = facts
                .asks
                .get(&n)
                .and_then(|rows| rows.get(who))
                .map(|lines| lines[0].mark.id);
            assert!(
                !lines(ask) || first.contains(who) || marked,
                "an honest request was passed over"
            );
            let seal = facts
                .seals
                .get(&n)
                .and_then(|rows| rows.get(who))
                .map(|lines| lines[0].mark.id);
            assert!(
                !lines(seal) || first.contains(who),
                "an honest seal was passed over"
            );
        }
        match &round.settle {
            None => {}
            Some(Settle::Paid(page)) => {
                let named: BTreeSet<Ref> = page.results.iter().map(|row| row.2).collect();
                for ((who, _), lines) in facts.results.get(&n).into_iter().flatten() {
                    let line = lines[0].mark.id;
                    if owed.contains_key(who) && confirmed(&line, span.due) {
                        assert!(named.contains(&line), "honest work was passed over");
                    }
                }
                // What the public rule gives: five for each of the three cases of a shard.
                for (who, _, _, _) in &page.results {
                    owed.entry(*who).and_modify(|sum| *sum += 15);
                }
            }
            Some(Settle::Scored(page)) => {
                let named: BTreeSet<Ref> = page.scores.iter().map(|row| row.3).collect();
                for ((who, _), lines) in facts.opened.get(&n).into_iter().flatten() {
                    let line = lines[0].mark.id;
                    if owed.contains_key(who) && confirmed(&line, span.due) {
                        assert!(named.contains(&line), "an honest answer was passed over");
                    }
                }
            }
        }
    }
    if facts.terms.dealt() {
        for (who, amount) in owed {
            assert_eq!(game.owed.get(&who).copied().unwrap_or(0), amount);
        }
    } else {
        // The pay adds up to the price of the way the record went.
        let target = if facts.terms.play == Play::Duel {
            1
        } else {
            10
        };
        assert_eq!(
            game.owed.values().sum::<u64>(),
            game.history.record.unwrap_or(0) * 1_000 / target
        );
    }
}

fn many(seeds: std::ops::Range<u64>) {
    for honest_host in [true, false] {
        let mut tale = Tale::default();
        for seed in seeds.clone() {
            for kind in Play::ALL {
                let told = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    play(seed, kind, honest_host, &mut tale);
                }));
                assert!(
                    told.is_ok(),
                    "game {seed}, {}, honest host: {honest_host}",
                    kind.name()
                );
            }
        }
        println!("honest host: {honest_host}: {tale:?}");
        assert!(honest_host == tale.stopped.is_empty() && tale.paid > tale.games / 4);
    }
}

#[test]
fn dishonest_people_cannot_break_a_game() {
    many(0..3);
}

/// The same with many more games: `cargo test --release --test arena -- --ignored --nocapture`.
#[test]
#[ignore = "takes minutes"]
fn dishonest_people_cannot_break_any_of_many_games() {
    many(1_000..1_500);
}
