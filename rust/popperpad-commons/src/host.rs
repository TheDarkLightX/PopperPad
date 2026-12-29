//! What a host publishes next, so that every reader comes to the same page and nobody can blame it.

use crate::facts::{window, Facts, Opened, Reach, Said, Seal, Shown, World};
use crate::moves::Move;
use crate::name::{Key, Ref};
use crate::page;
use crate::pages::{Basis, Bond, Deal, First, Lock, Paid, Scored, Settle};
use crate::replay::{parts_of, Game, Round, Settlements};
use crate::rounds::{
    admitted, deal_page, fits, paid_page, part_of_seat, queue, scored_page, At, Counted, Drop,
    Elsewhere, Heard, History, Invited, Seating, SEAT,
};
use crate::seats::{MOST_SEATED, MOST_STEPS};
use popperpad_core::{object, Json};
use std::collections::{BTreeMap, BTreeSet};

/// Settlements named for one person, the best ones first and no more than a seat takes. A small computer that does one
/// patch a round has a seat after a few dozen.
pub const MOST_PROOFS: usize = 32;
/// And settlements shown for everybody together. A page has room for them beside a full house.
pub(crate) const MOST_SHOWN: usize = 1_024;

/// What a host knows and wants beyond the game's own lines.
pub struct Desk<'a> {
    pub now: u64,
    pub invited: &'a Invited,
    pub settlements: &'a Settlements,
    /// Seconds to wait for witnesses before work is dealt without them, and for bytes that were announced.
    pub patience: u64,
}

/// At most one page. Publish it, then ask again.
#[must_use]
pub fn host_move(facts: &Facts, game: &Game, desk: &Desk<'_>, world: &dyn World) -> Option<Move> {
    let terms = &facts.terms;
    if game.halted || !game.needs.is_empty() {
        return None;
    }
    let reach = facts.everything();
    if let Some(round) = game.rounds.iter().find(|round| round.settle.is_none()) {
        let due = window(terms, round.n).due;
        if desk.now >= due && facts.quorum(due, &reach) && !lacks(facts, due, &reach) {
            let settle = settlement(facts, game, round, &reach, world);
            // If an answer is announced, its bytes may still be on the way. New work does not wait for them.
            let over = desk.now >= due.saturating_add(desk.patience);
            if let Some(settle) = settle.filter(|settle| over || settle.missing().is_empty()) {
                return publish("settle", terms.id, round.n, &settle.json());
            }
        }
        if !terms.dealt() {
            return None;
        }
    }
    let n = game.rounds.len() as u64;
    if n >= terms.clock.rounds || game.finished(terms) {
        return None;
    }
    let close = window(terms, n).close;
    let sure = facts.quorum(close, &reach) && !lacks(facts, close, &reach);
    // Sealed answers wait for most witnesses. Work is dealt soon even if they are asleep, because time to do it runs.
    // But a line that enough of them name can be had, and nobody would believe that it could not.
    let mut lacking = facts.lacking.iter();
    let proven = lacking.any(|line| facts.known_to_host(line, close, &reach));
    let waited = desk.now >= close.saturating_add(desk.patience.min(terms.clock.ask));
    if desk.now < close || !(sure || (terms.dealt() && waited && !proven)) {
        return None;
    }
    let first = first_page(facts, &game.history, n, desk, &reach, world);
    let kind = if terms.dealt() { "deal" } else { "lock" };
    publish(kind, terms.id, n, &first.json())
}

/// Whether a stamp names a line that is not here and that enough witnesses may turn out to have had in time.
fn lacks(facts: &Facts, before: u64, reach: &Reach) -> bool {
    let mut lacking = facts.lacking.iter();
    lacking.any(|line| facts.may_be_wanted(line, before, reach))
}

fn publish(kind: &'static str, game: Ref, n: u64, value: &Json) -> Option<Move> {
    let (name, raw) = page::write(value).ok()?;
    Some(Move {
        kind,
        body: object! {"game" => game, "round" => n, "page" => name},
        page: Some(raw),
    })
}

