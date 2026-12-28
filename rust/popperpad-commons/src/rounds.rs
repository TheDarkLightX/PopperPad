//! One game, read from the public record.
//!
//! A host announces a game, deals work or locks in sealed answers, and settles each round. Players and witnesses write
//! to their own feeds. Everything that decides who is owed what is recomputed here from those lines, so a host cannot
//! settle a round any other way without the difference being visible to every reader.
//!
//! A line "arrived" when the host or a named witness stamped it in time. The game model in `models/commons_round`
//! shows why the witness is needed: a host alone could deny that an opened answer ever came.

use crate::entry::{hash, Entry};
use crate::name::{bytes32, Key, Ref};
use crate::pages::{Deal, First, Lock, Paid, Scored, Settle, Upto, Void};
use crate::pay::{per_unit, relay};
use crate::seats::{deal, seat_of};
use crate::seed::{mix, shuffled, walk, Bytes};
use crate::terms::{Reward, Terms};
use crate::value::{key, reference, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// More shards than one person can ask for in a round.
pub const MAX_ASK: u64 = 1 << 20;

/// What a reader has besides the lines: the bytes they name, and the checkers.
pub trait World {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>>;
    /// Checked units of one shard, or the score of a sealed answer. An error for a wrong answer.
    fn score(
        &self,
        terms: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        seed: Option<&Bytes>,
    ) -> Result<u64>;
}

/// The moments of one round. Every interval includes its start and excludes its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub asks_from: u64,
    pub start: u64,
    /// Requests or sealed answers have to arrive before this.
    pub close: u64,
    /// Sealed: most witnesses have to see the lock, and pledged values have to arrive, before this.
    pub drop: u64,
    /// Results or opened answers have to arrive before this.
    pub due: u64,
}

#[must_use]
pub fn window(terms: &Terms, n: u64) -> Window {
    let clock = terms.clock;
    if terms.dealt() {
        let start = clock.opens + n * clock.work;
        let asks_from = start.saturating_sub(clock.ask);
        return Window {
            asks_from,
            start,
            close: start,
            drop: start,
            due: start + clock.work + clock.open,
        };
    }
    let start = clock.opens + n * (clock.work + clock.ask + clock.open);
    let close = start + clock.work;
    Window {
        asks_from: start,
        start,
        close,
        drop: close + clock.ask,
        due: close + clock.ask + clock.open,
    }
}

/// The round whose work is under way, if the game is between its start and its end.
#[must_use]
pub fn round_at(terms: &Terms, now: u64) -> Option<u64> {
    let clock = terms.clock;
    let length = if terms.dealt() {
        clock.work
    } else {
        clock.work + clock.ask + clock.open
    };
    now.checked_sub(clock.opens)
        .map(|since| since / length)
        .filter(|n| *n < clock.rounds)
}

/// Where a line stands: its name, whose it is, its number and its date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub id: Ref,
    pub by: Key,
    pub seq: u64,
    pub at: u64,
}

/// A line of this game and what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said<T> {
    pub mark: Mark,
    pub what: T,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seal {
    pub round: u64,
    pub commit: Ref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    pub answer: Ref,
    pub salt: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Deal,
    Lock,
    Settle,
}

/// By round, then by whatever tells the lines of a round apart.
pub type Table<K, T> = BTreeMap<u64, BTreeMap<K, Said<T>>>;

/// Everything a reader knows about one game, indexed. Build it with [`gather`].
#[derive(Debug, Clone)]
pub struct Facts {
    pub terms: Terms,
    pub lines: BTreeMap<Ref, Mark>,
    /// Which stampers stamped a line of this game, and when.
    pub stamps: BTreeMap<Ref, Vec<Mark>>,
    /// The last (number, date) known of each stamper's feed.
    pub heads: BTreeMap<Key, (u64, u64)>,
    /// Shards wanted.
    pub asks: Table<Key, u64>,
    /// The answer to one shard.
    pub results: Table<(Key, u64), Ref>,
    pub seals: Table<Key, Seal>,
    pub sealed: BTreeMap<Ref, Said<Seal>>,
    /// By (player, seal).
    pub opened: Table<(Key, Ref), Opened>,
    pub drops: Table<Key, Bytes>,
    pub pledges: BTreeMap<Key, Said<Bytes>>,
    /// The pages of the host.
    pub host: BTreeMap<(Step, u64), Said<Ref>>,
    /// (who vouched, for whom)
    pub vouches: BTreeSet<(Key, Key)>,
    /// Settlements by hosts the terms honor: line -> page.
    pub outside: BTreeMap<Ref, Ref>,
}

