//! Read a whole game and say what is owed and whether anybody broke the rules.
//!
//! The host's pages are claims. Each is computed again from the lines it names, and then searched for lines it should
//! have named. The first page that fails ends the game for this reader: earlier rounds stand, the difference is shown,
//! and nothing after it counts. A reader who lacks a line that a page names or rests on waits and blames nobody.

use crate::facts::{Mark, Opened, Reach, Said, Shown, Step, Table, Upto, World};
use crate::host::{MOST_PROOFS, MOST_SHOWN};
use crate::name::{Key, Ref};
use crate::page;
use crate::pages::{Basis, Bond, Deal, First, Lock, Paid, Scored, Settle, Void};
use crate::rounds::{
    admitted, deal_page, fits, paid_page, part_of_seat, scored_page, unseals, window, worth, At,
    Counted, Drop, Elsewhere, Facts, Heard, History, Invited, Seating,
};
use crate::seats::{LOBBY, MOST_ON_SEAT, MOST_SEATED, MOST_STEPS};
use crate::terms::{Reward, Terms};
use popperpad_core::{Error, Json, Result};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

/// Settlements by hosts the terms honor that list work of a player.
pub type Settlements = BTreeMap<Key, Vec<Ref>>;

/// Signed evidence that a named key broke a rule. `lines` is everything needed to check it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub who: Key,
    pub what: Broke,
    pub round: u64,
    pub lines: Vec<Ref>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Broke {
    /// A page of the wrong kind, too early, twice or in the wrong order.
    OutOfOrder,
    /// The deal or the lock is not what the lines it names give.
    WrongStart,
    /// The settlement is not what the lines it names give.
    WrongSettlement,
    /// The page passes over a line that the host had stamped itself, or that enough witnesses had in time for one of
    /// them to be honest. So the host could have had it.
    LeftOut,
    /// The page says what had not arrived without having heard most witnesses.
    TooSoon,
    /// The page passes over a line that too few witnesses had in time to say whose fault that is, or an invitation. The
    /// game goes on.
    Unheard,
    /// Most witnesses did not see the lock in time.
    LateLock,
    /// Most witnesses were there when the round began and did not see who works on what until a quarter of the time to
    /// work was over.
    LateDeal,
    /// A witness did not show the value it had pledged.
    NoDraw,
}

impl Broke {
    /// Whether nothing after it counts.
    #[must_use]
    pub const fn stops(self) -> bool {
        !matches!(
            self,
            Self::Unheard | Self::LateLock | Self::LateDeal | Self::NoDraw
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    pub n: u64,
    pub first: First,
    /// The line that published the deal or the lock.
    pub first_line: Ref,
    pub settle: Option<Settle>,
    /// Lines whose answer this reader does not have yet. Then it cannot check the settlement.
    pub waiting_for: Vec<Ref>,
}

/// Something a page rests on that this reader does not have, so it can neither accept the page nor blame anybody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// Bytes named by a line.
    Bytes(Ref),
    /// A line by somebody.
    Line(Ref),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Game {
    pub history: History,
    pub rounds: Vec<Round>,
    pub owed: BTreeMap<Key, u64>,
    pub faults: Vec<Fault>,
    /// A rule was broken, or too few witnesses are left. No later page counts.
    pub halted: bool,
    pub needs: Vec<Need>,
}

impl Game {
    /// The first round that is not settled yet.
    #[must_use]
    pub fn next_round(&self) -> u64 {
        // They are settled in order.
        self.rounds.partition_point(|round| round.settle.is_some()) as u64
    }

    /// Whether no later round could pay anything: every shard is checked, or the record has reached the target. Then
    /// nobody asks, deals or confirms any more.
    #[must_use]
    pub fn finished(&self, terms: &Terms) -> bool {
        match terms.reward {
            Reward::Dealt { .. } => self.history.low >= terms.count,
            Reward::Sealed(prices) => self.history.record.unwrap_or(prices.start) >= prices.target,
        }
    }

    fn mark(&mut self, who: Key, what: Broke, round: u64, lines: Vec<Ref>) {
        let fault = Fault {
            who,
            what,
            round,
            lines,
        };
        self.faults.push(fault);
    }

    /// The host broke a rule, or this reader has to wait.
    fn stop(&mut self, why: Stop, host: Key, wrong: Broke, round: u64, line: Ref) -> bool {
        let (what, lines) = match why {
            Stop::Need(need) => {
                self.needs.push(need);
                return false;
            }
            Stop::Wrong | Stop::Unseen(Blame::Wrong) => (wrong, vec![line]),
            Stop::TooSoon | Stop::Unseen(Blame::TooSoon) => (Broke::TooSoon, vec![line]),
            Stop::LeftOut(other) => (Broke::LeftOut, vec![line, other]),
        };
        self.mark(host, what, round, lines);
        self.halted = true;
        false
    }
}

pub(crate) enum Stop {
    Need(Need),
    /// A page of the wrong shape is a wrong page, not an error in the reader.
    Wrong,
    TooSoon,
    LeftOut(Ref),
    /// The page says that something came in time, and nothing here shows it. A line that is missing here may.
    Unseen(Blame),
}

/// What it is if nothing is missing.
#[derive(Clone, Copy)]
pub(crate) enum Blame {
    Wrong,
    TooSoon,
}

impl From<Error> for Stop {
    fn from(_: Error) -> Self {
        Self::Wrong
    }
}

/// Follow the host's pages in the order they were published.
#[must_use]
pub fn replay(facts: &Facts, world: &dyn World) -> Game {
    let mut game = Game::default();
    let mut pages: Vec<_> = facts.host.iter().collect();
    pages.sort_by_key(|(_, said)| (said.mark.seq, said.mark.id));
    for ((step, n), said) in pages {
        let on = match step {
            Step::Settle => settled(&mut game, facts, *n, said, world),
            Step::Deal | Step::Lock => opened(&mut game, facts, *step, *n, said, world),
        };
        if !on {
            break;
        }
    }
    game
}

/// The host's page.
fn load<T>(
    said: &Said<Ref>,
    world: &dyn World,
    read: impl Fn(&Json) -> Result<T>,
) -> Result<T, Stop> {
    let raw = world.blob(&said.what);
    let raw = raw.ok_or(Stop::Need(Need::Bytes(said.what)))?;
    Ok(read(&page::read(&raw, &said.what)?)?)
}

/// One page and what a reader has to judge it.
struct Judge<'a> {
    facts: &'a Facts,
    history: &'a History,
    world: &'a dyn World,
    n: u64,
    reach: Reach,
    sure: OnceCell<Reach>,
    /// A line that the page passes over without proof that the host could have had it.
    unheard: Option<Ref>,
}

impl<'a> Judge<'a> {
    fn new(
        game: &'a Game,
        facts: &'a Facts,
        n: u64,
        upto: &Upto,
        own: u64,
        world: &'a dyn World,
    ) -> Self {
        Self {
            facts,
            history: &game.history,
            world,
            n,
            reach: Reach {
                upto: upto.clone(),
                own,
            },
            sure: OnceCell::new(),
            unheard: None,
        }
    }

