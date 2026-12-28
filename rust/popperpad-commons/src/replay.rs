//! Read a whole game and say what is owed and whether anybody broke the rules.
//!
//! The host's pages are claims. Each is recomputed from the lines it cites. The first page that differs ends the game
//! for this reader: earlier rounds stand, the difference is shown, and nothing after it counts.

use crate::name::{Key, Ref};
use crate::page;
use crate::pages::{Basis, First, Settle, Upto, Void};
use crate::rounds::{
    asks_in_time, deal_page, draw_shown, enough_pledgers, lock_page, lock_shown, settle_deal,
    settle_sealed, window, Elsewhere, Facts, History, Invited, Round as Sealed, Said, Step, World,
};
use popperpad_core::{Error, Result};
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
    /// The deal or the lock is not what the lines it cites give.
    WrongStart,
    /// The settlement is not what the lines it cites give.
    WrongSettlement,
    /// The host had stamped a request or a sealed answer itself and left it out.
    LeftOut,
    /// A witness had stamped something in time that the settlement ignores.
    Ignored,
    /// Only a witness had a request in time. The host may not have heard of it, so the game goes on.
    MissedRequest,
    /// Most witnesses did not see the lock in time.
    LateLock,
    /// A pledged value was not dropped.
    NoDraw,
}

impl Broke {
    /// Whether nothing after it counts.
    #[must_use]
    pub const fn stops(self) -> bool {
        !matches!(self, Self::MissedRequest | Self::LateLock | Self::NoDraw)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Round {
    pub n: u64,
    pub first: First,
    /// The line that published the deal or the lock.
    pub first_line: Ref,
    pub settle: Option<Settle>,
    /// Lines whose answer this reader does not have yet.
    pub waiting_for: Vec<Ref>,
}

/// Something a page rests on that this reader does not have, so it can neither accept the page nor blame anybody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// Bytes named by a line.
    Bytes(Ref),
    /// A line by somebody.
    Line(Ref),
    /// Both halves of an invitation: (who invited, whom).
    Vouch(Key, Key),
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
        let next = self.rounds.iter().position(|round| round.settle.is_none());
        next.unwrap_or(self.rounds.len()) as u64
    }

    fn halt(&mut self, who: Key, what: Broke, round: u64, lines: Vec<Ref>) -> bool {
        self.faults.push(Fault {
            who,
            what,
            round,
            lines,
        });
        self.halted = true;
        false
    }
}

enum Stop {
    Need(Need),
    /// A page of the wrong shape is a wrong page, not an error in the reader.
    Wrong,
}

impl From<Error> for Stop {
    fn from(_: Error) -> Self {
        Self::Wrong
    }
}

/// Checked units of one player in one settlement by a host these terms honor.
fn outside_units(facts: &Facts, world: &dyn World, line: &Ref, who: &Key) -> Result<u64, Stop> {
    let page = facts
        .outside
        .get(line)
        .ok_or(Stop::Need(Need::Line(*line)))?;
    let raw = world.blob(page).ok_or(Stop::Need(Need::Bytes(*page)))?;
    Ok(match Settle::read(&page::read(&raw, page)?)? {
        Settle::Paid(page) => page
            .results
            .iter()
            .filter(|row| row.0 == *who)
            .fold(0, |sum, row| sum.saturating_add(row.3)),
        Settle::Scored(_) => 0,
    })
}

/// The invitations and outside work a page counts, each checked against the line it rests on.
fn context(facts: &Facts, world: &dyn World, basis: &Basis) -> Result<(Invited, Elsewhere), Stop> {
    for (guest, by) in &basis.invites {
        if !facts.invited(*guest, *by) {
            return Err(Stop::Need(Need::Vouch(*by, *guest)));
        }
    }
    let mut elsewhere = Elsewhere::new();
    for (who, lines) in &basis.elsewhere {
        for line in lines {
            let units = outside_units(facts, world, line, who)?;
            let sum = elsewhere.entry(*who).or_insert(0_u64);
            *sum = sum.saturating_add(units);
        }
    }
    Ok((basis.invites.iter().copied().collect(), elsewhere))
}

/// The deal or lock of round `n`, as anybody can compute it from the lines up to `upto`.
fn first_page(
    facts: &Facts,
    n: u64,
    history: &History,
    upto: &Upto,
    invited: &Invited,
    settlements: &Settlements,
    world: &dyn World,
) -> Result<First, Stop> {
    let mut first = if facts.terms.dealt() {
        let basis = Basis {
            elsewhere: settlements
                .iter()
                .map(|(who, lines)| (*who, lines.clone()))
                .collect(),
            ..Basis::default()
        };
        let (_, elsewhere) = context(facts, world, &basis)?;
        First::Deal(deal_page(
            &facts.terms,
            n,
            &asks_in_time(facts, n, upto),
            history,
            invited,
            &elsewhere,
        ))
    } else {
        First::Lock(lock_page(facts, n, upto, history))
    };
    // Name what the page rests on: of the invitations only those that lead from a player to a seat.
    let named: BTreeSet<Key> = match &first {
        First::Deal(page) => page.asks.iter().map(|(who, _, _)| *who).collect(),
        First::Lock(page) => page.seals.iter().map(|(who, _)| *who).collect(),
    };
    let (mut invites, mut reached) = (BTreeMap::new(), named.clone());
    for guest in named {
        let mut guest = guest;
        while let Some(by) = invited.get(&guest) {
            if invites.insert(guest, *by).is_some() {
                break;
            }
            reached.insert(*by);
            guest = *by;
        }
    }
    let counted = |(who, lines): (&Key, &Vec<Ref>)| {
        let mut lines = lines.clone();
        lines.sort_unstable();
        lines.dedup();
        (reached.contains(who) && !lines.is_empty()).then_some((*who, lines))
    };
    let basis = Basis {
        upto: upto.clone(),
        invites: invites.into_iter().collect(),
        elsewhere: settlements.iter().filter_map(counted).collect(),
    };
    match &mut first {
        First::Deal(page) => page.basis = basis,
        First::Lock(page) => page.basis = basis,
    }
    Ok(first)
}

