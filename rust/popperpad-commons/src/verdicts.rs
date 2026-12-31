//! What became of one answer, in one word and one plain sentence.
//!
//! [`decide`] is a table of seven yes or no questions. The crate `popperpad-models` has the rule it follows, one line
//! for each outcome, and a program that was derived from that rule. A test compares the two on all 128 inputs. The
//! questions are asked in the best of all 5,040 orders: none needs fewer tests in the code or fewer questions on
//! average.

use crate::host::{host_move, Desk};
use crate::name::{Key, Ref};
use crate::page;
use crate::pages::{First, Settle};
use crate::replay::{Game, Round, Settlements};
use crate::rounds::{window, Facts, Invited, Step, World};
use std::collections::BTreeMap;

/// What is known about one answer, as this reader sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Known {
    /// The host has published how the round ended.
    pub page: bool,
    /// This reader works out the same.
    pub matches: bool,
    /// The time to hand in is over, for the host as well.
    pub closed: bool,
    /// The work was dealt to this person, or the sealed answer was locked in.
    pub named: bool,
    /// Somebody else has shown that the answer was there before the deadline.
    pub arrived: bool,
    /// This computer has every line and every file it takes to judge.
    pub here: bool,
    /// The answer passes the check.
    pub holds: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Waiting,
    Unconfirmed,
    NeedsBytes,
    Owed,
    Paid,
    Unasked,
    Late,
    Wrong,
    Missing,
    HostAtFault,
    /// The game ended before the round did. [`decide`] never says so: it knows about one round only.
    Stopped,
}

#[must_use]
pub const fn decide(known: &Known) -> Outcome {
    if known.page {
        if !known.matches {
            // Nobody is blamed while something is missing here.
            return if known.here {
                Outcome::HostAtFault
            } else {
                Outcome::NeedsBytes
            };
        }
        if !known.named {
            Outcome::Unasked
        } else if !known.arrived {
            Outcome::Late
        } else if !known.here {
            Outcome::Missing
        } else if known.holds {
            Outcome::Paid
        } else {
            Outcome::Wrong
        }
    } else if !known.closed {
        if known.arrived {
            Outcome::Waiting
        } else {
            Outcome::Unconfirmed
        }
    } else if !known.named {
        Outcome::Unasked
    } else if !known.arrived {
        Outcome::Unconfirmed
    } else if !known.here {
        Outcome::NeedsBytes
    } else if known.holds {
        Outcome::Owed
    } else {
        Outcome::Wrong
    }
}

impl Outcome {
    pub const ALL: [Self; 11] = [
        Self::Waiting,
        Self::Unconfirmed,
        Self::NeedsBytes,
        Self::Owed,
        Self::Paid,
        Self::Unasked,
        Self::Late,
        Self::Wrong,
        Self::Missing,
        Self::HostAtFault,
        Self::Stopped,
    ];

    /// A short name for programs.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Unconfirmed => "unconfirmed",
            Self::NeedsBytes => "needs-bytes",
            Self::Owed => "owed",
            Self::Paid => "paid",
            Self::Unasked => "not-paid-unasked",
            Self::Late => "not-paid-late",
            Self::Wrong => "not-paid-wrong",
            Self::Missing => "not-paid-missing",
            Self::HostAtFault => "host-at-fault",
            Self::Stopped => "stopped",
        }
    }

    /// The sentence for the person whose answer it is.
    #[must_use]
    pub const fn say(self) -> &'static str {
        match self {
            Self::Waiting => "Your answer is in. The result comes when the round is over.",
            Self::Unconfirmed => "Nobody has confirmed yet that your answer arrived.",
            Self::NeedsBytes => {
                "This computer is still fetching something it needs to check the result."
            }
            Self::Owed => {
                "Your answer is right and came in time. The host has not published the result yet."
            }
            Self::Paid => "Your answer is right and it counts. The result shows what it earned.",
            Self::Unasked => {
                "This answer was not entered in the round, or the work was not given to you, so it does not count."
            }
            Self::Late => {
                "Nobody confirmed your answer before the round ended, so it does not count."
            }
            Self::Wrong => "Your answer did not pass the check, so it does not count.",
            Self::Missing => {
                "Nobody could fetch your answer when the round ended, so it does not count."
            }
            Self::HostAtFault => {
                "The host published a result that breaks the rules. The proof is saved."
            }
            Self::Stopped => "The game ended before your answer could be counted.",
        }
    }

    /// One thing the person can do about it.
    #[must_use]
    pub const fn advice(self) -> Option<&'static str> {
        Some(match self {
            Self::Unconfirmed | Self::NeedsBytes => "Keep PopperPad open.",
            Self::Late => "Send the next one earlier.",
            Self::Wrong => "Try the next one on this computer first.",
            Self::Missing => "Keep PopperPad open until the round is over.",
            Self::HostAtFault => "Look at the proof.",
            Self::Waiting | Self::Owed | Self::Paid | Self::Unasked | Self::Stopped => return None,
        })
    }

    /// Nothing that anybody still writes can change it.
    #[must_use]
    pub const fn last(self) -> bool {
        !matches!(
            self,
            Self::Waiting | Self::Unconfirmed | Self::NeedsBytes | Self::Owed
        )
    }
}

