//! What each round gives: who works on what, and what checked work and opened answers earn.
//!
//! A host announces a game, deals work or locks in sealed answers, and settles each round. Players and witnesses write
//! to their own feeds. Everything here is an exact function of the lines that a page names, so a host cannot settle a
//! round any other way without the difference being visible to every reader.

use crate::entry::hash;
pub use crate::facts::{
    gather, round_at, window, Facts, Mark, Opened, Reach, Said, Seal, Shown, Step, Table, Upto,
    Window, World, MAX_ASK,
};
use crate::name::{Key, Ref};
use crate::pages::{Deal, First, Paid, Scored, Settle, Void};
use crate::pay::{per_unit, relay};
use crate::seats::{deal, let_in, seat_of};
use crate::seed::{mix, shuffled, walk, Bytes};
use crate::terms::{Reward, Terms};
use crate::value::MAX_INT;
use popperpad_core::object;
use std::collections::{BTreeMap, BTreeSet};

/// Binds an answer to one player and one round, so a copied seal is useless to anybody else.
#[must_use]
pub fn commitment(game: &Ref, round: u64, player: &Key, answer: &Ref, salt: &Bytes) -> Ref {
    let what = object! {
        "game" => *game, "round" => round, "player" => *player, "answer" => *answer, "salt" => hex::encode(salt),
    };
    hash("popperpad/commons/commit/1", &what)
}

// --- what earlier rounds established --------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// Checked units, or pay for a moved record.
    pub earned: BTreeMap<Key, u64>,
    /// People whose work for other hosts gave them a seat here.
    pub vouched: BTreeSet<Key>,
    /// People who last brought fewer than half of what they were dealt. Their seat rests until they do better, so
    /// nobody can keep work from others by asking for it.
    pub resting: BTreeSet<Key>,
    /// Shards with a checked result, from `low` up.
    pub done: BTreeSet<u64>,
    /// Every shard below this is done.
    pub low: u64,
    /// Shard -> the unsettled round it is dealt in.
    pub out: BTreeMap<u64, u64>,
    /// Shards that were dealt before and came back without a checked result.
    pub back: BTreeSet<u64>,
    /// No shard from here on was ever dealt.
    pub fresh: u64,
    /// Sealed: the public best.
    pub record: Option<u64>,
    /// Witnesses who did not show a pledged value in time.
    pub struck: BTreeSet<Key>,
    /// The last value shown for a pledge, and its round.
    pub shown: BTreeMap<Ref, (u64, Bytes)>,
    /// The entries of a void round, to be tried again.
    pub carried: Vec<(Key, Ref)>,
    /// The number of the last round, counted from 1, in which a player or a seat got work. Whoever got none yet waits
    /// from the round before their first request, so somebody new never goes ahead of somebody who is waiting.
    pub served: BTreeMap<String, u64>,
}

fn player(who: &Key) -> String {
    format!("player {who}")
}

impl History {
    /// When a player, or a seat, last got work before round `n`.
    fn last(&self, n: u64, who: Option<Key>, seat: &str) -> u64 {
        let name = who.map(|who| player(&who));
        let served = self.served.get(name.as_deref().unwrap_or(seat));
        served.copied().unwrap_or(n)
    }

    /// Remember what is outside from the moment a round is dealt, before it is settled, and who waits since when.
    pub fn dealt(&mut self, page: &Deal) {
        for (who, seat) in &page.seats {
            for name in [player(who), seat.clone()] {
                self.served.entry(name).or_insert(page.round);
            }
        }
        let seats: BTreeMap<Key, &String> =
            page.seats.iter().map(|(who, seat)| (*who, seat)).collect();
        for (who, shards) in &page.dealt {
            for shard in shards {
                self.out.insert(*shard, page.round);
                self.back.remove(shard);
                self.fresh = self.fresh.max(shard + 1);
            }
            for name in [player(who), seats[who].clone()] {
                self.served.insert(name, page.round + 1);
            }
        }
    }