/// Index the lines of one game. Their order does not matter. Lines that say nothing valid are ignored.
#[must_use]
pub fn gather<'a>(terms: Terms, entries: impl IntoIterator<Item = &'a Entry>) -> Facts {
    let (stampers, honors) = (terms.stampers(), terms.honors.clone());
    let game = Json::from(terms.id);
    let mut facts = Facts {
        terms,
        lines: BTreeMap::new(),
        stamps: BTreeMap::new(),
        heads: BTreeMap::new(),
        asks: BTreeMap::new(),
        results: BTreeMap::new(),
        seals: BTreeMap::new(),
        sealed: BTreeMap::new(),
        opened: BTreeMap::new(),
        drops: BTreeMap::new(),
        pledges: BTreeMap::new(),
        host: BTreeMap::new(),
        vouches: BTreeSet::new(),
        outside: BTreeMap::new(),
    };
    let mut stamps = Vec::new();
    for entry in entries {
        if stampers.contains(&entry.feed) {
            let head = facts
                .heads
                .entry(entry.feed)
                .or_insert((entry.seq, entry.at));
            *head = (*head).max((entry.seq, entry.at));
            if entry.kind == "stamp" {
                stamps.push(entry);
            }
        }
        if entry.kind == "vouch" {
            if let Some(Ok(guest)) = entry.body.get("key").map(key) {
                facts.vouches.insert((entry.feed, guest));
            }
        }
        if entry.kind == "settle" && honors.contains(&entry.feed) {
            if let Some(Ok(page)) = entry.body.get("page").map(reference) {
                facts.outside.insert(entry.id, page);
            }
        }
        if entry.body.get("game") == Some(&game) {
            // A line that breaks the form says nothing, as if it had not been written.
            let _ = facts.add(entry, &stampers);
        }
    }
    for stamp in stamps {
        let mark = Mark {
            id: stamp.id,
            by: stamp.feed,
            seq: stamp.seq,
            at: stamp.at,
        };
        for seen in stamp
            .body
            .get("seen")
            .and_then(Json::as_array)
            .unwrap_or_default()
        {
            if let Ok(line) = reference(seen) {
                if facts.lines.contains_key(&line) {
                    facts.stamps.entry(line).or_default().push(mark);
                }
            }
        }
    }
    facts
}

/// The first line in a player's own feed counts, so nobody can swap a request after seeing others.
fn keep<K: Ord, T>(table: &mut BTreeMap<K, Said<T>>, slot: K, new: Said<T>) {
    match table.get(&slot) {
        Some(old) if old.mark.seq <= new.mark.seq => {}
        _ => {
            table.insert(slot, new);
        }
    }
}