/// Who brought whom, among the people of one game. A guest who knows several people sits with one who has a seat, and
/// of those with the one who has the fewest guests.
#[must_use]
pub fn invitations(facts: &Facts, history: &History) -> Invited {
    let (nobody, nothing) = (Invited::new(), Elsewhere::new());
    // Who may have brought somebody does not depend on whose seat rests right now.
    let own = Seating::new(&facts.terms, history, u64::MAX, nobody, &nothing).own;
    let mut guests: BTreeMap<Key, usize> = own.iter().map(|who| (*who, 0)).collect();
    let mut known: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
    let pairs = facts.vouches.keys();
    for (by, guest) in pairs.filter(|(by, guest)| facts.invited(*guest, *by)) {
        known.entry(*guest).or_default().push(*by);
    }
    let mut out = Invited::new();
    for (guest, people) in known {
        let seated = people.iter().filter(|who| guests.contains_key(who));
        let by = seated.min_by_key(|who| guests[who]).unwrap_or(&people[0]);
        if let Some(count) = guests.get_mut(by).filter(|_| !own.contains(&guest)) {
            *count += 1;
        }
        out.insert(guest, *by);
    }
    out
}

// --- deals and locks -----------------------------------------------------------------------------------------------

/// The latest line of each person that arrived in time, so people can change their minds until the close.
fn latest<T: Copy>(
    facts: &Facts,
    rows: Option<&BTreeMap<Key, Vec<Said<T>>>>,
    close: u64,
    reach: &Reach,
) -> BTreeMap<Key, Said<T>> {
    let mut out = BTreeMap::new();
    for (who, lines) in rows.into_iter().flatten() {
        let mut lines = lines.iter().rev();
        if let Some(said) = lines.find(|said| facts.arrived(&said.mark.id, close, reach)) {
            out.insert(*who, *said);
        }
    }
    out
}

fn first_page(
    facts: &Facts,
    history: &History,
    n: u64,
    desk: &Desk<'_>,
    reach: &Reach,
    world: &dyn World,
) -> First {
    let (terms, close) = (&facts.terms, window(&facts.terms, n).close);
    if terms.dealt() {
        let asks = latest(facts, facts.asks.get(&n), close, reach);
        let (basis, seating) = seats(facts, history, n, asks.keys(), desk, reach, world);
        let people = seating.seats(asks.keys().copied());
        let room = admitted(terms, n, history, &people, &reach.upto);
        let row = |(who, said): (Key, Said<u64>)| (who, (said.what, said.mark.id));
        let asks = asks.into_iter().filter(|(who, _)| room.contains(who));
        return First::Deal(Deal {
            basis,
            ..deal_page(terms, n, &asks.map(row).collect(), history, &seating)
        });
    }
    let mut seals: BTreeMap<Key, Ref> = history.carried.iter().copied().collect();
    let fresh = seals.is_empty();
    if fresh {
        let lines = latest(facts, facts.seals.get(&n), close, reach);
        let row = |(who, said): (Key, Said<_>)| (who, said.mark.id);
        seals = lines.into_iter().map(row).collect();
    }
    let (basis, seating) = seats(facts, history, n, seals.keys(), desk, reach, world);
    if fresh {
        let people = seating.seats(seals.keys().copied());
        let room = admitted(terms, n, history, &people, &reach.upto);
        seals.retain(|who, _| room.contains(who));
    }
    let pledges = facts.pledges.iter();
    let pledges = pledges.filter(|(who, _)| !history.struck.contains(who));
    First::Lock(Lock {
        game: terms.id,
        round: n,
        seals: seals.into_iter().collect(),
        pledges: pledges
            .filter_map(|(who, lines)| Some((*who, lines.first()?.mark.id)))
            .collect(),
        basis,
    })
}