    /// Fold in one settled round. `first` is its deal or lock.
    pub fn settled(&mut self, first: &First, settle: &Settle) {
        match settle {
            Settle::Paid(page) => {
                for (who, shard, _, units) in &page.results {
                    *self.earned.entry(*who).or_insert(0) += units;
                    if *units > 0 && *shard >= self.low {
                        self.done.insert(*shard);
                    }
                }
                let First::Deal(deal) = first else {
                    return;
                };
                let mut held: BTreeMap<Key, usize> = BTreeMap::new();
                for (who, _, _, units) in &page.results {
                    *held.entry(*who).or_insert(0) += usize::from(*units > 0);
                }
                for (who, shards) in &deal.dealt {
                    if 2 * held.get(who).copied().unwrap_or(0) < shards.len() {
                        self.resting.insert(*who);
                    } else {
                        self.resting.remove(who);
                    }
                }
                for shard in deal.dealt.iter().flat_map(|(_, shards)| shards) {
                    self.out.remove(shard);
                    if !self.done.contains(shard) {
                        self.back.insert(*shard);
                    }
                }
                while self.done.remove(&self.low) {
                    self.low += 1;
                }
            }
            Settle::Scored(page) => {
                for (who, amount) in &page.paid {
                    *self.earned.entry(*who).or_insert(0) += amount;
                }
                self.record = Some(page.record);
                self.struck.extend(&page.struck);
                self.carried = match first {
                    First::Lock(lock) if page.void.is_some() => lock.seals.clone(),
                    _ => Vec::new(),
                };
            }
        }
    }
}

// --- who takes part ------------------------------------------------------------------------------------------------

/// Checked units that hosts named in the terms have settled for somebody.
pub type Elsewhere = BTreeMap<Key, u64>;
/// Guest -> who brought them.
pub type Invited = BTreeMap<Key, Key>;

/// Who has a seat of their own in a round, and who came with whom.
///
/// The host and the witnesses have one from the start. They are few and named, and whoever they know can sit with them,
/// so nobody who knows one of them can be crowded out by keys that somebody made up.
#[derive(Debug, Clone, Default)]
pub struct Seating {
    pub own: BTreeSet<Key>,
    pub invited: Invited,
}

impl Seating {
    #[must_use]
    pub fn new(terms: &Terms, history: &History, invited: Invited, elsewhere: &Elsewhere) -> Self {
        let of = |table: &BTreeMap<Key, u64>, who: &Key| table.get(who).copied().unwrap_or(0);
        let units = |who: &Key| of(&history.earned, who).saturating_add(of(elsewhere, who));
        let known = history.earned.keys().chain(elsewhere.keys());
        let own = known.filter(|who| units(who) >= terms.bar).copied();
        let own = own.chain(terms.stampers());
        Self {
            own: own.filter(|who| !history.resting.contains(who)).collect(),
            invited,
        }
    }

    #[must_use]
    pub fn seat(&self, who: Key) -> String {
        seat_of(who, &self.own, &self.invited)
    }

    #[must_use]
    pub fn seats(&self, people: impl IntoIterator<Item = Key>) -> BTreeMap<Key, String> {
        let row = |who| (who, self.seat(who));
        people.into_iter().map(row).collect()
    }
}

/// Lots are drawn from the lines of the witnesses that a page rests on. Sealed games wait until most of them have
/// written something after the close. So nobody who makes up keys before that can know which of them would win.
fn lots(terms: &Terms, n: u64, upto: &Upto) -> Bytes {
    let lines: Vec<Ref> = upto.values().map(|(_, line)| *line).collect();
    let round = object! {"game" => terms.id, "round" => n, "after" => lines};
    hash("popperpad/commons/lot/2", &round).0
}

/// Who gets into a round of all who asked in time. `upto` is what the page rests on.
#[must_use]
pub fn admitted(
    terms: &Terms,
    n: u64,
    history: &History,
    seats: &BTreeMap<Key, String>,
    upto: &Upto,
) -> BTreeSet<Key> {
    let last = |who: Option<Key>, seat: &str| history.last(n, who, seat);
    let_in(seats, &lots(terms, n, upto), last)
}