impl Facts {
    fn add(&mut self, entry: &Entry, stampers: &BTreeSet<Key>) -> Result<()> {
        let (by, body) = (entry.feed, &entry.body);
        let mark = Mark {
            id: entry.id,
            by,
            seq: entry.seq,
            at: entry.at,
        };
        let last = self.terms.clock.rounds - 1;
        let round = |fields: &Fields<'_>| uint(fields.at("round"), last);
        match entry.kind.as_str() {
            "ask" => {
                let said = Fields::of(body, &["game", "round", "units"], "ask")?;
                let what = said.between("units", 1, MAX_ASK)?;
                keep(
                    self.asks.entry(round(&said)?).or_default(),
                    by,
                    Said { mark, what },
                );
            }
            "result" => {
                let said = Fields::of(body, &["game", "round", "shard", "answer"], "result")?;
                let (shard, what) = (said.uint("shard")?, said.reference("answer")?);
                keep(
                    self.results.entry(round(&said)?).or_default(),
                    (by, shard),
                    Said { mark, what },
                );
            }
            "seal" => {
                let said = Fields::of(body, &["game", "round", "commit"], "seal")?;
                let what = Seal {
                    round: round(&said)?,
                    commit: said.reference("commit")?,
                };
                keep(
                    self.seals.entry(what.round).or_default(),
                    by,
                    Said { mark, what },
                );
                self.sealed.insert(entry.id, Said { mark, what });
            }
            "open" => {
                let said = Fields::of(body, &["game", "round", "seal", "answer", "salt"], "open")?;
                let salt = bytes32(said.at("salt").as_str().unwrap_or_default())?;
                let what = Opened {
                    answer: said.reference("answer")?,
                    salt,
                };
                let slot = (by, said.reference("seal")?);
                keep(
                    self.opened.entry(round(&said)?).or_default(),
                    slot,
                    Said { mark, what },
                );
            }
            kind @ ("deal" | "lock" | "settle") if by == self.terms.host => {
                let said = Fields::of(body, &["game", "round", "page"], kind)?;
                let step = match kind {
                    "deal" => Step::Deal,
                    "lock" => Step::Lock,
                    _ => Step::Settle,
                };
                let what = said.reference("page")?;
                keep(&mut self.host, (step, round(&said)?), Said { mark, what });
            }
            "pledge"
                if self.terms.drawn()
                    && stampers.contains(&by)
                    && entry.at < self.terms.clock.opens =>
            {
                let said = Fields::of(body, &["game", "top"], "pledge")?;
                let what = bytes32(said.at("top").as_str().unwrap_or_default())?;
                keep(&mut self.pledges, by, Said { mark, what });
            }
            "drop" if stampers.contains(&by) => {
                let said = Fields::of(body, &["game", "round", "value"], "drop")?;
                let what = bytes32(said.at("value").as_str().unwrap_or_default())?;
                keep(
                    self.drops.entry(round(&said)?).or_default(),
                    by,
                    Said { mark, what },
                );
            }
            _ => return Ok(()),
        }
        self.lines.insert(entry.id, mark);
        Ok(())
    }

    /// Who stamped this line before a moment, among the lines that `upto` covers.
    pub fn stamped<'a>(
        &'a self,
        line: &Ref,
        before: u64,
        upto: &'a Upto,
    ) -> impl Iterator<Item = Key> + 'a {
        let covered = move |mark: &&Mark| {
            mark.at < before && upto.get(&mark.by).is_some_and(|last| mark.seq <= *last)
        };
        self.stamps
            .get(line)
            .into_iter()
            .flatten()
            .filter(covered)
            .map(|mark| mark.by)
    }

    #[must_use]
    pub fn arrived(&self, line: &Ref, before: u64, upto: &Upto) -> bool {
        self.stamped(line, before, upto).next().is_some()
    }

    /// All that this reader has of each stamper's feed.
    #[must_use]
    pub fn everything(&self) -> Upto {
        self.heads
            .iter()
            .map(|(who, (seq, _))| (*who, *seq))
            .collect()
    }

    /// Two people know each other when each has vouched for the other. One side alone could put a stranger on a
    /// crowded seat.
    #[must_use]
    pub fn invited(&self, guest: Key, by: Key) -> bool {
        self.vouches.contains(&(by, guest)) && self.vouches.contains(&(guest, by))
    }
}

/// Binds an answer to one player and one round, so a copied seal is useless to anybody else.
#[must_use]
pub fn commitment(game: &Ref, round: u64, player: &Key, answer: &Ref, salt: &Bytes) -> Ref {
    let what = object! {
        "game" => *game, "round" => round, "player" => *player, "answer" => *answer, "salt" => hex::encode(salt),
    };
    hash("popperpad/commons/commit/1", &what)
}

/// What earlier settled rounds established.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// Checked units, or pay for a moved record.
    pub earned: BTreeMap<Key, u64>,
    /// Shards with a checked result, from `low` up.
    pub done: BTreeSet<u64>,
    /// Every shard below this is done.
    pub low: u64,
    /// Shard -> the unsettled round it is dealt in.
    pub out: BTreeMap<u64, u64>,
    /// Sealed: the public best.
    pub record: Option<u64>,
    /// Pledgers who did not drop.
    pub struck: BTreeSet<Key>,
    /// The entries of a void round, to be drawn again.
    pub carried: Vec<(Key, Ref)>,
}