// --- from the lines of a game --------------------------------------------------------------------------------------

/// What a settlement says about one answer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Holds,
    Wrong,
    /// It was announced, and nobody could fetch it.
    Missing,
    Absent,
}

/// What became of the answer that `me` gave in round `n`. A dealt answer has a shard, and a sealed one has none.
#[must_use]
pub fn of_answer(
    facts: &Facts,
    game: &Game,
    world: &dyn World,
    me: &Key,
    n: u64,
    shard: Option<u64>,
    now: u64,
) -> Outcome {
    let (mut n, mut again) = (n, false);
    let round = loop {
        let at = usize::try_from(n).unwrap_or(usize::MAX);
        let round = game.rounds.get(at);
        let entered = round.is_some_and(|round| place(round, me, shard).is_some());
        let void = match round.and_then(|round| round.settle.as_ref()) {
            Some(Settle::Scored(page)) => page.void.is_some(),
            _ => false,
        };
        if !(void && entered) {
            break round;
        }
        // The same sealed answers are tried again in the next round.
        (n, again) = (n + 1, true);
        if n == facts.terms.clock.rounds {
            return Outcome::Stopped;
        }
    };
    let blamed = game.faults.iter().any(|fault| fault.what.stops());
    let settled = round.is_some_and(|round| round.settle.is_some());
    if game.halted && !blamed && !settled {
        return Outcome::Stopped;
    }
    if again && round.is_none() && !blamed {
        return Outcome::Waiting;
    }
    let place = round.and_then(|round| place(round, me, shard));
    let page = round.and_then(|round| round.settle.clone());
    let page = page.or_else(|| settled_without(facts, game, round?, world, now));
    // A round that has to be played again is not over for anybody.
    let page = page.filter(|page| !matches!(page, Settle::Scored(page) if page.void.is_some()));
    let row = page.as_ref().map(|page| row(facts, page, n, me, shard));
    let waits = round.is_some_and(|round| !round.waiting_for.is_empty());
    let complete = settled || game.needs.is_empty() && !waits;
    let known = Known {
        page: settled || blamed || facts.host.contains_key(&(Step::Settle, n)),
        matches: settled,
        closed: page.is_some(),
        named: place.is_some(),
        arrived: match row {
            Some(row) => row != Row::Absent,
            None => confirmed(facts, me, n, shard, place),
        },
        here: complete && row != Some(Row::Missing),
        holds: row == Some(Row::Holds),
    };
    decide(&known)
}

/// The seal that was locked in for this person, or the name of the round for a shard that was dealt to them.
fn place(round: &Round, me: &Key, shard: Option<u64>) -> Option<Ref> {
    match (&round.first, shard) {
        (First::Deal(page), Some(shard)) => {
            let mine = page.dealt.iter().find(|(who, _)| who == me);
            let mine = mine.is_some_and(|(_, shards)| shards.contains(&shard));
            mine.then_some(round.first_line)
        }
        (First::Lock(page), None) => {
            let mine = page.seals.iter().find(|(who, _)| who == me);
            mine.map(|(_, seal)| *seal)
        }
        _ => None,
    }
}