/// The people with a seat, in the order in which they get into a round.
#[must_use]
pub fn queue(
    terms: &Terms,
    n: u64,
    history: &History,
    seats: &BTreeMap<Key, String>,
    upto: &Upto,
) -> Vec<Key> {
    let last = |who: Option<Key>, seat: &str| history.last(n, who, seat);
    crate::seats::queue(seats, &lots(terms, n, upto), last)
}

// --- dealt games ---------------------------------------------------------------------------------------------------

/// Who works on what. When there is less work than seats, whoever has waited longest comes first, so nobody can be
/// left out round after round. A hash of everything that was asked decides between those who waited equally long.
#[must_use]
pub fn deal_page(
    terms: &Terms,
    n: u64,
    asks: &BTreeMap<Key, (u64, Ref)>,
    history: &History,
    seating: &Seating,
) -> Deal {
    let mut lines: Vec<Ref> = asks.values().map(|(_, line)| *line).collect();
    lines.sort_unstable();
    let luck = hash(
        "popperpad/commons/deal/1",
        &object! {"game" => terms.id, "round" => n, "asks" => lines},
    );
    let mut order = shuffled(&luck.0, asks.keys().copied());
    order.sort_by_cached_key(|who| history.last(n, Some(*who), ""));
    let units = |(who, (units, _)): (&Key, &(u64, Ref))| (*who, *units);
    let budget = match terms.reward {
        Reward::Dealt { budget, .. } => budget,
        Reward::Sealed(_) => 0,
    };
    let grants = deal(
        &asks.iter().map(units).collect(),
        &seating.seats(asks.keys().copied()),
        budget,
        &order,
        terms.lobby,
        |seat| history.last(n, None, seat),
    );
    // Lowest numbers first: what came back, then what is new.
    let back = history.back.iter().copied();
    let mut free = back.chain(history.fresh..terms.count);
    let mut dealt = Vec::new();
    for (who, _, units) in &grants {
        let units = usize::try_from(*units).unwrap_or(usize::MAX);
        let shards: Vec<u64> = free.by_ref().take(units).collect();
        if !shards.is_empty() {
            dealt.push((*who, shards));
        }
    }
    dealt.sort_unstable();
    let seat = |(who, seat, _)| (who, seat);
    let mut seats: Vec<(Key, String)> = grants.into_iter().map(seat).collect();
    seats.sort_unstable();
    let row = |(who, (units, line)): (&Key, &(u64, Ref))| (*who, *units, *line);
    Deal {
        game: terms.id,
        round: n,
        asks: asks.iter().map(row).collect(),
        seats,
        dealt,
        basis: Default::default(),
    }
}

/// A result that a settlement counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counted {
    pub who: Key,
    pub shard: u64,
    pub line: Ref,
    pub answer: Ref,
}

/// Check every result and pay for the units that hold. An error names the lines whose answer is not here.
pub fn paid_page(
    terms: &Terms,
    n: u64,
    results: &[Counted],
    missing: BTreeSet<Ref>,
    upto: &Upto,
    world: &dyn World,
) -> Result<Paid, Vec<Ref>> {
    let mut out = Paid {
        game: terms.id,
        round: n,
        results: Vec::new(),
        missed: Vec::new(),
        missing: missing.into_iter().collect(),
        paid: Vec::new(),
        upto: upto.clone(),
    };
    let (mut checked, mut lacking) = (BTreeMap::new(), Vec::new());
    for result in results {
        let Some(answer) = world.blob(&result.answer) else {
            lacking.push(result.line);
            continue;
        };
        let (who, shard, line) = (result.who, result.shard, result.line);
        match world.score(terms, Some(shard), &answer, None) {
            Ok(units) if units <= terms.size => {
                out.results.push((who, shard, line, units));
                *checked.entry(who).or_insert(0) += units;
            }
            _ => out.missed.push((who, line)),
        }
    }
    if !lacking.is_empty() {
        return Err(lacking);
    }
    let rate = match terms.reward {
        Reward::Dealt { rate, .. } => rate,
        Reward::Sealed(_) => 0,
    };
    out.missed.sort_unstable();
    out.paid = per_unit(&checked, rate);
    Ok(out)
}