fn settle_page(
    facts: &Facts,
    round: &Round,
    history: &History,
    upto: &Upto,
    world: &dyn World,
) -> Result<Settle, Stop> {
    Ok(match &round.first {
        First::Deal(page) => Settle::Paid(settle_deal(facts, round.n, page, upto, world)),
        First::Lock(lock) => {
            let (invited, elsewhere) = context(facts, world, &lock.basis)?;
            let sealed = Sealed {
                n: round.n,
                lock,
                lock_line: &round.first_line,
                history,
                invited: &invited,
                elsewhere: &elsewhere,
            };
            Settle::Scored(settle_sealed(facts, &sealed, upto, world))
        }
    })
}

/// What the host should publish next for a round, or nothing if it lacks something that page would rest on.
#[must_use]
pub fn next_first(
    facts: &Facts,
    game: &Game,
    upto: &Upto,
    invited: &Invited,
    settlements: &Settlements,
    world: &dyn World,
) -> Option<First> {
    first_page(
        facts,
        game.rounds.len() as u64,
        &game.history,
        upto,
        invited,
        settlements,
        world,
    )
    .ok()
}

/// The settlement of a round that was dealt or locked.
#[must_use]
pub fn next_settle(
    facts: &Facts,
    game: &Game,
    round: &Round,
    upto: &Upto,
    world: &dyn World,
) -> Option<Settle> {
    settle_page(facts, round, &game.history, upto, world).ok()
}

