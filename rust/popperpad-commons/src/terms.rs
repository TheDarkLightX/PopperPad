//! The rules of one game, fixed by the line that opens it.

use crate::entry::Entry;
use crate::name::{Key, Ref};
use crate::pay::Prices;
use crate::value::{bad, key, list, rising, uint, Fields, MAX_INT};
use popperpad_core::{Json, Result};
use std::collections::BTreeSet;

pub const MAX_WITNESSES: usize = 8;
pub const MAX_ROUNDS: u64 = 10_000;
/// No single phase of a round lasts longer than a year.
const YEAR: u64 = 366 * 86_400;
/// Shards a host can deal in one round. The settlement names every result in about 180 bytes, so this many fill three
/// quarters of a page. A host who needs more makes its shards larger.
pub const MAX_BUDGET: u64 = 4_096;
/// Seconds for a draw. In each half a line has to get to the other witnesses and their stamps have to come back, and
/// home computers ask each other for news every few seconds.
pub const MIN_DRAW: u64 = 20;
const MAX_HONORS: usize = 32;
const MAX_LOBBY: u64 = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Play {
    /// The host deals out work, and everyone is paid per checked unit.
    Sweep,
    /// The best sealed answer is paid for how far it moves the public record.
    Relay,
    /// The first round with a valid proof or counterexample ends it.
    Duel,
    /// Sealed answers are scored on instances drawn after the lock.
    Field,
}

impl Play {
    pub const ALL: [Self; 4] = [Self::Sweep, Self::Relay, Self::Duel, Self::Field];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sweep => "sweep",
            Self::Relay => "relay",
            Self::Duel => "duel",
            Self::Field => "field",
        }
    }

    #[must_use]
    pub fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|play| play.name() == name)
    }
}