// --- draws ---------------------------------------------------------------------------------------------------------

/// Whether a dropped value belongs to round `n` of a pledge: it is `n + 1` steps before the pledged end. A value that
/// was shown for an earlier round saves most of the way.
#[must_use]
pub fn fits(history: &History, pledge: &Said<Bytes>, n: u64, value: &Bytes) -> bool {
    match history.shown.get(&pledge.mark.id) {
        Some((round, shown)) if *round < n => walk(value, n - round) == *shown,
        _ => walk(value, n + 1) == pledge.what,
    }
}

impl Facts {
    /// Whether another witness saw a drop in time, so that nobody can add one after reading the answers. A single
    /// witness has nobody else, so its own date counts.
    #[must_use]
    pub fn drop_seen(&self, drop: &Mark, before: u64, reach: &Reach) -> bool {
        if self.terms.witnesses.len() == 1 {
            return drop.at < before && self.covers(drop, reach);
        }
        self.stamped(&drop.id, before, reach)
            .any(|by| by != drop.by && by != self.terms.host)
    }

    /// The witnesses who had a drop in time: whoever wrote it, and those who stamped it.
    #[must_use]
    pub fn witnesses_of_drop(&self, drop: &Mark, before: u64) -> usize {
        let mut had = self.witnesses_of(&drop.id, before);
        if drop.at < before && !self.split.contains(&drop.by) {
            had.insert(drop.by);
        }
        had.len()
    }

    /// Whether enough other witnesses are past the moment for drops to say that somebody showed none. The witness
    /// itself cannot speak for its own drop, so it does not count here.
    #[must_use]
    pub fn may_strike(&self, who: &Key, before: u64, reach: &Reach) -> bool {
        let others = || self.terms.witnesses.iter().filter(|other| *other != who);
        let past = others().filter(|other| self.past(other, before, reach));
        past.count() >= self.terms.most().min(others().count())
    }

    /// Whether a draw is certain to count, as far as this reader can see: enough witnesses dropped a value, and for
    /// each of them enough had it in time that nobody can pass it over.
    #[must_use]
    pub fn draw_safe(&self, history: &History, n: u64, pledges: &[(Key, Ref)]) -> bool {
        let (before, everything) = (window(&self.terms, n).drop, self.everything());
        let safe = |(who, pledge): &&(Key, Ref)| {
            let Some(pledge) = self.pledge(who, pledge) else {
                return false;
            };
            let drops = self.drops.get(&n).and_then(|rows| rows.get(who));
            drops.into_iter().flatten().any(|drop| {
                self.drop_seen(&drop.mark, before, &everything)
                    && self.witnesses_of_drop(&drop.mark, before) >= self.terms.few()
                    && fits(history, pledge, n, &drop.what)
            })
        };
        pledges.iter().filter(safe).count() >= self.terms.few()
    }

    #[must_use]
    pub fn pledge(&self, who: &Key, line: &Ref) -> Option<&Said<Bytes>> {
        self.pledges
            .get(who)?
            .iter()
            .find(|said| said.mark.id == *line)
    }

    /// The lines that open a seal, each with the moment it had to arrive before. An answer may have been opened in the
    /// round it was sealed for, or in a repeat of that round.
    pub fn openings<'a>(
        &'a self,
        n: u64,
        seal: &Said<Seal>,
    ) -> impl Iterator<Item = (&'a Said<Opened>, u64)> + 'a {
        let place = (seal.mark.by, seal.mark.id);
        let rounds = self.opened_in.get(&place);
        let rounds = rounds.map(|rounds| rounds.range(seal.what.round.min(n)..=n));
        rounds.into_iter().flatten().flat_map(move |m| {
            let due = window(&self.terms, *m).due;
            let lines = self.opened[m][&place].iter();
            lines.map(move |said| (said, due))
        })
    }
}

