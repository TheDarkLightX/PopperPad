//! What a witness or a player should publish next. Plans only: the shell signs and sends.
//!
//! Asking twice gives the same answer, so a computer that crashed simply asks again.

use crate::facts::{round_at, window, Facts, Said, Shown, Upto, World};
pub use crate::host::{host_move, invitations, Desk};
use crate::name::{Key, Ref};
use crate::pages::First;
use crate::replay::Game;
use crate::rounds::{fits, queue, Seating};
use crate::seats::{LOBBY, MOST_ON_SEAT};
use crate::seed::{drop_of, top, Bytes};
use popperpad_core::{object, Json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Move {
    pub kind: &'static str,
    pub body: Json,
    /// Bytes the line names. Keep them before publishing it.
    pub page: Option<Vec<u8>>,
}

impl Move {
    #[must_use]
    pub const fn plain(kind: &'static str, body: Json) -> Self {
        Self {
            kind,
            body,
            page: None,
        }
    }
}

// --- stamps --------------------------------------------------------------------------------------------------------

/// The most lines one stamp names: 74 bytes each, so they fill a line.
const MOST_SEEN: usize = 200;
/// Requests or sealed answers of one player in one round that a stamper confirms. That is enough to change one's mind
/// all evening, and too few to fill anybody's feed.
pub const MOST_TRIES: usize = 8;
/// Newcomers' lines that a stamper confirms in one round: four times as many people as get in.
const MOST_NEW_LINES: usize = 1_024;

/// Confirm what just arrived for a round that is still open.
///
/// A stamp on an answer says that the stamper has the line and the answer itself. So whoever sees it knows where both
/// can be had. Late lines get no stamp, and neither do lines that no page could ever name.
#[must_use]
pub fn stamps(facts: &Facts, game: &Game, me: Key, now: u64, world: &dyn World) -> Vec<Move> {
    if !facts.terms.stampers().contains(&me) || game.halted {
        return Vec::new();
    }
    let mut fresh = answers(facts, game, now, world);
    fresh.extend(draws(facts, game, me, now));
    fresh.retain(|line| !stamped_by(facts, line, me));
    fresh.extend(entries(facts, game, me, now));
    fresh.sort_unstable();
    let stamp = |seen: &[Ref]| object! {"game" => facts.terms.id, "seen" => seen.to_vec()};
    let chunks = fresh.chunks(MOST_SEEN);
    chunks
        .map(|seen| Move::plain("stamp", stamp(seen)))
        .collect()
}

fn stamped_by(facts: &Facts, line: &Ref, me: Key) -> bool {
    let stamps = facts.stamps.get(line);
    stamps.is_some_and(|stamps| stamps.iter().any(|mark| mark.by == me))
}

/// Results for shards their author was dealt, and answers that open a seal of the lock. The first few of each place.
fn answers(facts: &Facts, game: &Game, now: u64, world: &dyn World) -> Vec<Ref> {
    let mut out = Vec::new();
    for round in game.rounds.iter().filter(|round| round.settle.is_none()) {
        let n = round.n;
        if now >= window(&facts.terms, n).due {
            continue;
        }
        match &round.first {
            First::Deal(page) => {
                let rows = facts.results.get(&n);
                let places = page.dealt.iter();
                for place in places.flat_map(|(who, own)| own.iter().map(|shard| (*who, *shard))) {
                    let lines = rows.and_then(|rows| rows.get(&place));
                    let lines = lines.into_iter().flatten().take(MOST_TRIES);
                    let here = lines.filter(|said| world.blob(&said.what).is_some());
                    out.extend(here.map(|said| said.mark.id));
                }
            }
            // A stamp on an opened answer also says that most witnesses had seen the lock in time. Otherwise somebody
            // could open too early, and an honest host who calls the round off would look like one who read the answer.
            First::Lock(_)
                if !facts.seen_by_most(&round.first_line, window(&facts.terms, n).shown) => {}
            First::Lock(page) => {
                let rows = facts.opened.get(&n);
                for place in &page.seals {
                    let lines = rows.and_then(|rows| rows.get(place));
                    let lines = lines.into_iter().flatten().take(MOST_TRIES);
                    let here = lines.filter(|said| world.blob(&said.what.answer).is_some());
                    out.extend(here.map(|said| said.mark.id));
                }
            }
        }
    }
    out
}

/// The first page of the current round, so that everybody knows since when it could be seen, and the values that other
/// witnesses dropped for a lock.
fn draws(facts: &Facts, game: &Game, me: Key, now: u64) -> Vec<Ref> {
    let mut out = Vec::new();
    if facts.terms.dealt() {
        let last = game.rounds.last();
        let last = last.filter(|round| now < window(&facts.terms, round.n).shown);
        out.extend(last.map(|round| round.first_line));
        return out;
    }
    let current = game.rounds.last().filter(|round| round.settle.is_none());
    let Some((round, First::Lock(page))) = current.map(|round| (round, &round.first)) else {
        return out;
    };
    let span = window(&facts.terms, round.n);
    if now < span.shown {
        out.push(round.first_line);
    }
    let rows = facts.drops.get(&round.n).filter(|_| now < span.drop);
    for (who, pledge) in page.pledges.iter().filter(|(who, _)| *who != me) {
        let lines = rows.and_then(|rows| rows.get(who));
        let Some((lines, pledge)) = lines.zip(facts.pledge(who, pledge)) else {
            continue;
        };
        let right = |said: &&Said<Bytes>| fits(&game.history, pledge, round.n, &said.what);
        out.extend(lines.iter().find(right).map(|said| said.mark.id));
    }
    out
}

/// Requests and sealed answers for the round that takes them now. Everybody with a seat is heard. A crowd of new keys
/// can fill no more than its own share.
fn entries(facts: &Facts, game: &Game, me: Key, now: u64) -> Vec<Ref> {
    let terms = &facts.terms;
    let started = round_at(terms, now);
    if game.finished(terms) {
        return Vec::new();
    }
    if terms.dealt() {
        let n = started.map_or(0, |n| n + 1);
        let open = n < terms.clock.rounds && now >= window(terms, n).asks_from;
        let rows = facts
            .asks
            .get(&n)
            .filter(|_| open && now < window(terms, n).close);
        return rows.map_or_else(Vec::new, |rows| worth_it(facts, game, n, rows, me));
    }
    let open = started.filter(|n| now < window(terms, *n).close);
    let Some(n) = open.filter(|_| game.history.carried.is_empty()) else {
        return Vec::new();
    };
    let rows = facts.seals.get(&n);
    rows.map_or_else(Vec::new, |rows| worth_it(facts, game, n, rows, me))
}

fn worth_it<T>(
    facts: &Facts,
    game: &Game,
    n: u64,
    rows: &BTreeMap<Key, Vec<Said<T>>>,
    me: Key,
) -> Vec<Ref> {
    let seats = known_seats(facts, game, n, rows.keys());
    let mine = |who: &Key| -> usize {
        let lines = rows[who].iter();
        lines
            .filter(|said| stamped_by(facts, &said.mark.id, me))
            .count()
    };
    let mut out = Vec::new();
    let mut take = |who: &Key, most: usize| -> usize {
        let left = MOST_TRIES.saturating_sub(mine(who)).min(most);
        let fresh = rows[who].iter().map(|said| said.mark.id);
        let before = out.len();
        out.extend(fresh.filter(|line| !stamped_by(facts, line, me)).take(left));
        out.len() - before
    };
    // Whoever was confirmed before keeps their place on a seat, so one seat never gets more than its share.
    let mut on_seat: BTreeMap<&str, usize> = BTreeMap::new();
    let seated: BTreeMap<Key, String> = seats
        .iter()
        .filter(|(_, seat)| *seat != LOBBY)
        .map(|(who, seat)| (*who, seat.clone()))
        .collect();
    for (who, seat) in seated.iter().filter(|(who, _)| mine(who) > 0) {
        *on_seat.entry(seat).or_insert(0) += 1;
        take(who, MOST_TRIES);
    }
    // Which keys of a crowded seat a witness confirms is its own choice, and the host can only let in those.
    for who in queue(&facts.terms, n, &game.history, &seated, &Upto::new()) {
        let keys = on_seat.entry(&seated[&who]).or_insert(0);
        if mine(&who) == 0 && *keys < MOST_ON_SEAT {
            *keys += 1;
            take(&who, MOST_TRIES);
        }
    }
    let newcomers = || seats.iter().filter(|(_, seat)| *seat == LOBBY);
    // One line for everybody comes before a second one for anybody, so that a few keys cannot use up all there is.
    let known = newcomers().filter(|(who, _)| mine(who) > 0).count();
    let more: usize = newcomers()
        .map(|(who, _)| mine(who).saturating_sub(1))
        .sum();
    let mut first = MOST_NEW_LINES.saturating_sub(known);
    let mut more = MOST_NEW_LINES.saturating_sub(more);
    let (mut firsts, mut others) = (Vec::new(), Vec::new());
    for (who, _) in newcomers() {
        let had = mine(who);
        let fresh = rows[who].iter().map(|said| said.mark.id);
        let mut fresh = fresh
            .filter(|line| !stamped_by(facts, line, me))
            .take(MOST_TRIES.saturating_sub(had));
        if had == 0 {
            if first == 0 {
                continue;
            }
            let before = firsts.len();
            firsts.extend(fresh.next());
            first -= firsts.len() - before;
        }
        let before = others.len();
        others.extend(fresh.take(more));
        more -= others.len() - before;
    }
    out.extend(firsts);
    out.extend(others);
    out
}

/// Who has a seat as far as a stamper can tell: by work here, by work elsewhere that a page of this game counted, or
/// as a guest of somebody like that.
#[must_use]
pub fn known_seats<'a>(
    facts: &Facts,
    game: &Game,
    n: u64,
    people: impl Iterator<Item = &'a Key>,
) -> BTreeMap<Key, String> {
    let mut own = Seating::new(
        &facts.terms,
        &game.history,
        n,
        BTreeMap::new(),
        &BTreeMap::new(),
    )
    .own;
    let awake = |who: &&Key| !game.history.rests(who, n);
    own.extend(game.history.vouched.iter().filter(awake));
    let host = |who: &Key| -> Option<Key> {
        let first = (*who, Key([0; 32]));
        let known = facts.vouches.range(first..).map(|(pair, _)| pair);
        let known = known.take_while(|(by, _)| by == who);
        let mut friends = known.map(|(_, friend)| *friend);
        friends.find(|friend| own.contains(friend) && facts.invited(*who, *friend))
    };
    let seat = |who: &Key| {
        let holder = if own.contains(who) {
            Some(*who)
        } else {
            host(who)
        };
        (
            *who,
            holder.map_or_else(|| LOBBY.to_owned(), |key| key.to_string()),
        )
    };
    people.map(seat).collect()
}