/// Checked units that hosts named in the terms have settled for somebody.
pub type Elsewhere = BTreeMap<Key, u64>;
/// Guest -> who brought them.
pub type Invited = BTreeMap<Key, Key>;

fn seated(terms: &Terms, earned: &BTreeMap<Key, u64>, elsewhere: &Elsewhere) -> BTreeSet<Key> {
    let units = |key: &Key| {
        let of = |table: &BTreeMap<Key, u64>| table.get(key).copied().unwrap_or(0);
        of(earned).saturating_add(of(elsewhere))
    };
    earned
        .keys()
        .chain(elsewhere.keys())
        .filter(|key| units(key) >= terms.bar)
        .copied()
        .collect()
}

// --- dealt games ---------------------------------------------------------------------------------------------------

#[must_use]
pub fn asks_in_time(facts: &Facts, n: u64, upto: &Upto) -> BTreeMap<Key, (u64, Ref)> {
    let close = window(&facts.terms, n).close;
    let asks = facts.asks.get(&n).into_iter().flatten();
    asks.filter(|(_, ask)| facts.arrived(&ask.mark.id, close, upto))
        .map(|(who, ask)| (*who, (ask.what, ask.mark.id)))
        .collect()
}

/// Who works on what. The first asks to be met are shuffled by a hash of everything that was asked, which decides
/// only the units that do not divide evenly.
#[must_use]
pub fn deal_page(
    terms: &Terms,
    n: u64,
    asks: &BTreeMap<Key, (u64, Ref)>,
    history: &History,
    invited: &Invited,
    elsewhere: &Elsewhere,
) -> Deal {
    let mut lines: Vec<Ref> = asks.values().map(|(_, line)| *line).collect();
    lines.sort_unstable();
    let luck = hash(
        "popperpad/commons/deal/1",
        &object! {"game" => terms.id, "round" => n, "asks" => lines},
    );
    let order = shuffled(&luck.0, asks.keys().copied());
    let own = seated(terms, &history.earned, elsewhere);
    let seats: BTreeMap<Key, String> = order
        .iter()
        .map(|who| (*who, seat_of(*who, &own, invited)))
        .collect();
    let wanted = asks
        .iter()
        .map(|(who, (units, _))| (*who, *units))
        .collect();
    let budget = match terms.reward {
        Reward::Dealt { budget, .. } => budget,
        Reward::Sealed(_) => 0,
    };
    let grants = deal(&wanted, &seats, budget, &order, terms.lobby);
    // Lowest numbers first, leaving out what is done or still outside in a round that is not settled.
    let mut free = (history.low..terms.count)
        .filter(|i| !history.done.contains(i) && !history.out.contains_key(i));
    let mut dealt: Vec<(Key, Vec<u64>)> = order
        .iter()
        .map(|who| {
            (
                *who,
                free.by_ref()
                    .take(grants.get(who).map_or(0, |units| *units as usize))
                    .collect(),
            )
        })
        .filter(|(_, shards): &(Key, Vec<u64>)| !shards.is_empty())
        .collect();
    dealt.sort_unstable();
    Deal {
        game: terms.id,
        round: n,
        asks: asks
            .iter()
            .map(|(who, (units, line))| (*who, *units, *line))
            .collect(),
        seats: seats.into_iter().collect(),
        dealt,
        basis: Default::default(),
    }
}

/// Check every result that arrived for a shard its author was dealt, and pay for the units that hold.
pub fn settle_deal(facts: &Facts, n: u64, page: &Deal, upto: &Upto, world: &dyn World) -> Paid {
    let (terms, due) = (&facts.terms, window(&facts.terms, n).due);
    let mut out = Paid {
        game: terms.id,
        round: n,
        results: Vec::new(),
        missed: Vec::new(),
        missing: Vec::new(),
        paid: Vec::new(),
        upto: upto.clone(),
    };
    let (mut checked, mut missed) = (BTreeMap::new(), BTreeMap::new());
    for (who, shard) in page
        .dealt
        .iter()
        .flat_map(|(who, shards)| shards.iter().map(|shard| (*who, *shard)))
    {
        let Some(result) = facts
            .results
            .get(&n)
            .and_then(|rows| rows.get(&(who, shard)))
        else {
            continue;
        };
        if !facts.arrived(&result.mark.id, due, upto) {
            continue;
        }
        let Some(answer) = world.blob(&result.what) else {
            out.missing.push(result.mark.id);
            continue;
        };
        match world.score(terms, Some(shard), &answer, None) {
            Ok(units) if units <= terms.size => {
                out.results.push((who, shard, result.mark.id, units));
                *checked.entry(who).or_insert(0) += units;
            }
            _ => *missed.entry(who).or_insert(0) += 1,
        }
    }
    let rate = match terms.reward {
        Reward::Dealt { rate, .. } => rate,
        Reward::Sealed(_) => 0,
    };
    out.missing.sort_unstable();
    out.missed = missed.into_iter().collect();
    out.paid = per_unit(&checked, rate);
    out
}