// --- sealed games --------------------------------------------------------------------------------------------------

/// A witness who showed the value it had pledged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Drop {
    pub who: Key,
    pub line: Ref,
    pub value: Bytes,
}

/// What the lines of a sealed round say, before it is scored.
#[derive(Debug, Clone, Default)]
pub struct Heard {
    /// The lock did not hold, so nothing else counts.
    pub unlocked: bool,
    pub drops: Vec<Drop>,
    pub struck: Vec<Key>,
    /// Seals and the lines that open them.
    pub opened: Vec<(Said<Seal>, Said<Opened>)>,
    pub missing: BTreeSet<Ref>,
}

/// Where a sealed round stands when it is scored.
#[derive(Debug, Clone, Copy)]
pub struct At<'a> {
    pub n: u64,
    /// The line of the lock.
    pub lock: Ref,
    pub record: Option<u64>,
    pub seating: &'a Seating,
}

/// Check every opened answer and pay for the rise of the record. An error names the lines whose answer is not here.
pub fn scored_page(
    terms: &Terms,
    at: At<'_>,
    heard: Heard,
    upto: &Upto,
    world: &dyn World,
) -> Result<Scored, Vec<Ref>> {
    let Reward::Sealed(prices) = terms.reward else {
        unreachable!("the terms of a sealed game have prices")
    };
    let record = at.record.unwrap_or(prices.start);
    let mut out = Scored {
        game: terms.id,
        round: at.n,
        void: heard.unlocked.then_some(Void::Lock),
        drops: heard
            .drops
            .iter()
            .map(|drop| (drop.who, drop.line))
            .collect(),
        struck: heard.struck,
        seed: None,
        scores: Vec::new(),
        missed: Vec::new(),
        missing: Vec::new(),
        paid: Vec::new(),
        record,
        upto: upto.clone(),
    };
    if terms.drawn() && !heard.unlocked && heard.drops.len() < terms.few() {
        // Among fewer values there may be none from an honest witness.
        out.void = Some(Void::Draw);
    }
    if out.void.is_some() {
        return Ok(out);
    }
    if terms.drawn() {
        let values = heard.drops.iter().map(|drop| (drop.who, drop.value));
        out.seed = Some(mix(&terms.id, at.n, &at.lock, &values.collect()));
    }
    let row = |(seal, said): (Said<Seal>, Said<Opened>)| (seal.mark.by, (seal, said));
    let opened: BTreeMap<Key, (Said<Seal>, Said<Opened>)> =
        heard.opened.into_iter().map(row).collect();
    let mut lacking = Vec::new();
    for who in shuffled(&out.seed.unwrap_or(at.lock.0), opened.keys().copied()) {
        let (seal, said) = &opened[&who];
        let (Opened { answer, salt }, line) = (said.what, said.mark.id);
        if commitment(&terms.id, seal.what.round, &who, &answer, &salt) != seal.what.commit {
            out.missed.push((who, line));
            continue;
        }
        let Some(bytes) = world.blob(&answer) else {
            lacking.push(line);
            continue;
        };
        match world.score(terms, None, &bytes, out.seed.as_ref()) {
            Ok(score) if score <= MAX_INT => {
                out.scores.push((who, at.seating.seat(who), score, line));
            }
            _ => out.missed.push((who, line)),
        }
    }
    if !lacking.is_empty() {
        return Err(lacking);
    }
    let scores: Vec<_> = out
        .scores
        .iter()
        .map(|(who, seat, score, _)| (*who, seat.clone(), *score))
        .collect();
    let (paid, best) = relay(&prices, record, &scores);
    out.missing = heard.missing.into_iter().collect();
    out.missed.sort_unstable();
    out.paid = paid.into_iter().collect();
    out.record = best;
    Ok(out)
}