/// All times are Unix seconds, all lengths are seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub opens: u64,
    /// Dealt: how long a round takes requests. Sealed: how long witnesses have to see the lock and drop a value.
    pub ask: u64,
    pub work: u64,
    /// Sealed: how long players have to open. Dealt: extra time for a result to arrive.
    pub open: u64,
    pub rounds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reward {
    /// `rate` for one checked unit. The host can pay for `budget` shards in a round.
    Dealt {
        rate: u64,
        budget: u64,
    },
    Sealed(Prices),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Terms {
    pub id: Ref,
    pub host: Key,
    pub title: String,
    pub about: String,
    pub play: Play,
    pub family: String,
    pub params: Json,
    /// Dealt: checked units in one shard.
    pub size: u64,
    /// Dealt: how many shards there are.
    pub count: u64,
    /// `credits` for the host's own promises of work, or a label for something settled outside.
    pub unit: String,
    pub reward: Reward,
    pub clock: Clock,
    pub witnesses: Vec<Key>,
    pub lobby: u64,
    /// Checked units that earn a seat of your own.
    pub bar: u64,
    /// Hosts whose settled work also counts toward a seat.
    pub honors: Vec<Key>,
}

impl Terms {
    #[must_use]
    pub fn dealt(&self) -> bool {
        self.play == Play::Sweep
    }

    /// Scored on instances drawn after the lock, so the draw has to be fair.
    #[must_use]
    pub fn drawn(&self) -> bool {
        self.play == Play::Field
    }

    /// More than half of the named witnesses.
    #[must_use]
    pub fn most(&self) -> usize {
        self.witnesses.len() / 2 + 1
    }

    /// With an honest majority, one of so many witnesses is honest.
    #[must_use]
    pub fn few(&self) -> usize {
        (self.witnesses.len() + 1 - self.most()).max(1)
    }

    #[must_use]
    pub fn stampers(&self) -> BTreeSet<Key> {
        self.witnesses.iter().copied().chain([self.host]).collect()
    }

    /// What the host can owe when everything goes well for the players.
    #[must_use]
    pub fn most_paid(&self) -> u128 {
        match self.reward {
            Reward::Sealed(prices) => u128::from(prices.pot),
            Reward::Dealt { rate, budget } => {
                let shards =
                    u128::from(self.count).min(u128::from(budget) * u128::from(self.clock.rounds));
                u128::from(rate) * u128::from(self.size) * shards
            }
        }
    }
}

pub fn read(entry: &Entry) -> Result<Terms> {
    if entry.kind != "game" {
        return bad("this line does not open a game");
    }
    let names = [
        "about",
        "clock",
        "play",
        "reward",
        "seats",
        "task",
        "title",
        "witnesses",
    ];
    let body = Fields::of(&entry.body, &names, "game")?;
    let Some(play) = body.at("play").as_str().and_then(Play::of) else {
        return bad("unknown kind of game");
    };
    let task = Fields::of(
        body.at("task"),
        &["family", "params", "size", "count"],
        "task",
    )?;
    if task.at("params").as_object().is_none() {
        return bad("the settings of a task have names");
    }
    let clock = read_clock(body.at("clock"), play)?;
    if clock.opens < entry.at {
        return bad("a game cannot open before it is announced");
    }
    let witnesses = keys(body.at("witnesses"), MAX_WITNESSES)?;
    if witnesses.contains(&entry.feed) {
        return bad("a host cannot be its own witness");
    }
    if play != Play::Sweep && witnesses.is_empty() {
        // Shown by rust/popperpad-models: without one, a host could deny that an opened answer ever arrived.
        return bad("a game with sealed answers needs at least one witness");
    }
    let seats = Fields::of(body.at("seats"), &["lobby", "bar", "honors"], "seat rule")?;
    let (unit, reward) = read_reward(body.at("reward"), play)?;
    let terms = Terms {
        id: entry.id,
        host: entry.feed,
        title: body.text("title", 1, 80)?,
        about: body.text("about", 0, 2_000)?,
        play,
        family: task.text("family", 1, 40)?,
        params: task.at("params").clone(),
        size: task.between("size", 1, 1 << 32)?,
        count: task.between("count", 1, MAX_INT)?,
        unit,
        reward,
        clock,
        witnesses,
        lobby: seats.between("lobby", 1, MAX_LOBBY)?,
        bar: seats.between("bar", 1, MAX_INT)?,
        honors: keys(seats.at("honors"), MAX_HONORS)?,
    };
    if terms.most_paid() > u128::from(MAX_INT) {
        return bad("this game could owe more than a number can hold");
    }
    Ok(terms)
}

fn read_reward(value: &Json, play: Play) -> Result<(String, Reward)> {
    if play == Play::Sweep {
        let reward = Fields::of(value, &["unit", "rate", "budget"], "reward")?;
        let dealt = Reward::Dealt {
            rate: reward.uint("rate")?,
            budget: reward.between("budget", 1, MAX_BUDGET)?,
        };
        return Ok((reward.text("unit", 1, 40)?, dealt));
    }
    let reward = Fields::of(value, &["unit", "pot", "start", "target"], "reward")?;
    let prices = Prices::new(
        reward.uint("start")?,
        reward.uint("target")?,
        reward.uint("pot")?,
    )?;
    Ok((reward.text("unit", 1, 40)?, Reward::Sealed(prices)))
}

fn read_clock(value: &Json, play: Play) -> Result<Clock> {
    let raw = Fields::of(value, &["opens", "ask", "work", "open", "rounds"], "clock")?;
    let clock = Clock {
        opens: raw.uint("opens")?,
        ask: raw.between("ask", 1, YEAR)?,
        work: raw.between("work", 1, YEAR)?,
        open: raw.between("open", 1, YEAR)?,
        rounds: raw.between("rounds", 1, MAX_ROUNDS)?,
    };
    if play == Play::Field && clock.ask < MIN_DRAW {
        return bad("a draw needs more time for the witnesses to confirm each other");
    }
    if play == Play::Sweep && clock.ask > clock.work {
        return bad("requests for the next round have to fit into the current one");
    }
    // The last moment of the last round has to be a number like any other.
    uint(
        &Json::from(clock.opens + (clock.rounds + 1) * (clock.ask + clock.work + clock.open)),
        MAX_INT,
    )?;
    Ok(clock)
}

fn keys(value: &Json, most: usize) -> Result<Vec<Key>> {
    let out = list(value)?
        .iter()
        .take(most + 1)
        .map(key)
        .collect::<Result<Vec<_>>>()?;
    if out.len() > most {
        return bad("too many people are named");
    }
    rising(&out)?;
    Ok(out)
}