/// Follow the host's pages in the order they were published.
#[must_use]
pub fn replay(facts: &Facts, world: &dyn World) -> Game {
    let mut game = Game::default();
    let mut pages: Vec<_> = facts.host.iter().collect();
    pages.sort_by_key(|(_, said)| said.mark.seq);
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

/// The host's page. `None` if this reader does not have the bytes, an error if they are no such page.
fn load<T>(
    said: &Said<Ref>,
    world: &dyn World,
    read: impl Fn(&popperpad_core::Json) -> Result<T>,
) -> Option<Result<T>> {
    let raw = world.blob(&said.what)?;
    Some(page::read(&raw, &said.what).and_then(|value| read(&value)))
}

fn opened(
    game: &mut Game,
    facts: &Facts,
    step: Step,
    n: u64,
    said: &Said<Ref>,
    world: &dyn World,
) -> bool {
    let (terms, span, line) = (&facts.terms, window(&facts.terms, n), said.mark.id);
    let right = step
        == if terms.dealt() {
            Step::Deal
        } else {
            Step::Lock
        };
    let busy = !terms.dealt() && game.rounds.iter().any(|round| round.settle.is_none());
    if !right || busy || n != game.rounds.len() as u64 || said.mark.at < span.close {
        return game.halt(terms.host, Broke::OutOfOrder, n, vec![line]);
    }
    let first = match load(said, world, First::read) {
        None => {
            game.needs.push(Need::Bytes(said.what));
            return false;
        }
        Some(Err(_)) => return game.halt(terms.host, Broke::WrongStart, n, vec![line]),
        Some(Ok(first)) => first,
    };
    if terms.drawn() && !enough_pledgers(facts, &game.history.struck) {
        // Too few witnesses are left for a draw nobody controls.
        game.halted = true;
        return false;
    }
    let mine = context(facts, world, first.basis()).and_then(|(invited, _)| {
        let settlements = first.basis().elsewhere.iter().cloned().collect();
        first_page(
            facts,
            n,
            &game.history,
            &first.basis().upto,
            &invited,
            &settlements,
            world,
        )
    });
    match mine {
        Err(Stop::Need(need)) => {
            game.needs.push(need);
            return false;
        }
        Ok(mine) if mine == first => {}
        _ => return game.halt(terms.host, Broke::WrongStart, n, vec![line]),
    }
    // A repeated draw takes no new entries, so nobody can have been left out of it.
    if game.history.carried.is_empty() {
        for late in left_out(facts, n, &first) {
            let stamps = facts
                .stamps
                .get(&late)
                .into_iter()
                .flatten()
                .filter(|mark| mark.at < span.close);
            let by: Vec<Key> = stamps.map(|mark| mark.by).collect();
            if by.contains(&terms.host) {
                return game.halt(terms.host, Broke::LeftOut, n, vec![line, late]);
            }
            if !by.is_empty() {
                let lines = vec![line, late];
                game.faults.push(Fault {
                    who: terms.host,
                    what: Broke::MissedRequest,
                    round: n,
                    lines,
                });
            }
        }
    }
    if let First::Deal(page) = &first {
        game.history.dealt(page);
    }
    game.rounds.push(Round {
        n,
        first,
        first_line: line,
        settle: None,
        waiting_for: Vec::new(),
    });
    true
}

/// Requests or sealed answers for this round that its first page does not name.
fn left_out(facts: &Facts, n: u64, first: &First) -> Vec<Ref> {
    let (named, all): (BTreeSet<Ref>, Vec<Ref>) = match first {
        First::Deal(page) => (
            page.asks.iter().map(|(_, _, line)| *line).collect(),
            facts
                .asks
                .get(&n)
                .into_iter()
                .flatten()
                .map(|(_, ask)| ask.mark.id)
                .collect(),
        ),
        First::Lock(page) => (
            page.seals.iter().map(|(_, line)| *line).collect(),
            facts
                .seals
                .get(&n)
                .into_iter()
                .flatten()
                .map(|(_, seal)| seal.mark.id)
                .collect(),
        ),
    };
    all.into_iter()
        .filter(|line| !named.contains(line))
        .collect()
}

/// Something that provably arrived in time although the host's page is based on an older copy that lacks it. Hosts
/// avoid this by waiting until each witness has written something after the deadline.
fn unseen(facts: &Facts, n: u64, upto: &Upto, struck: &BTreeSet<Key>) -> Option<Ref> {
    let (span, everything) = (window(&facts.terms, n), facts.everything());
    let results = facts
        .results
        .get(&n)
        .into_iter()
        .flatten()
        .map(|(_, said)| said.mark.id);
    let opened = facts
        .opened
        .get(&n)
        .into_iter()
        .flatten()
        .map(|(_, said)| said.mark.id);
    for line in results.chain(opened) {
        let stamped = facts
            .stamped(&line, span.due, &everything)
            .any(|who| !struck.contains(&who));
        if stamped && !facts.arrived(&line, span.due, upto) {
            return Some(line);
        }
    }
    if let Some(lock) = facts.host.get(&(Step::Lock, n)) {
        let line = lock.mark.id;
        if !lock_shown(facts, n, &line, upto) && lock_shown(facts, n, &line, &everything) {
            return Some(line);
        }
    }
    for (who, said) in facts.drops.get(&n).into_iter().flatten() {
        let confirmed = facts
            .stamped(&said.mark.id, span.drop, &everything)
            .any(|by| by != *who);
        let denied = draw_shown(facts, n, who, upto).is_none()
            && draw_shown(facts, n, who, &everything).is_some();
        if confirmed && denied {
            return Some(said.mark.id);
        }
    }
    None
}

fn settled(game: &mut Game, facts: &Facts, n: u64, said: &Said<Ref>, world: &dyn World) -> bool {
    let (host, line) = (facts.terms.host, said.mark.id);
    let at = usize::try_from(n).expect("at most ten thousand rounds");
    if n != game.next_round()
        || at >= game.rounds.len()
        || said.mark.at < window(&facts.terms, n).due
    {
        return game.halt(host, Broke::OutOfOrder, n, vec![line]);
    }
    let settle = match load(said, world, Settle::read) {
        None => {
            game.needs.push(Need::Bytes(said.what));
            return false;
        }
        Some(Err(_)) => return game.halt(host, Broke::WrongSettlement, n, vec![line]),
        Some(Ok(settle)) => settle,
    };
    if let Some(ignored) = unseen(facts, n, settle.upto(), &game.history.struck) {
        return game.halt(host, Broke::Ignored, n, vec![line, ignored]);
    }
    let mine = settle_page(facts, &game.rounds[at], &game.history, settle.upto(), world).ok();
    if let Some(mine) = mine
        .as_ref()
        .filter(|mine| !mine.missing().is_empty() && settle.missing().is_empty())
    {
        // The host had answers that this reader lacks.
        game.rounds[at].waiting_for = mine.missing().to_vec();
        return false;
    }
    if mine.as_ref() != Some(&settle) {
        return game.halt(host, Broke::WrongSettlement, n, vec![line]);
    }
    game.history.settled(&game.rounds[at].first, &settle);
    for (who, amount) in settle.paid() {
        *game.owed.entry(*who).or_insert(0) += amount;
    }
    if let Settle::Scored(page) = &settle {
        if page.void == Some(Void::Lock) {
            let lines = vec![game.rounds[at].first_line];
            game.faults.push(Fault {
                who: host,
                what: Broke::LateLock,
                round: n,
                lines,
            });
        }
        let struck = page.struck.iter().map(|who| Fault {
            who: *who,
            what: Broke::NoDraw,
            round: n,
            lines: vec![line],
        });
        game.faults.extend(struck);
    }
    game.rounds[at].settle = Some(settle);
    true
}
