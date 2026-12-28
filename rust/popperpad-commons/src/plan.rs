//! What a player should do now: ask for work, do it, and open sealed answers only when that is safe.

use crate::moves::Move;
use crate::name::{Key, Ref};
use crate::pages::First;
use crate::replay::Game;
use crate::rounds::{commitment, lock_shown, round_at, window, Facts, MAX_ASK};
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

/// Ask for the next round while its window is open. The first ask of a round is the one that counts.
#[must_use]
pub fn ask(facts: &Facts, me: Key, shards: u64, now: u64) -> Option<Move> {
    let terms = &facts.terms;
    if !terms.dealt() || shards == 0 {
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

/// The round a new sealed answer can still enter. A repeated draw takes no new entries.
#[must_use]
pub fn sealing(facts: &Facts, game: &Game, me: Key, now: u64) -> Option<u64> {
    if facts.terms.dealt() || game.halted || !game.history.carried.is_empty() {
        return None;
    }
    let n = round_at(&facts.terms, now)?;
    let mine = facts
        .seals
        .get(&n)
        .is_some_and(|rows| rows.contains_key(&me));
    (now < window(&facts.terms, n).close && !mine).then_some(n)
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

/// Open my answer once the lock is public and the time for draws is over.
///
/// `kept` finds the (answer, salt) behind one of my seals. A lock that most witnesses have not stamped in time could
/// still be changed, so stay sealed. But do not wait to see whether the draw is complete: a host could keep its draw
/// from me and show it later. If the draw fails, the same entries are drawn again and nobody new can join, so an open
/// answer loses nothing.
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
    let (First::Lock(page), span) = (&current.first, window(&facts.terms, current.n)) else {
        return None;
    };
    let (_, mine) = page.seals.iter().find(|(who, _)| *who == me)?;
    let open = facts
        .opened
        .values()
        .any(|rows| rows.contains_key(&(me, *mine)));
    if open || now < span.drop || now >= span.due {
        return None;
    }
    if !lock_shown(facts, current.n, &current.first_line, &facts.everything()) {
        return None;
    }
    let (answer, salt) = kept(mine)?;
    let body = object! {
        "game" => facts.terms.id, "round" => current.n, "seal" => *mine, "answer" => answer, "salt" => hex::encode(salt),
    };
    Some(Move::plain("open", body))
}