    /// Before a page can be worked out again a reader needs every line that it rests on.
    fn grounds(&self) -> Result<(), Stop> {
        for (who, (seq, line)) in &self.reach.upto {
            if !self.facts.terms.witnesses.contains(who) {
                return Err(Stop::Wrong);
            }
            let mark = self.facts.lines.get(line);
            let mark = mark.ok_or(Stop::Need(Need::Line(*line)))?;
            if (mark.by, mark.seq) != (*who, *seq) {
                return Err(Stop::Wrong);
            }
        }
        Ok(())
    }

    /// A line that is missing here on the way back from one that the page rests on.
    fn gap(&self) -> Option<Ref> {
        let mut last = self.reach.upto.values();
        last.find_map(|(_, line)| self.world.gap(line))
    }

    /// The part of what the page rests on that is here without a gap. Only that proves anything against a host. A witness
    /// can tell two stories, and as long as a line of the one that the host heard is missing, what is here by the same
    /// witness may be from the other.
    fn sure(&self) -> &Reach {
        self.sure.get_or_init(|| {
            let whole = |(_, (_, line)): &(&Key, &(u64, Ref))| {
                self.facts.lines.contains_key(line) && self.world.gap(line).is_none()
            };
            let whole = self.reach.upto.iter().filter(whole);
            Reach {
                upto: whole.map(|(who, last)| (*who, *last)).collect(),
                own: self.reach.own,
            }
        })
    }

    /// The page also rests on everything that its witnesses wrote before the lines it names. As long as some of that is
    /// missing here, something may have come in time without this reader knowing, and nobody is blamed for saying so.
    fn fair<T>(&self, judged: Result<T, Stop>) -> Result<T, Stop> {
        judged.map_err(|why| match (why, self.gap()) {
            (Stop::Unseen(_), Some(missing)) => Stop::Need(Need::Line(missing)),
            (why, _) => why,
        })
    }

    // --- what is proven although something is missing ---
    //
    // A host can name a line or bytes that nobody ever gets to see, and then its page cannot be worked out again. So what
    // the lines that are here prove by themselves is looked at as well. A host that goes further than that and keeps back
    // the page itself, or what all its witnesses said, cannot be blamed for anything. It is like one that stops: nobody
    // can go on with the game, and everybody can see why.

    /// Whether the page itself rests on proof that a line arrived in time, and the host could have had it.
    fn proven(&self, line: &Ref, before: u64) -> bool {
        self.could_be_had(line, before) && self.facts.arrived(line, before, self.sure())
    }

    /// Somebody who is not on a first page although they were in time, and although so few are on it that there was room
    /// whatever seat each of them has.
    fn shut_out(&self, first: &First) -> Result<(), Stop> {
        let close = window(&self.facts.terms, self.n).close;
        let few = |named: usize| named < MOST_ON_SEAT;
        let missing = match first {
            First::Deal(page) if few(page.asks.len()) => {
                let named: BTreeSet<Key> = page.asks.iter().map(|row| row.0).collect();
                let known = |line: &Ref| self.facts.known_to_host(line, close, self.sure());
                first_missing(self.facts.asks.get(&self.n), &named, known)
            }
            // A repeated round takes no new entries.
            First::Lock(page) if few(page.seals.len()) && self.history.carried.is_empty() => {
                let named: BTreeSet<Key> = page.seals.iter().map(|row| row.0).collect();
                let proven = |line: &Ref| self.proven(line, close);
                first_missing(self.facts.seals.get(&self.n), &named, proven)
            }
            _ => None,
        };
        missing.map_or(Ok(()), |line| Err(Stop::LeftOut(line)))
    }