/// A witness writes something after each deadline that a host is waiting for, so that everybody knows nothing from
/// before it is still to come.
#[must_use]
pub fn check_in(facts: &Facts, game: &Game, me: Key, now: u64) -> Option<Move> {
    let terms = &facts.terms;
    if !terms.witnesses.contains(&me) || game.halted {
        return None;
    }
    let mine = facts.heads.get(&me).map_or(0, |mark| mark.at);
    let open = game.rounds.iter().filter(|round| round.settle.is_none());
    let due = open.map(|round| window(terms, round.n).due);
    let next = game.rounds.len() as u64;
    let more = next < terms.clock.rounds && !game.finished(terms);
    let close = more.then(|| window(terms, next).close);
    let passed = due.chain(close).filter(|at| *at <= now).max()?;
    let nothing = object! {"game" => terms.id, "seen" => Vec::<Ref>::new()};
    (mine < passed).then(|| Move::plain("stamp", nothing))
}

// --- draws ---------------------------------------------------------------------------------------------------------

/// A witness pledges the end of a chain before a drawn game opens.
#[must_use]
pub fn pledge(facts: &Facts, me: Key, secret: &Bytes, now: u64) -> Option<Move> {
    let terms = &facts.terms;
    let mine = terms.drawn() && terms.witnesses.contains(&me) && !facts.pledges.contains_key(&me);
    (mine && now < terms.clock.opens).then(|| {
        let end = hex::encode(top(secret, terms.clock.rounds));
        Move::plain("pledge", object! {"game" => terms.id, "top" => end})
    })
}

/// Show the next value once the round is locked, and never before.
///
/// A lock that most witnesses can no longer have seen in time is not worth a value. But one that is still unclear is:
/// a dishonest witness could show an old stamp later, and then this witness would seem to have kept its value back.
#[must_use]
pub fn drops(facts: &Facts, game: &Game, me: Key, secret: &Bytes, now: u64) -> Option<Move> {
    let (terms, rounds) = (&facts.terms, facts.terms.clock.rounds);
    let current = game.rounds.last().filter(|round| round.settle.is_none())?;
    let First::Lock(page) = &current.first else {
        return None;
    };
    let (n, span) = (current.n, window(terms, current.n));
    let (_, pledge) = page.pledges.iter().find(|(who, _)| *who == me)?;
    let shown = facts.shown(&current.first_line, span.shown, &facts.everything());
    let said = facts
        .drops
        .get(&n)
        .is_some_and(|rows| rows.contains_key(&me));
    let mine = facts.pledge(&me, pledge)?.what == top(secret, rounds);
    (mine && !said && now < span.drop && shown != Shown::Late).then(|| {
        let value = hex::encode(drop_of(secret, rounds, n));
        Move::plain(
            "drop",
            object! {"game" => terms.id, "round" => n, "value" => value},
        )
    })
}