/// The invitations and the outside work that a page names, and who sits where because of them.
///
/// There is room for one step to a seat per person on average. Whoever does not fit in is a newcomer in this round.
fn seats<'a>(
    facts: &Facts,
    history: &History,
    n: u64,
    people: impl Iterator<Item = &'a Key>,
    desk: &Desk<'_>,
    reach: &Reach,
    world: &dyn World,
) -> (Basis, Seating) {
    let terms = &facts.terms;
    let people: BTreeSet<Key> = people.copied().collect();
    let mut proofs = Proofs::new(facts, history, n, desk, world);
    let mut ways: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
    for who in &people {
        if let Some(way) = proofs.way(*who) {
            ways.insert(*who, way);
        }
    }
    let seat = |way: &Vec<Key>| way.last().map(ToString::to_string).unwrap_or_default();
    let seated = ways.iter().map(|(who, way)| (*who, seat(way))).collect();
    let (mut invites, mut elsewhere) = (Invited::new(), BTreeMap::<Key, Vec<Ref>>::new());
    let mut shown = 0;
    let line = queue(terms, n, history, &seated, &reach.upto);
    for who in line.iter().take(MOST_SEATED) {
        let way = &ways[who];
        let steps = way.windows(2).map(|step| (step[0], step[1]));
        let new = steps.filter(|(guest, _)| !invites.contains_key(guest));
        let new: Vec<(Key, Key)> = new.collect();
        if invites.len() + new.len() > MOST_SEATED {
            continue;
        }
        let holder = way.last().expect("a way begins with the guest");
        if !elsewhere.contains_key(holder) {
            if let Some(lines) = proofs.lines.get(holder).cloned().flatten() {
                if shown + lines.len() > MOST_SHOWN {
                    continue;
                }
                shown += lines.len();
                elsewhere.insert(*holder, lines);
            }
        }
        invites.extend(new);
    }
    let parts = |(who, lines): (&Key, &Vec<Ref>)| (*who, proofs.parts(who, lines));
    let outside: Elsewhere = elsewhere.iter().map(parts).collect();
    let seating = Seating::new(terms, history, n, invites.clone(), &outside);
    let line = |by: Key, whom: Key| facts.vouches.get(&(by, whom)).map(|mark| mark.id);
    let bond = |(guest, by): (Key, Key)| {
        let (guests, theirs) = (line(guest, by)?, line(by, guest)?);
        Some((guest, Bond { by, guests, theirs }))
    };
    let basis = Basis {
        upto: reach.upto.clone(),
        invites: invites.into_iter().filter_map(bond).collect(),
        elsewhere: elsewhere.into_iter().collect(),
    };
    (basis, seating)
}

/// The settlements that make up a whole seat together with what was `earned` here, if a page has room for them. Everybody
/// who wants to know whether somebody has a seat asks this, so the page of a person says what the host will do.
#[must_use]
pub fn seat_from<T: Ord>(earned: u64, mut rows: Vec<(u64, T)>) -> Option<Vec<(u64, T)>> {
    rows.sort_unstable_by(|a, b| b.cmp(a));
    let (mut sum, mut out) = (earned, Vec::new());
    for row in rows.into_iter().take(MOST_PROOFS) {
        if sum >= SEAT {
            break;
        }
        sum = sum.saturating_add(row.0);
        out.push(row);
    }
    (sum >= SEAT).then_some(out)
}

/// What a host can show for people who have not earned a seat in its own game.
struct Proofs<'a> {
    facts: &'a Facts,
    history: &'a History,
    n: u64,
    desk: &'a Desk<'a>,
    world: &'a dyn World,
    /// Parts of a seat by player, of each settlement by another host.
    pages: BTreeMap<Ref, BTreeMap<Key, u64>>,
    /// The settlements that lift somebody over the bar.
    lines: BTreeMap<Key, Option<Vec<Ref>>>,
}

impl<'a> Proofs<'a> {
    fn new(
        facts: &'a Facts,
        history: &'a History,
        n: u64,
        desk: &'a Desk<'a>,
        world: &'a dyn World,
    ) -> Self {
        Self {
            facts,
            history,
            n,
            desk,
            world,
            pages: BTreeMap::new(),
            lines: BTreeMap::new(),
        }
    }

    /// From a guest to somebody with a seat, over people who know each other.
    fn way(&mut self, who: Key) -> Option<Vec<Key>> {
        let mut way = vec![who];
        for _ in 0..=MOST_STEPS {
            let last = way[way.len() - 1];
            if self.has_seat(&last) {
                return Some(way);
            }
            let by = self.desk.invited.get(&last)?;
            if !self.facts.invited(last, *by) || way.contains(by) {
                return None;
            }
            way.push(*by);
        }
        None
    }

    fn has_seat(&mut self, who: &Key) -> bool {
        let (terms, history) = (&self.facts.terms, self.history);
        let earned = part_of_seat(history.earned.get(who).copied().unwrap_or(0), terms.bar);
        let named = terms.host == *who || terms.witnesses.contains(who);
        !history.rests(who, self.n) && (named || earned >= SEAT || self.proven(who, earned))
    }