    /// What a settlement passes over although it was there, and what it says about an answer that is here and is not so.
    fn belied(&self, round: &Round, settle: &Settle) -> Result<(), Stop> {
        let (facts, n) = (self.facts, self.n);
        let (terms, span) = (&facts.terms, window(&facts.terms, n));
        match (&round.first, settle) {
            (First::Deal(deal), Settle::Paid(page)) => {
                let named: BTreeSet<(Key, u64)> =
                    page.results.iter().map(|row| (row.0, row.1)).collect();
                let claims: BTreeMap<Ref, (Key, u64, u64)> = page
                    .results
                    .iter()
                    .map(|(who, shard, line, units)| (*line, (*who, *shard, *units)))
                    .collect();
                let missed: BTreeMap<Key, BTreeSet<Ref>> = by_person(&page.missed);
                let rows = facts.results.get(&n).into_iter().flatten();
                for ((who, shard), lines) in rows {
                    let ids = || lines.iter().map(|said| said.mark.id);
                    for said in lines {
                        let line = said.mark.id;
                        let failed = missed.get(who).is_some_and(|lines| lines.contains(&line));
                        let claim = match claims.get(&line) {
                            Some((whose, place, units)) if (whose, place) == (who, shard) => {
                                Some(*units)
                            }
                            None if failed => None,
                            _ => continue,
                        };
                        let found = worth(terms, Some(*shard), &said.what, None, self.world);
                        if found.is_some_and(|found| found != claim) {
                            return Err(Stop::Wrong);
                        }
                    }
                    let dealt = || {
                        let mut deals = deal.dealt.iter();
                        deals.any(|(whose, shards)| whose == who && shards.contains(shard))
                    };
                    // Which patch an answer that failed belongs to shows only when its line is here.
                    let unknown = |line: &Ref| !facts.lines.contains_key(line);
                    let excused = missed.get(who).is_some_and(|lines| {
                        lines.iter().any(unknown) || ids().any(|line| lines.contains(&line))
                    });
                    if named.contains(&(*who, *shard)) || excused || !dealt() {
                        continue;
                    }
                    if let Some(line) = ids().find(|line| self.proven(line, span.due)) {
                        return Err(Stop::LeftOut(line));
                    }
                }
            }
            (First::Lock(lock), Settle::Scored(page)) => {
                if page.void == Some(Void::Lock) {
                    let shown = facts.doubted(&round.first_line, span.shown, self.sure());
                    return match shown {
                        Shown::InTime => Err(Stop::Wrong),
                        _ => Ok(()),
                    };
                }
                if terms.drawn() {
                    self.drops_omitted(lock, page)?;
                }
                if page.void.is_some() {
                    return Ok(());
                }
                let scores = page.scores.iter().map(|row| (row.0, (row.3, Some(row.2))));
                let missed = page.missed.iter().map(|row| (row.0, (row.1, None)));
                let claims: BTreeMap<Key, (Ref, Option<u64>)> = scores.chain(missed).collect();
                for (who, seal) in &lock.seals {
                    let Some(seal) = facts.sealed.get(seal) else {
                        continue;
                    };
                    let mut lines = facts.openings(n, seal);
                    let Some((line, claim)) = claims.get(who) else {
                        let proven =
                            |(said, due): &(&Said<Opened>, u64)| self.proven(&said.mark.id, *due);
                        if let Some((said, _)) = lines.find(proven) {
                            return Err(Stop::LeftOut(said.mark.id));
                        }
                        continue;
                    };
                    let Some((said, _)) = lines.find(|(said, _)| said.mark.id == *line) else {
                        continue;
                    };
                    let seed = page.seed.as_ref();
                    let found = match unseals(terms, seal, &said.what) {
                        true => worth(terms, None, &said.what.answer, seed, self.world),
                        false => Some(None),
                    };
                    if found.is_some_and(|found| found != *claim) {
                        return Err(Stop::Wrong);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// A value for a draw that the page passes over.
    fn drops_omitted(&self, lock: &Lock, page: &Scored) -> Result<(), Stop> {
        let (facts, n) = (self.facts, self.n);
        let drop = window(&facts.terms, n).drop;
        let named: BTreeSet<Key> = page.drops.iter().map(|(who, _)| *who).collect();
        for (who, pledge) in lock.pledges.iter().filter(|(who, _)| !named.contains(who)) {
            let Some(pledge) = facts.pledge(who, pledge) else {
                continue;
            };
            let lines = facts.drops.get(&n).and_then(|rows| rows.get(who));
            for said in lines.into_iter().flatten() {
                if fits(self.history, pledge, n, &said.what) && self.drop_proven(&said.mark, drop) {
                    return Err(Stop::LeftOut(said.mark.id));
                }
            }
        }
        Ok(())
    }

    fn drop_proven(&self, drop: &Mark, before: u64) -> bool {
        let (facts, sure) = (self.facts, self.sure());
        let had = facts.witnesses_of_drop(drop, before) >= facts.terms.few()
            || facts.host_had(&drop.id, before, sure);
        had && facts.drop_seen(drop, before, sure)
    }

    // --- working a page out again ---

    /// What the page passed over without proof, if nothing is missing here that could explain it.
    fn unheard(&self) -> Option<Ref> {
        self.unheard.filter(|_| self.gap().is_none())
    }

    /// People correct themselves, so a page has to take the latest line for a place that arrived in time.
    fn latest<'t, T: 't>(
        &mut self,
        lines: impl Iterator<Item = (&'t Said<T>, u64)>,
        named: &Ref,
    ) -> Result<(), Stop> {
        let newer = lines.skip_while(|(said, _)| said.mark.id != *named);
        for (said, before) in newer.skip(1) {
            self.passed_over(&said.mark.id, before)?;
        }
        Ok(())
    }

    /// The line that a page names for a place, if it is one of those that arrived there in time.
    fn named<'t, K: Ord, T>(
        &self,
        table: &'t Table<K, T>,
        place: &K,
        line: &Ref,
        before: u64,
    ) -> Result<&'t Said<T>, Stop> {
        self.here(line)?;
        let lines = table.get(&self.n).and_then(|rows| rows.get(place));
        let said = lines
            .into_iter()
            .flatten()
            .find(|said| said.mark.id == *line);
        let said = said.ok_or(Stop::Wrong)?;
        self.in_time(line, before)?;
        Ok(said)
    }

    /// A page may only say that something came in time if a stamp shows it.
    fn in_time(&self, line: &Ref, before: u64) -> Result<(), Stop> {
        let arrived = self.facts.arrived(line, before, &self.reach);
        arrived.then_some(()).ok_or(Stop::Unseen(Blame::Wrong))
    }

    fn here(&self, line: &Ref) -> Result<(), Stop> {
        let known = self.facts.lines.contains_key(line);
        known.then_some(()).ok_or(Stop::Need(Need::Line(*line)))
    }

    /// Whether the host could have had a line that arrived in time under the stamps this page rests on.
    fn could_be_had(&self, line: &Ref, before: u64) -> bool {
        self.facts.host_had(line, before, &self.reach)
            || self.facts.witnesses_of(line, before).len() >= self.facts.terms.few()
    }

    /// A line for a place that the page leaves empty.
    fn passed_over(&mut self, line: &Ref, before: u64) -> Result<(), Stop> {
        if self.facts.arrived(line, before, &self.reach) {
            if self.proven(line, before) {
                return Err(Stop::LeftOut(*line));
            }
            self.unheard.get_or_insert(*line);
        }
        Ok(())
    }

    /// Parts of a seat by player in one settlement by a host these terms honor.
    fn outside(&self, line: &Ref) -> Result<BTreeMap<Key, u64>, Stop> {
        let page = self.facts.outside.get(line);
        let (page, bar) = page.ok_or(Stop::Need(Need::Line(*line)))?;
        let raw = self.world.blob(page);
        let raw = raw.ok_or(Stop::Need(Need::Bytes(*page)))?;
        Ok(parts_of(&raw, page, *bar)?)
    }

    /// Both vouches of an invitation have to be here and say what the page says.
    fn bond(&self, guest: Key, bond: &Bond) -> Result<(), Stop> {
        for (line, by, whom) in [(bond.guests, guest, bond.by), (bond.theirs, bond.by, guest)] {
            let said = self.facts.vouched.get(&line);
            let said = said.ok_or(Stop::Need(Need::Line(line)))?;
            if *said != (by, whom) {
                return Err(Stop::Wrong);
            }
        }
        Ok(())
    }

    /// The invitations and outside work a page counts, each checked against the lines it rests on.
    fn seating(&self, basis: &Basis) -> Result<(Seating, BTreeSet<Key>), Stop> {
        for (guest, bond) in &basis.invites {
            self.bond(*guest, bond)?;
        }
        let (mut elsewhere, mut read) = (Elsewhere::new(), BTreeMap::new());
        for (who, lines) in &basis.elsewhere {
            for line in lines {
                if !read.contains_key(line) {
                    read.insert(*line, self.outside(line)?);
                }
                let units = read[line].get(who).copied().unwrap_or(0);
                let sum = elsewhere.entry(*who).or_insert(0_u64);
                *sum = sum.saturating_add(units);
            }
        }
        let bonds = basis.invites.iter();
        let invited: Invited = bonds.map(|(guest, bond)| (*guest, bond.by)).collect();
        let seating = Seating::new(&self.facts.terms, self.history, self.n, invited, &elsewhere);
        let vouched = elsewhere.into_keys();
        let vouched = vouched.filter(|who| seating.own.contains(who)).collect();
        Ok((seating, vouched))
    }

    /// Somebody who came with a person on a seat, and whom the page treats as new although there was room.
    ///
    /// Vouches are not confirmed by witnesses, and anybody can write an old date. So this is only marked where the page
    /// itself proves that the host had both vouches: it names a later line of each of the two.
    fn uninvited<T>(
        &mut self,
        table: &Table<Key, T>,
        page: &Basis,
        named: &BTreeMap<Key, Ref>,
        seating: &Seating,
    ) {
        let seated = named.keys().filter(|who| seating.seat(**who) != LOBBY);
        let proofs: usize = page.elsewhere.iter().map(|(_, lines)| lines.len()).sum();
        let full = page.invites.len() + MOST_STEPS > MOST_SEATED
            || seated.count() >= MOST_SEATED
            || proofs + MOST_PROOFS > MOST_SHOWN;
        if full || !self.history.carried.is_empty() {
            return;
        }
        let lines = named.values().filter_map(|line| self.facts.lines.get(line));
        let mut last: BTreeMap<Key, u64> = lines.map(|mark| (mark.by, mark.seq)).collect();
        last.extend(self.reach.upto.iter().map(|(who, (seq, _))| (*who, *seq)));
        last.insert(self.facts.terms.host, self.reach.own);
        let (facts, span) = (self.facts, window(&self.facts.terms, self.n));
        let (nobody, nothing) = (Invited::new(), Elsewhere::new());
        let own = Seating::new(&facts.terms, self.history, self.n, nobody, &nothing).own;
        let mut guests: BTreeMap<String, usize> = BTreeMap::new();
        for who in named.keys() {
            *guests.entry(seating.seat(*who)).or_insert(0) += 1;
        }
        let since = |by: Key, guest: Key| {
            let mark = facts.vouches.get(&(by, guest))?;
            let had = last.get(&by).is_some_and(|last| mark.seq < *last);
            let had = had && !facts.forked.contains(&by);
            (had && mark.at < span.asks_from).then_some(mark)
        };
        let came = |lines: &Vec<Said<T>>| {
            let mut lines = lines.iter();
            lines.any(|said| facts.arrived(&said.mark.id, span.close, &self.reach))
        };
        for (who, _) in table
            .get(&self.n)
            .into_iter()
            .flatten()
            .filter(|(_, lines)| came(lines))
        {
            if seating.seat(*who) != LOBBY {
                continue;
            }
            let known = facts.vouches.range((*who, Key([0; 32]))..);
            let known = known.map(|(pair, _)| *pair).take_while(|(by, _)| by == who);
            let friends = known
                .map(|(_, friend)| friend)
                .filter(|friend| own.contains(friend));
            let friends: Vec<(Key, Ref)> = friends
                .filter_map(|friend| {
                    since(*who, friend)?;
                    Some((friend, since(friend, *who)?.id))
                })
                .collect();
            let room = |(friend, _): &(Key, Ref)| {
                guests
                    .get(&friend.to_string())
                    .is_none_or(|count| *count < MOST_ON_SEAT)
            };
            if let Some((_, line)) = friends.first().filter(|_| friends.iter().all(room)) {
                self.unheard.get_or_insert(*line);
                return;
            }
        }
    }

    /// Nobody may be missing from a first page who asked in time and had room there.
    fn nobody_missing<T>(
        &mut self,
        table: &Table<Key, T>,
        named: &BTreeSet<Key>,
        seating: &Seating,
        close: u64,
    ) -> Result<(), Stop> {
        let (facts, dealt) = (self.facts, self.facts.terms.dealt());
        // Work may be dealt while witnesses sleep. Then only stamps that the page itself rests on prove anything.
        let heard = facts.quorum(close, &self.reach);
        let (mut proven, mut open) = (BTreeMap::new(), BTreeMap::new());
        let places = table.get(&self.n).into_iter().flatten();
        for (who, lines) in places.filter(|(who, _)| !named.contains(who)) {
            for line in lines.iter().map(|said| said.mark.id) {
                let arrived = facts.arrived(&line, close, &self.reach);
                let sure = if dealt {
                    facts.known_to_host(&line, close, self.sure())
                } else {
                    self.proven(&line, close)
                };
                if sure {
                    proven.entry(*who).or_insert(line);
                } else if arrived || (!heard && !facts.witnesses_of(&line, close).is_empty()) {
                    open.entry(*who).or_insert(line);
                }
            }
        }
        // Without anybody missing, so few people cannot be more than a page may hold.
        let small = named.len() <= MOST_ON_SEAT;
        for (missing, sure) in [(&proven, true), (&open, false)] {
            if missing.is_empty() && (small || !sure) {
                continue;
            }
            let people = named.iter().chain(proven.keys());
            let people = people.chain(missing.keys()).copied();
            let (people, upto) = (seating.seats(people), &self.reach.upto);
            let room = admitted(&facts.terms, self.n, self.history, &people, upto);
            if sure && !named.is_subset(&room) {
                return Err(Stop::Wrong);
            }
            if let Some((_, line)) = missing.iter().find(|(who, _)| room.contains(who)) {
                if sure {
                    return Err(Stop::LeftOut(*line));
                }
                self.unheard = Some(*line);
            }
        }
        Ok(())
    }

    /// Whether a first page is what the lines it names give, and who had a seat for what they did elsewhere.
    fn first(&mut self, page: &First) -> Result<BTreeSet<Key>, Stop> {
        self.grounds()?;
        let (seating, vouched) = self.seating(page.basis())?;
        let mine = match page {
            First::Deal(page) if self.facts.terms.dealt() => self.deal(page, &seating),
            First::Lock(page) if !self.facts.terms.dealt() => self.lock(page, &seating),
            _ => return Err(Stop::Wrong),
        };
        let same = mine.and_then(|mine| (mine == *page).then_some(()).ok_or(Stop::Wrong));
        self.fair(same).map(|()| vouched)
    }

    /// Whether a settlement is what the lines it names give, or the lines whose answers are not here.
    fn settle(&mut self, round: &Round, page: &Settle) -> Result<Result<(), Vec<Ref>>, Stop> {
        self.grounds()?;
        let mine = match (&round.first, page) {
            (First::Deal(deal), Settle::Paid(page)) => {
                let mine = self.paid(deal, page);
                mine.map(|mine| mine.map(Settle::Paid))
            }
            (First::Lock(lock), Settle::Scored(page)) => {
                let (seating, _) = self.seating(&lock.basis)?;
                let mine = self.scored(lock, round.first_line, &seating, page);
                mine.map(|mine| mine.map(Settle::Scored))
            }
            _ => return Err(Stop::Wrong),
        };
        let mine = mine.and_then(|mine| match mine {
            Ok(mine) if mine != *page => Err(Stop::Wrong),
            mine => Ok(mine.map(|_| ())),
        });
        self.fair(mine)
    }

    fn deal(&mut self, page: &Deal, seating: &Seating) -> Result<First, Stop> {
        let close = window(&self.facts.terms, self.n).close;
        let mut asks = BTreeMap::new();
        for (who, _, line) in &page.asks {
            let ask = self.named(&self.facts.asks, who, line, close)?;
            asks.insert(*who, (ask.what, *line));
            let lines = self.facts.asks[&self.n][who]
                .iter()
                .map(|said| &said.mark.id);
            for newer in lines.skip_while(|other| *other != line).skip(1) {
                // Work may be dealt while witnesses sleep, so only the stamps that the page rests on prove anything.
                if self.facts.known_to_host(newer, close, self.sure()) {
                    return Err(Stop::LeftOut(*newer));
                } else if self.facts.arrived(newer, close, &self.reach) {
                    self.unheard.get_or_insert(*newer);
                }
            }
        }
        let named = asks.keys().copied().collect();
        self.nobody_missing(&self.facts.asks, &named, seating, close)?;
        let named = asks.iter().map(|(who, (_, line))| (*who, *line)).collect();
        self.uninvited(&self.facts.asks, &page.basis, &named, seating);
        let mut mine = deal_page(&self.facts.terms, self.n, &asks, self.history, seating);
        mine.basis = page.basis.clone();
        Ok(First::Deal(mine))
    }

    fn lock(&mut self, page: &Lock, seating: &Seating) -> Result<First, Stop> {
        let (facts, close) = (self.facts, window(&self.facts.terms, self.n).close);
        if !facts.quorum(close, &self.reach) {
            return Err(Stop::TooSoon);
        }
        let mut seals = self.history.carried.clone();
        // A repeated round takes no new entries, so nobody can have been left out of it.
        if seals.is_empty() {
            for (who, line) in &page.seals {
                self.named(&facts.seals, who, line, close)?;
                let lines = facts.seals[&self.n][who].iter();
                self.latest(lines.map(|said| (said, close)), line)?;
            }
            let rows: BTreeMap<Key, Ref> = page.seals.iter().copied().collect();
            let named = rows.keys().copied().collect();
            self.nobody_missing(&facts.seals, &named, seating, close)?;
            self.uninvited(&facts.seals, &page.basis, &rows, seating);
            seals = rows.into_iter().collect();
        }
        let mut pledges = BTreeMap::new();
        for (who, line) in &page.pledges {
            self.here(line)?;
            if facts.pledge(who, line).is_none() || self.history.struck.contains(who) {
                return Err(Stop::Wrong);
            }
            pledges.insert(*who, *line);
        }
        Ok(First::Lock(Lock {
            game: facts.terms.id,
            round: self.n,
            seals,
            pledges: pledges.into_iter().collect(),
            basis: page.basis.clone(),
        }))
    }

    /// The settlement of a dealt round, from the lines it names.
    fn paid(&mut self, deal: &Deal, page: &Paid) -> Result<Result<Paid, Vec<Ref>>, Stop> {
        let (facts, n) = (self.facts, self.n);
        let due = window(&facts.terms, n).due;
        if !facts.quorum(due, &self.reach) {
            return Err(Stop::TooSoon);
        }
        let named = page.results.iter().map(|row| row.2);
        let named = named.chain(page.missed.iter().map(|row| row.1));
        let (named, missing): (BTreeSet<Ref>, BTreeSet<Ref>) =
            (named.collect(), page.missing.iter().copied().collect());
        for line in named.iter().chain(&missing) {
            self.here(line)?;
        }
        let empty = Vec::new();
        let (mut counted, mut absent) = (Vec::new(), BTreeSet::new());
        let dealt = deal.dealt.iter();
        for place in dealt.flat_map(|(who, shards)| shards.iter().map(|shard| (*who, *shard))) {
            let lines = facts.results.get(&n).and_then(|rows| rows.get(&place));
            let lines = lines.unwrap_or(&empty);
            if let Some(said) = lines.iter().find(|said| named.contains(&said.mark.id)) {
                let said = self.named(&facts.results, &place, &said.mark.id, due)?;
                self.latest(lines.iter().map(|said| (said, due)), &said.mark.id)?;
                counted.push(Counted {
                    who: place.0,
                    shard: place.1,
                    line: said.mark.id,
                    answer: said.what,
                });
                continue;
            }
            for line in lines.iter().map(|said| &said.mark.id) {
                self.passed_over(line, due)?;
                if missing.contains(line) {
                    self.in_time(line, due)?;
                    absent.insert(*line);
                }
            }
        }
        let upto = &self.reach.upto;
        Ok(paid_page(
            &facts.terms,
            n,
            &counted,
            absent,
            page.late,
            upto,
            self.world,
        ))
    }

    /// The settlement of a sealed round, from the lines it names.
    fn scored(
        &mut self,
        lock: &Lock,
        line: Ref,
        seating: &Seating,
        page: &Scored,
    ) -> Result<Result<Scored, Vec<Ref>>, Stop> {
        let (facts, n) = (self.facts, self.n);
        let span = window(&facts.terms, n);
        if !facts.quorum(span.due, &self.reach) {
            return Err(Stop::TooSoon);
        }
        let named = page.scores.iter().map(|row| row.3);
        let named = named.chain(page.missed.iter().map(|row| row.1));
        let (named, missing): (BTreeSet<Ref>, BTreeSet<Ref>) =
            (named.collect(), page.missing.iter().copied().collect());
        let drops = page.drops.iter().map(|(_, line)| line);
        for line in named.iter().chain(&missing).chain(drops) {
            self.here(line)?;
        }
        let mut heard = Heard::default();
        let at_most = facts.shown(&line, span.shown, &self.reach);
        let shown = if page.void == Some(Void::Lock) {
            facts.doubted(&line, span.shown, &self.reach)
        } else {
            at_most
        };
        if page.void != Some(Void::Lock) && shown != Shown::InTime {
            return Err(Stop::Unseen(match shown {
                Shown::Unclear => Blame::TooSoon,
                _ => Blame::Wrong,
            }));
        }
        heard.unlocked = shown != Shown::InTime;
        if !heard.unlocked && facts.terms.drawn() {
            self.drops(lock, page, &mut heard)?;
        }
        let drawn = facts.terms.drawn() && !heard.unlocked;
        let void = drawn && heard.drops.len() < facts.terms.few();
        let seals = lock
            .seals
            .iter()
            .filter_map(|(_, seal)| facts.sealed.get(seal));
        // An answer that is open counts, unless the lock was late or there was no draw.
        for seal in seals.filter(|_| at_most != Shown::Late && !void) {
            let lines = || facts.openings(n, seal);
            if let Some((said, due)) = lines().find(|(said, _)| named.contains(&said.mark.id)) {
                self.in_time(&said.mark.id, due)?;
                self.latest(lines(), &said.mark.id)?;
                heard.opened.push((*seal, *said));
                continue;
            }
            for (said, due) in lines() {
                let line = &said.mark.id;
                // An honest host waits here: a witness who confirmed this answer had proof that the lock was in time,
                // and there are enough others who may still turn out to have it.
                if shown == Shown::Unclear
                    && facts.arrived(line, due, &self.reach)
                    && facts.may_be_wanted(line, due, &self.reach)
                {
                    return Err(Stop::TooSoon);
                }
                self.passed_over(line, due)
                    .map_err(|stop| match (stop, shown) {
                        // A lock that is not clear has to wait when somebody has opened an answer.
                        (Stop::LeftOut(_), Shown::Unclear | Shown::Late) => Stop::TooSoon,
                        (stop, _) => stop,
                    })?;
                if missing.contains(line) {
                    self.in_time(line, due)?;
                    heard.missing.insert(*line);
                }
            }
        }
        let at = At {
            n,
            lock: line,
            record: self.history.record,
            seating,
        };
        let upto = &self.reach.upto;
        Ok(scored_page(&facts.terms, at, heard, upto, self.world))
    }

    /// Every pledger either showed a value in time or is struck.
    fn drops(&mut self, lock: &Lock, page: &Scored, heard: &mut Heard) -> Result<(), Stop> {
        let (facts, n) = (self.facts, self.n);
        let drop = window(&facts.terms, n).drop;
        let named: BTreeMap<Key, Ref> = page.drops.iter().copied().collect();
        let empty = Vec::new();
        for (who, pledge) in &lock.pledges {
            let pledge = facts.pledge(who, pledge).ok_or(Stop::Wrong)?;
            let lines = facts.drops.get(&n).and_then(|rows| rows.get(who));
            let lines = lines.unwrap_or(&empty);
            let right = |said: &&Said<_>| fits(self.history, pledge, n, &said.what);
            let seen = |said: &&Said<_>| facts.drop_seen(&said.mark, drop, &self.reach);
            if let Some(line) = named.get(who) {
                let said = lines.iter().find(|said| said.mark.id == *line);
                let said = said.filter(right).ok_or(Stop::Wrong)?;
                if !seen(&said) {
                    return Err(Stop::Unseen(Blame::Wrong));
                }
                heard.drops.push(Drop {
                    who: *who,
                    line: *line,
                    value: said.what,
                });
                continue;
            }
            if !facts.may_strike(who, drop, &self.reach) {
                return Err(Stop::TooSoon);
            }
            for said in lines.iter().filter(right).filter(seen) {
                if self.drop_proven(&said.mark, drop) {
                    return Err(Stop::LeftOut(said.mark.id));
                }
                self.unheard.get_or_insert(said.mark.id);
            }
            heard.struck.push(*who);
        }
        Ok(())
    }
}

/// The first line for which this holds, of somebody who is not named.
fn first_missing<T>(
    rows: Option<&BTreeMap<Key, Vec<Said<T>>>>,
    named: &BTreeSet<Key>,
    holds: impl Fn(&Ref) -> bool,
) -> Option<Ref> {
    let rows = rows.into_iter().flatten();
    let mut lines = rows
        .filter(|(who, _)| !named.contains(who))
        .flat_map(|(_, lines)| lines.iter().map(|said| said.mark.id));
    lines.find(holds)
}

fn by_person(rows: &[(Key, Ref)]) -> BTreeMap<Key, BTreeSet<Ref>> {
    let mut out: BTreeMap<Key, BTreeSet<Ref>> = BTreeMap::new();
    for (who, line) in rows {
        out.entry(*who).or_default().insert(*line);
    }
    out
}

/// What a settlement brought each player, in parts of a seat of that game.
pub(crate) fn parts_of(raw: &[u8], name: &Ref, bar: u64) -> Result<BTreeMap<Key, u64>> {
    let mut out = BTreeMap::new();
    if let Settle::Paid(page) = Settle::read(&page::read(raw, name)?)? {
        for (who, _, _, units) in page.results {
            let sum = out.entry(who).or_insert(0_u64);
            *sum = sum.saturating_add(units);
        }
    }
    for units in out.values_mut() {
        *units = part_of_seat(*units, bar);
    }
    Ok(out)
}

fn opened(
    game: &mut Game,
    facts: &Facts,
    step: Step,
    n: u64,
    said: &Said<Ref>,
    world: &dyn World,
) -> bool {
    let (terms, line) = (&facts.terms, said.mark.id);
    let right = if terms.dealt() {
        Step::Deal
    } else {
        Step::Lock
    };
    let busy = !terms.dealt() && game.next_round() < game.rounds.len() as u64;
    let early = said.mark.at < window(terms, n).close;
    if step != right || busy || early || n != game.rounds.len() as u64 {
        let what = Broke::OutOfOrder;
        return game.stop(Stop::Wrong, terms.host, what, n, line);
    }
    let judged = load(said, world, First::read).and_then(|first| {
        let mut judge = Judge::new(game, facts, n, &first.basis().upto, said.mark.seq, world);
        match judge.first(&first) {
            Ok(vouched) => Ok((vouched, judge.unheard(), first)),
            Err(Stop::Need(need)) => judge.shut_out(&first).and(Err(Stop::Need(need))),
            Err(why) => Err(why),
        }
    });
    let (vouched, unheard, first) = match judged {
        Ok(judged) => judged,
        Err(why) => return game.stop(why, terms.host, Broke::WrongStart, n, line),
    };
    if let First::Lock(page) = &first {
        if terms.drawn() && page.pledges.len() < terms.most() {
            // Too few witnesses are left for a draw nobody controls.
            game.halted = true;
            return false;
        }
    }
    if let Some(other) = unheard {
        game.mark(terms.host, Broke::Unheard, n, vec![line, other]);
    }
    if let First::Deal(page) = &first {
        game.history.dealt(page);
    }
    game.history.vouched.extend(vouched);
    game.rounds.push(Round {
        n,
        first,
        first_line: line,
        settle: None,
        waiting_for: Vec::new(),
    });
    true
}

fn settled(game: &mut Game, facts: &Facts, n: u64, said: &Said<Ref>, world: &dyn World) -> bool {
    let (terms, line) = (&facts.terms, said.mark.id);
    let at = usize::try_from(n).expect("at most ten thousand rounds");
    let early = said.mark.at < window(terms, n).due;
    if early || n != game.next_round() || at >= game.rounds.len() {
        let what = Broke::OutOfOrder;
        return game.stop(Stop::Wrong, terms.host, what, n, line);
    }
    let round = &game.rounds[at];
    let judged = load(said, world, Settle::read).and_then(|settle| {
        let mut judge = Judge::new(game, facts, n, settle.upto(), said.mark.seq, world);
        match judge.settle(round, &settle) {
            Ok(Ok(())) => Ok(Ok((settle, judge.unheard()))),
            Ok(Err(lacking)) => judge.belied(round, &settle).and(Ok(Err(lacking))),
            Err(Stop::Need(need)) => judge.belied(round, &settle).and(Err(Stop::Need(need))),
            Err(why) => Err(why),
        }
    });
    let (settle, unheard) = match judged {
        Ok(Ok(judged)) => judged,
        Ok(Err(lacking)) => {
            game.rounds[at].waiting_for = lacking;
            return false;
        }
        Err(why) => return game.stop(why, terms.host, Broke::WrongSettlement, n, line),
    };
    for (who, amount) in settle.paid() {
        *game.owed.entry(*who).or_insert(0) += amount;
    }
    if let Some(other) = unheard {
        game.mark(terms.host, Broke::Unheard, n, vec![line, other]);
    }
    if let Settle::Paid(page) = &settle {
        let deal_line = game.rounds[at].first_line;
        let reach = Reach {
            upto: page.upto.clone(),
            own: said.mark.seq,
        };
        let work = matches!(&game.rounds[at].first, First::Deal(deal) if !deal.dealt.is_empty());
        // A host that does not call its deal late, or rests its page on an old line of a witness, is marked all the same.
        let late = |reach| facts.dealt_late(&deal_line, n, reach);
        if work && (page.late || late(&reach) || late(&facts.everything())) {
            game.mark(terms.host, Broke::LateDeal, n, vec![deal_line]);
        }
    }
    if let (Settle::Scored(page), First::Lock(lock)) = (&settle, &game.rounds[at].first) {
        let lock_line = game.rounds[at].first_line;
        let pledges: BTreeMap<Key, Ref> = lock.pledges.iter().copied().collect();
        for (who, drop) in &page.drops {
            let rows = facts.drops.get(&n).and_then(|rows| rows.get(who));
            let value = rows
                .into_iter()
                .flatten()
                .find(|said| said.mark.id == *drop);
            if let Some(value) = value {
                let last = (n, value.what);
                game.history.shown.insert(pledges[who], last);
            }
        }
        let reach = Reach {
            upto: page.upto.clone(),
            own: said.mark.seq,
        };
        let late = |reach| facts.doubted(&lock_line, window(terms, n).shown, reach) == Shown::Late;
        if page.void == Some(Void::Lock) && (late(&reach) || late(&facts.everything())) {
            game.mark(terms.host, Broke::LateLock, n, vec![lock_line]);
        }
        for who in &page.struck {
            game.mark(*who, Broke::NoDraw, n, vec![line]);
        }
    }
    let next = game.rounds.len() as u64;
    let first = &game.rounds[at].first;
    game.history.settled(first, &settle, next);
    game.rounds[at].settle = Some(settle);
    true
}