// --- sealed games --------------------------------------------------------------------------------------------------

/// Freeze who is in. After a void round the same entries are drawn again and nobody new can join them, so an answer
/// that was already opened cannot be copied into the new draw.
#[must_use]
pub fn lock_page(facts: &Facts, n: u64, upto: &Upto, history: &History) -> Lock {
    let close = window(&facts.terms, n).close;
    let mut seals = history.carried.clone();
    if seals.is_empty() {
        let fresh = facts.seals.get(&n).into_iter().flatten();
        seals = fresh
            .filter(|(_, seal)| facts.arrived(&seal.mark.id, close, upto))
            .map(|(who, seal)| (*who, seal.mark.id))
            .collect();
    }
    Lock {
        game: facts.terms.id,
        round: n,
        seals,
        basis: Default::default(),
    }
}

/// The value a pledger dropped in time. Players open their answers without waiting for it, so a pledger who shows a
/// draw late gains nothing over one who shows it last.
#[must_use]
pub fn draw_shown(facts: &Facts, n: u64, who: &Key, upto: &Upto) -> Option<Bytes> {
    let said = facts.drops.get(&n)?.get(who)?;
    let in_time = said.mark.at < window(&facts.terms, n).drop && said.mark.seq <= *upto.get(who)?;
    // Walk back along the chain: the value for round n is n + 1 steps before the pledge.
    (in_time && walk(&said.what, n + 1) == facts.pledges.get(who)?.what).then_some(said.what)
}

/// A draw goes on while more than half of the named witnesses are still in it. With an honest majority the host can
/// then neither know a draw early nor strike an honest witness unnoticed.
#[must_use]
pub fn enough_pledgers(facts: &Facts, struck: &BTreeSet<Key>) -> bool {
    let left = facts
        .terms
        .witnesses
        .iter()
        .filter(|who| facts.pledges.contains_key(who) && !struck.contains(who));
    left.count() >= facts.terms.most()
}

/// More than half of the witnesses saw the lock before anybody opened an answer. Otherwise the host could show it too
/// late for others to open, or add a copy of an answer it has already read.
#[must_use]
pub fn lock_shown(facts: &Facts, n: u64, lock: &Ref, upto: &Upto) -> bool {
    let seen: BTreeSet<Key> = facts
        .stamped(lock, window(&facts.terms, n).drop, upto)
        .collect();
    facts
        .terms
        .witnesses
        .iter()
        .filter(|who| seen.contains(who))
        .count()
        >= facts.terms.most()
}

/// The seed of a round, or the pledgers who failed. One honest pledger makes it unpredictable.
fn round_seed(
    facts: &Facts,
    n: u64,
    lock: &Ref,
    history: &History,
    upto: &Upto,
) -> Result<Bytes, Vec<Key>> {
    let (mut drops, mut failed) = (BTreeMap::new(), Vec::new());
    for who in facts
        .pledges
        .keys()
        .filter(|who| !history.struck.contains(who))
    {
        match draw_shown(facts, n, who, upto) {
            Some(value) => {
                drops.insert(*who, value);
            }
            None => failed.push(*who),
        }
    }
    if failed.is_empty() && !drops.is_empty() {
        Ok(mix(&facts.terms.id, n, lock, &drops))
    } else {
        Err(failed)
    }
}