    fn proven(&mut self, who: &Key, earned: u64) -> bool {
        if !self.lines.contains_key(who) {
            let named = self.desk.settlements.get(who).cloned().unwrap_or_default();
            let mut rows: Vec<(u64, Ref)> = Vec::new();
            for line in named.into_iter().collect::<BTreeSet<_>>() {
                self.load(line);
                rows.push((self.parts(who, &[line]), line));
            }
            let mut lines = seat_from(earned, rows).map(|rows| {
                let lines = rows.into_iter().map(|(_, line)| line);
                lines.collect::<Vec<Ref>>()
            });
            if let Some(lines) = &mut lines {
                lines.sort_unstable();
            }
            self.lines.insert(*who, lines);
        }
        self.lines[who].is_some()
    }

    /// Only what every reader can look up counts.
    fn load(&mut self, line: Ref) {
        if !self.pages.contains_key(&line) {
            let page = self.facts.outside.get(&line);
            let parts =
                page.and_then(|(page, bar)| parts_of(&self.world.blob(page)?, page, *bar).ok());
            self.pages.insert(line, parts.unwrap_or_default());
        }
    }

    fn parts(&self, who: &Key, lines: &[Ref]) -> u64 {
        let of = |line: &Ref| self.pages.get(line)?.get(who).copied();
        lines
            .iter()
            .filter_map(of)
            .fold(0, |sum, units| sum.saturating_add(units))
    }
}

// --- settlements ---------------------------------------------------------------------------------------------------

/// What to do about a place whose answer is announced but not here.
enum Bytes {
    /// Enough witnesses may have it, so it can be had.
    Wait,
    /// It never came.
    Missing(Ref),
    Nothing,
}

/// The line for a place: the latest that arrived in time and whose answer is here.
fn pick<'a, T>(
    facts: &Facts,
    lines: impl DoubleEndedIterator<Item = (&'a Said<T>, u64)>,
    reach: &Reach,
    here: impl Fn(&T) -> bool,
) -> Result<&'a Said<T>, Bytes> {
    let mut out = Bytes::Nothing;
    for (said, due) in lines.rev() {
        let line = &said.mark.id;
        if !facts.arrived(line, due, reach) {
            continue;
        }
        if here(&said.what) {
            return Ok(said);
        }
        if wanted(facts, line, due, reach) {
            return Err(Bytes::Wait);
        }
        out = Bytes::Missing(*line);
    }
    Err(out)
}

/// Whether a line that arrived may prove that this host could have had it.
fn wanted(facts: &Facts, line: &Ref, due: u64, reach: &Reach) -> bool {
    facts.host_had(line, due, reach) || facts.may_be_wanted(line, due, reach)
}

fn settlement(
    facts: &Facts,
    game: &Game,
    round: &Round,
    reach: &Reach,
    world: &dyn World,
) -> Option<Settle> {
    match &round.first {
        First::Deal(deal) => paid(facts, round, deal, reach, world).map(Settle::Paid),
        First::Lock(lock) => scored(facts, game, round, lock, reach, world).map(Settle::Scored),
    }
}

fn paid(
    facts: &Facts,
    round: &Round,
    deal: &Deal,
    reach: &Reach,
    world: &dyn World,
) -> Option<Paid> {
    let n = round.n;
    let due = window(&facts.terms, n).due;
    let (mut counted, mut missing) = (Vec::new(), BTreeSet::new());
    let places = deal.dealt.iter();
    for (who, shard) in places.flat_map(|(who, shards)| shards.iter().map(|shard| (*who, *shard))) {
        let rows = facts.results.get(&n);
        let lines = rows.and_then(|rows| rows.get(&(who, shard)));
        let lines = lines.into_iter().flatten().map(|said| (said, due));
        match pick(facts, lines, reach, |answer| world.blob(answer).is_some()) {
            Ok(said) => counted.push(Counted {
                who,
                shard,
                line: said.mark.id,
                answer: said.what,
            }),
            Err(Bytes::Wait) => return None,
            Err(Bytes::Missing(line)) => {
                missing.insert(line);
            }
            Err(Bytes::Nothing) => {}
        }
    }
    let late = facts.dealt_late(&round.first_line, n, reach);
    paid_page(&facts.terms, n, &counted, missing, late, &reach.upto, world).ok()
}