fn row(facts: &Facts, page: &Settle, n: u64, me: &Key, shard: Option<u64>) -> Row {
    let results = shard.and_then(|shard| facts.results.get(&n)?.get(&(*me, shard)));
    let mine = |line: &Ref| match shard {
        Some(_) => results.is_some_and(|lines| lines.iter().any(|said| said.mark.id == *line)),
        None => facts.lines.get(line).is_some_and(|mark| mark.by == *me),
    };
    let wrong = page.missed().iter().any(|row| mine(&row.1));
    let (holds, wrong) = match page {
        Settle::Paid(page) => {
            let units = page
                .results
                .iter()
                .find(|row| mine(&row.2))
                .map(|row| row.3);
            (units > Some(0), wrong || units == Some(0))
        }
        Settle::Scored(page) => (page.scores.iter().any(|row| mine(&row.3)), wrong),
    };
    if holds {
        Row::Holds
    } else if wrong {
        Row::Wrong
    } else if page.missing().iter().any(mine) {
        Row::Missing
    } else {
        Row::Absent
    }
}

/// While a round is open: whether somebody else has shown that the answer, or its seal, was there in time.
fn confirmed(facts: &Facts, me: &Key, n: u64, shard: Option<u64>, seal: Option<Ref>) -> bool {
    let (span, reach) = (window(&facts.terms, n), facts.everything());
    let arrived = |line: &Ref, before| facts.arrived(line, before, &reach);
    if let Some(shard) = shard {
        let lines = facts
            .results
            .get(&n)
            .and_then(|rows| rows.get(&(*me, shard)));
        let mut lines = lines.into_iter().flatten();
        return lines.any(|said| arrived(&said.mark.id, span.due));
    }
    let opened = seal.and_then(|seal| facts.opened.get(&n)?.get(&(*me, seal)));
    if let Some(lines) = opened {
        return lines.iter().any(|said| arrived(&said.mark.id, span.due));
    }
    let seals = facts.seals.get(&n).and_then(|rows| rows.get(me));
    let mut seals = seals.into_iter().flatten();
    seal.is_some() || seals.any(|said| arrived(&said.mark.id, span.close))
}

/// What people are owed for rounds that the host has not settled, or settled wrongly, going by the lines alone.
///
/// This is what an honest host would write now. A host that falls silent or denies an answer does not take away what
/// the lines show. While lines are still missing, or too few witnesses have written since the deadline, it says
/// nothing about that round.
#[must_use]
pub fn on_record(facts: &Facts, game: &Game, world: &dyn World, now: u64) -> BTreeMap<Key, u64> {
    let mut owed = BTreeMap::new();
    for round in game.rounds.iter().filter(|round| round.settle.is_none()) {
        let page = settled_without(facts, game, round, world, now);
        for (who, amount) in page.iter().flat_map(Settle::paid) {
            *owed.entry(*who).or_insert(0) += amount;
        }
    }
    owed
}

/// The settlement that an honest host would write now for a round that has none.
fn settled_without(
    facts: &Facts,
    game: &Game,
    round: &Round,
    world: &dyn World,
    now: u64,
) -> Option<Settle> {
    // The same game, as if this were the only round that is open.
    let mut alone = game.clone();
    alone
        .rounds
        .retain(|other| other.settle.is_some() || other.n == round.n);
    (alone.halted, alone.needs) = (false, Vec::new());
    let desk = Desk {
        now,
        // A settlement names nobody new, so it needs neither.
        invited: &Invited::new(),
        settlements: &Settlements::new(),
        patience: 0,
    };
    let due = host_move(facts, &alone, &desk, world).filter(|due| due.kind == "settle")?;
    let (name, raw) = (due.body.get("page")?.as_str()?, due.page?);
    Settle::read(&page::read(&raw, &Ref::parse(name).ok()?).ok()?).ok()
}