/// The answer may have been opened in this round, or in a void round before it.
#[must_use]
pub fn opened_in_time<'a>(
    facts: &'a Facts,
    n: u64,
    seal: &Said<Seal>,
    upto: &Upto,
) -> Option<&'a Said<Opened>> {
    (seal.what.round..=n).find_map(|m| {
        let said = facts.opened.get(&m)?.get(&(seal.mark.by, seal.mark.id))?;
        facts
            .arrived(&said.mark.id, window(&facts.terms, m).due, upto)
            .then_some(said)
    })
}

/// What settling a sealed round needs besides the lines.
pub struct Round<'a> {
    pub n: u64,
    pub lock: &'a Lock,
    pub lock_line: &'a Ref,
    pub history: &'a History,
    pub invited: &'a Invited,
    pub elsewhere: &'a Elsewhere,
}

pub fn settle_sealed(facts: &Facts, round: &Round<'_>, upto: &Upto, world: &dyn World) -> Scored {
    let (terms, n) = (&facts.terms, round.n);
    let Reward::Sealed(prices) = terms.reward else {
        unreachable!("the terms of a sealed game have prices")
    };
    let record = round.history.record.unwrap_or(prices.start);
    let mut out = Scored {
        game: terms.id,
        round: n,
        void: None,
        struck: Vec::new(),
        seed: None,
        scores: Vec::new(),
        missed: Vec::new(),
        missing: Vec::new(),
        paid: Vec::new(),
        record,
        upto: upto.clone(),
    };
    if !lock_shown(facts, n, round.lock_line, upto) {
        out.void = Some(Void::Lock);
        return out;
    }
    if terms.drawn() {
        match round_seed(facts, n, round.lock_line, round.history, upto) {
            Ok(seed) => out.seed = Some(seed),
            Err(failed) => {
                (out.void, out.struck) = (Some(Void::Draw), failed);
                return out;
            }
        }
    }
    let own = seated(terms, &round.history.earned, round.elsewhere);
    let sealed: BTreeMap<Key, Ref> = round.lock.seals.iter().copied().collect();
    let mut missed = BTreeMap::new();
    for who in shuffled(
        &out.seed.unwrap_or(round.lock_line.0),
        sealed.keys().copied(),
    ) {
        let Some(seal) = facts.sealed.get(&sealed[&who]) else {
            continue;
        };
        let Some(opened) = opened_in_time(facts, n, seal, upto) else {
            continue;
        };
        let Opened { answer, salt } = opened.what;
        if commitment(&terms.id, seal.what.round, &who, &answer, &salt) != seal.what.commit {
            *missed.entry(who).or_insert(0) += 1;
            continue;
        }
        let Some(bytes) = world.blob(&answer) else {
            out.missing.push(opened.mark.id);
            continue;
        };
        match world.score(terms, None, &bytes, out.seed.as_ref()) {
            Ok(score) if score <= MAX_INT => {
                out.scores.push((
                    who,
                    seat_of(who, &own, round.invited),
                    score,
                    opened.mark.id,
                ));
            }
            _ => *missed.entry(who).or_insert(0) += 1,
        }
    }
    let scores: Vec<_> = out
        .scores
        .iter()
        .map(|(who, seat, score, _)| (*who, seat.clone(), *score))
        .collect();
    let (paid, best) = relay(&prices, record, &scores);
    out.missing.sort_unstable();
    out.missed = missed.into_iter().collect();
    out.paid = paid.into_iter().collect();
    out.record = best;
    out
}

impl History {
    /// Remember what is outside from the moment a round is dealt, before it is settled.
    pub fn dealt(&mut self, page: &Deal) {
        self.out.extend(
            page.dealt
                .iter()
                .flat_map(|(_, shards)| shards)
                .map(|shard| (*shard, page.round)),
        );
    }

    /// Fold in one settled round. `first` is its deal or lock.
    pub fn settled(&mut self, first: &First, settle: &Settle) {
        match (settle, first) {
            (Settle::Paid(page), _) => {
                self.out.retain(|_, round| *round != page.round);
                for (who, shard, _, units) in &page.results {
                    *self.earned.entry(*who).or_insert(0) += units;
                    if *units > 0 && *shard >= self.low {
                        self.done.insert(*shard);
                    }
                }
                while self.done.remove(&self.low) {
                    self.low += 1;
                }
            }
            (Settle::Scored(page), first) => {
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