fn scored(
    facts: &Facts,
    game: &Game,
    round: &Round,
    lock: &Lock,
    reach: &Reach,
    world: &dyn World,
) -> Option<Scored> {
    let (terms, history, n) = (&facts.terms, &game.history, round.n);
    let span = window(terms, n);
    // A witness who told two stories counts as asleep, except that its stamp on the lock is still a stamp. Players may
    // have opened because of it.
    let mut quoted = reach.clone();
    let stamps = facts.stamps.get(&round.first_line).into_iter().flatten();
    for stamp in stamps.filter(|stamp| stamp.at < span.shown && facts.split.contains(&stamp.by)) {
        if stamp.by != terms.host {
            quoted.upto.insert(stamp.by, (stamp.seq, stamp.id));
        }
    }
    let shown = facts.shown(&round.first_line, span.shown, &quoted);
    let mut heard = Heard {
        unlocked: shown != Shown::InTime,
        ..Heard::default()
    };
    if !heard.unlocked && terms.drawn() {
        for (who, pledge) in &lock.pledges {
            let pledge = facts.pledge(who, pledge)?;
            let lines = facts.drops.get(&n).and_then(|rows| rows.get(who));
            let counts = |said: &&Said<_>| {
                facts.drop_seen(&said.mark, span.drop, reach)
                    && fits(history, pledge, n, &said.what)
            };
            match lines.into_iter().flatten().find(counts) {
                Some(said) => heard.drops.push(Drop {
                    who: *who,
                    line: said.mark.id,
                    value: said.what,
                }),
                None if facts.may_strike(who, span.drop, reach) => heard.struck.push(*who),
                None => return None,
            }
        }
    }
    let void = !heard.unlocked && terms.drawn() && heard.drops.len() < terms.few();
    let seals = lock
        .seals
        .iter()
        .filter_map(|(_, seal)| facts.sealed.get(seal));
    for seal in seals.filter(|_| !void) {
        let lines: Vec<_> = facts.openings(n, seal).collect();
        if shown == Shown::Late {
            // Honest witnesses confirm an answer only if they know that the lock was in time. Then that can be shown.
            let mut lines = lines.iter();
            let arrived = |line: &Ref, due| facts.arrived(line, due, reach);
            if lines.any(|(said, due)| {
                arrived(&said.mark.id, *due) && wanted(facts, &said.mark.id, *due, reach)
            }) {
                return None;
            }
            continue;
        }
        let here = |opened: &Opened| world.blob(&opened.answer).is_some();
        match pick(facts, lines.into_iter(), reach, here) {
            // Somebody has opened an answer under a lock that is not clear yet. That has to be cleared up first.
            _ if shown == Shown::Unclear && opened(facts, n, seal, reach) => return None,
            Ok(said) => heard.opened.push((*seal, *said)),
            Err(Bytes::Wait) => return None,
            Err(Bytes::Missing(line)) => {
                heard.missing.insert(line);
            }
            Err(Bytes::Nothing) => {}
        }
    }
    let seating = seating(facts, history, n, &lock.basis, world)?;
    let at = At {
        n,
        lock: round.first_line,
        record: history.record,
        seating: &seating,
    };
    scored_page(terms, at, heard, &quoted.upto, world).ok()
}

/// Whether an answer was opened that everybody may still turn out to be entitled to. Readers go by the same rule.
fn opened(facts: &Facts, n: u64, seal: &Said<Seal>, reach: &Reach) -> bool {
    let mut lines = facts.openings(n, seal);
    lines.any(|(said, due)| {
        let line = &said.mark.id;
        facts.arrived(line, due, reach) && wanted(facts, line, due, reach)
    })
}

/// Who sat where when the host published the lock.
fn seating(
    facts: &Facts,
    history: &History,
    n: u64,
    basis: &Basis,
    world: &dyn World,
) -> Option<Seating> {
    let mut elsewhere = Elsewhere::new();
    for (who, lines) in &basis.elsewhere {
        for line in lines {
            let (page, bar) = facts.outside.get(line)?;
            let parts = parts_of(&world.blob(page)?, page, *bar).ok()?;
            let sum = elsewhere.entry(*who).or_insert(0_u64);
            *sum = sum.saturating_add(parts.get(who).copied().unwrap_or(0));
        }
    }
    let bonds = basis.invites.iter();
    let invited = bonds.map(|(guest, bond)| (*guest, bond.by)).collect();
    Some(Seating::new(&facts.terms, history, n, invited, &elsewhere))
}
