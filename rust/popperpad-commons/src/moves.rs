//! What the host, a witness or a player should publish next. Plans only: the shell signs and sends.
//!
//! Asking twice gives the same answer, so a computer that crashed simply asks again.

use crate::name::{Key, Ref};
use crate::page;
use crate::pages::Upto;
use crate::replay::{next_first, next_settle, Game, Settlements};
use crate::rounds::{window, Facts, Invited, Said, Step, Window, World};
use crate::seed::{drop_of, top, Bytes};
use popperpad_core::{object, Json};
use std::collections::BTreeSet;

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

/// What a host knows and wants beyond the game's own lines.
pub struct Desk<'a> {
    pub now: u64,
    /// The number of the last line in the host's own feed.
    pub own_seq: u64,
    pub invited: &'a Invited,
    pub settlements: &'a Settlements,
    /// Seconds to wait for a witness who has written nothing since a deadline.
    pub patience: u64,
}

/// At most one page. Publish it, then ask again.
#[must_use]
pub fn host_move(facts: &Facts, game: &Game, desk: &Desk<'_>, world: &dyn World) -> Option<Move> {
    let terms = &facts.terms;
    if game.halted || !game.needs.is_empty() {
        return None;
    }
    let mut upto: Upto = facts.everything();
    upto.insert(terms.host, desk.own_seq);
    if let Some(round) = game.rounds.iter().find(|round| round.settle.is_none()) {
        let due = window(terms, round.n).due;
        if desk.now >= due && all_in(facts, due, desk.now, desk.patience, &game.history.struck) {
            let settle = next_settle(facts, game, round, &upto, world)?;
            if !settle.missing().is_empty() && desk.now < due + desk.patience {
                // An answer is announced, but its bytes are still on the way.
                return None;
            }
            return publish("settle", terms.id, round.n, &settle.json());
        }
        if !terms.dealt() {
            return None;
        }
    }
    let n = game.rounds.len() as u64;
    if n >= terms.clock.rounds {
        return None;
    }
    let close = window(terms, n).close;
    let patience = desk.patience.min(terms.clock.ask);
    if desk.now < close || !all_in(facts, close, desk.now, patience, &game.history.struck) {
        return None;
    }
    let first = next_first(facts, game, &upto, desk.invited, desk.settlements, world)?;
    publish(
        if terms.dealt() { "deal" } else { "lock" },
        terms.id,
        n,
        &first.json(),
    )
}

/// Every witness has written something since the deadline, or has been silent for too long.
fn all_in(facts: &Facts, deadline: u64, now: u64, patience: u64, struck: &BTreeSet<Key>) -> bool {
    let heard = |who: &Key| {
        struck.contains(who) || facts.heads.get(who).is_some_and(|(_, at)| *at >= deadline)
    };
    now >= deadline + patience || facts.terms.witnesses.iter().all(heard)
}

fn publish(kind: &'static str, game: Ref, n: u64, value: &Json) -> Option<Move> {
    let (name, raw) = page::write(value).ok()?;
    Some(Move {
        kind,
        body: object! {"game" => game, "round" => n, "page" => name},
        page: Some(raw),
    })
}

/// The most lines one stamp names: well under the size of a line.
const MOST_SEEN: usize = 100;

/// Stamp what just arrived for a round that is still open. Late lines get no stamp from an honest stamper.
#[must_use]
pub fn stamps(facts: &Facts, me: Key, now: u64) -> Vec<Move> {
    if !facts.terms.stampers().contains(&me) {
        return Vec::new();
    }
    let mut fresh: Vec<Ref> = Vec::new();
    let mut take = |n: u64, line: Ref, until: fn(Window) -> u64| {
        let known = facts
            .stamps
            .get(&line)
            .is_some_and(|seen| seen.iter().any(|mark| mark.by == me));
        if !known && now < until(window(&facts.terms, n)) {
            fresh.push(line);
        }
    };
    fn all<K, T>(table: &crate::rounds::Table<K, T>) -> impl Iterator<Item = (u64, Ref)> + '_ {
        let line = |said: &Said<T>| said.mark.id;
        table
            .iter()
            .flat_map(move |(n, rows)| rows.values().map(move |said| (*n, line(said))))
    }
    all(&facts.asks).for_each(|(n, line)| take(n, line, |span| span.close));
    all(&facts.seals).for_each(|(n, line)| take(n, line, |span| span.close));
    all(&facts.drops).for_each(|(n, line)| take(n, line, |span| span.drop));
    all(&facts.results).for_each(|(n, line)| take(n, line, |span| span.due));
    all(&facts.opened).for_each(|(n, line)| take(n, line, |span| span.due));
    for ((step, n), said) in &facts.host {
        if *step == Step::Lock {
            take(*n, said.mark.id, |span| span.drop);
        }
    }
    fresh.sort_unstable();
    fresh
        .chunks(MOST_SEEN)
        .map(|seen| Move::plain("stamp", object! {"seen" => seen.to_vec()}))
        .collect()
}

/// Pledge the end of a chain before a drawn game opens.
#[must_use]
pub fn pledge(facts: &Facts, me: Key, secret: &Bytes, now: u64) -> Option<Move> {
    let terms = &facts.terms;
    let mine = terms.drawn() && terms.stampers().contains(&me) && !facts.pledges.contains_key(&me);
    (mine && now < terms.clock.opens).then(|| {
        let end = hex::encode(top(secret, terms.clock.rounds));
        Move::plain("pledge", object! {"game" => terms.id, "top" => end})
    })
}

/// Reveal the next draw once the round is locked, and never before.
#[must_use]
pub fn drops(facts: &Facts, me: Key, secret: &Bytes, now: u64) -> Vec<Move> {
    let (terms, rounds) = (&facts.terms, facts.terms.clock.rounds);
    if facts
        .pledges
        .get(&me)
        .is_none_or(|said| said.what != top(secret, rounds))
    {
        return Vec::new();
    }
    let locked = facts
        .host
        .keys()
        .filter(|(step, _)| *step == Step::Lock)
        .map(|(_, n)| *n);
    locked
        .filter(|n| now < window(terms, *n).drop)
        .filter(|n| {
            facts
                .drops
                .get(n)
                .is_none_or(|rows| !rows.contains_key(&me))
        })
        .map(|n| {
            let value = hex::encode(drop_of(secret, rounds, n));
            Move::plain(
                "drop",
                object! {"game" => terms.id, "round" => n, "value" => value},
            )
        })
        .collect()
}
