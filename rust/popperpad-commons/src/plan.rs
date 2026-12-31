//! What a player should do now: ask for work, do it, and open sealed answers only when that is safe.

use crate::facts::{round_at, window, Facts, Shown, MAX_ASK};
use crate::moves::{Move, MOST_TRIES};
use crate::name::{Key, Ref};
use crate::pages::First;
use crate::replay::Game;
use crate::rounds::commitment;
use crate::seed::Bytes;
use popperpad_core::object;

/// One shard this player was dealt and has not handed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Task {
    pub due: u64,
    pub game: Ref,
    pub round: u64,
    pub shard: u64,
}

/// Ask for the next round while its window is open.
#[must_use]
pub fn ask(facts: &Facts, game: &Game, me: Key, shards: u64, now: u64) -> Option<Move> {
    let terms = &facts.terms;
    if !terms.dealt() || shards == 0 || game.halted || game.finished(terms) {
        return None;
    }
    let next = round_at(terms, now).map_or(0, |n| n + 1);
    let open = |n: &u64| {
        let span = window(terms, *n);
        span.asks_from <= now
            && now < span.close
            && facts.asks.get(n).is_none_or(|rows| !rows.contains_key(&me))
    };
    let n = (next < terms.clock.rounds).then_some(next).filter(open)?;
    Some(Move::plain(
        "ask",
        object! {"game" => terms.id, "round" => n, "units" => shards.min(MAX_ASK)},
    ))
}

/// Dealt to me and still wanted, soonest first. A host that broke a rule gets no more work from us.
#[must_use]
pub fn work(facts: &Facts, game: &Game, me: Key, now: u64) -> Vec<Task> {
    let mut out = Vec::new();
    if game.halted {
        return out;
    }
    for round in game.rounds.iter().filter(|round| round.settle.is_none()) {
        let (First::Deal(page), due) = (&round.first, window(&facts.terms, round.n).due) else {
            continue;
        };
        if now >= due {
            continue;
        }
        let done = |shard: &u64| {
            facts
                .results
                .get(&round.n)
                .is_some_and(|rows| rows.contains_key(&(me, *shard)))
        };
        let mine = page
            .dealt
            .iter()
            .filter(|(who, _)| *who == me)
            .flat_map(|(_, shards)| shards);
        let left = mine.filter(|shard| !done(shard));
        out.extend(left.map(|shard| Task {
            due,
            game: facts.terms.id,
            round: round.n,
            shard: *shard,
        }));
    }
    out.sort_unstable();
    out
}

/// The round a new sealed answer can still enter. Somebody who sealed already can do it again with a better answer: the
/// host locks the latest that arrived in time. A repeated round takes no new entries, so whoever is in it stays in with
/// the seal of the lock.
#[must_use]
pub fn sealing(facts: &Facts, game: &Game, me: Key, now: u64) -> Option<u64> {
    let over = game.halted || game.finished(&facts.terms);
    if facts.terms.dealt() || over || !game.history.carried.is_empty() {
        return None;
    }
    let n = round_at(&facts.terms, now)?;
    let mine = facts.seals.get(&n).and_then(|rows| rows.get(&me));
    let tries = mine.map_or(0, Vec::len);
    (now < window(&facts.terms, n).close && tries < MOST_TRIES).then_some(n)
}

/// Seal an answer for a round. Keep the answer and the salt: without them the seal cannot be opened.
#[must_use]
pub fn seal(facts: &Facts, me: Key, n: u64, answer: &Ref, salt: &Bytes) -> Move {
    let commit = commitment(&facts.terms.id, n, &me, answer, salt);
    Move::plain(
        "seal",
        object! {"game" => facts.terms.id, "round" => n, "commit" => commit},
    )
}

/// Open my answer once that is safe: whichever of my seals the lock names.
///
/// `kept` finds the (answer, salt) behind one of my seals. Three things have to be certain before an answer is shown.
/// Most witnesses have stamped the lock in time, so the host cannot change it any more. The time for draws is over. And
/// in a game with a draw, enough witnesses dropped a value and enough others confirmed each of them, so nobody can take
/// the draw back after reading the answer. Otherwise the answer stays sealed and goes into the repeat of the round.
#[must_use]
pub fn opening(
    facts: &Facts,
    game: &Game,
    me: Key,
    now: u64,
    kept: impl Fn(&Ref) -> Option<(Ref, Bytes)>,
) -> Option<Move> {
    let current = game
        .rounds
        .last()
        .filter(|round| !game.halted && round.settle.is_none())?;
    let (First::Lock(page), n) = (&current.first, current.n) else {
        return None;
    };
    let (span, everything) = (window(&facts.terms, n), facts.everything());
    let (_, mine) = page.seals.iter().find(|(who, _)| *who == me)?;
    // An answer that came too late in an earlier try of this round has to be opened again.
    let mut before = facts.openings(n, facts.sealed.get(mine)?);
    let open =
        before.any(|(said, due)| due == span.due || facts.arrived(&said.mark.id, due, &everything));
    let safe = facts.shown(&current.first_line, span.shown, &everything) == Shown::InTime
        && (!facts.terms.drawn() || facts.draw_safe(&game.history, n, &page.pledges));
    if open || !safe || now < span.drop || now >= span.due {
        return None;
    }
    let (answer, salt) = kept(mine)?;
    let body = object! {
        "game" => facts.terms.id, "round" => n, "seal" => *mine, "answer" => answer, "salt" => hex::encode(salt),
    };
    Some(Move::plain("open", body))
}
