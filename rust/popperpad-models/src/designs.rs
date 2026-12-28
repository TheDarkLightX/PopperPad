//! Whole designs for sharing work and pay, compared on one small economy with exact numbers.
//!
//! Each design is one choice from every row below. The same people play through all of them: ten laptops, one machine
//! two hundred times larger, a copier who does no work, and everybody may split their work over more keys. The numbers
//! describe this economy and no real one, but nothing in them is sampled or rounded.

use std::cmp::Reverse;
use std::collections::BTreeMap;

/// How the pot turns into pay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pay {
    Winner,
    Quadratic,
    PotShare,
    PerUnit,
}

/// Who gets work when there is not enough for everybody.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Race,
    PerKey,
    PerSeat,
}

/// Whether others see an answer before it is locked in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    Open,
    Sealed,
}

/// What happens to a method after it earned something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Private,
    Published,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Design {
    pub pay: Pay,
    pub access: Access,
    pub answers: Answers,
    pub method: Method,
}

#[must_use]
pub fn all() -> Vec<Design> {
    let mut out = Vec::new();
    for pay in [Pay::Winner, Pay::Quadratic, Pay::PotShare, Pay::PerUnit] {
        for access in [Access::Race, Access::PerKey, Access::PerSeat] {
            for answers in [Answers::Open, Answers::Sealed] {
                for method in [Method::Private, Method::Published] {
                    out.push(Design {
                        pay,
                        access,
                        answers,
                        method,
                    });
                }
            }
        }
    }
    out
}

const LAPTOPS: usize = 10;
/// What one laptop can finish in a round.
const LAPTOP: u64 = 4;
/// Two hundred laptops in one room.
const GIANT: u64 = 800;
/// Units the host can pay for in a round: enough for every laptop and not for the giant.
const POT: u64 = 60;
/// Over how many keys somebody may split their work: a few, some and very many.
const SPLITS: [u64; 3] = [2, 5, 50];
/// How many rounds a private lead can be used in.
const ROUNDS: u64 = 5;
/// Score that a method nobody else has gains.
const LEAD: u64 = 12;

/// An exact fraction. `under` is above zero.
#[derive(Debug, Clone, Copy)]
pub struct Part {
    pub over: i128,
    pub under: i128,
}

impl Part {
    const fn whole(over: i128) -> Self {
        Self { over, under: 1 }
    }

    const fn less(self, other: Self) -> Self {
        Self {
            over: self.over * other.under - other.over * self.under,
            under: self.under * other.under,
        }
    }

    /// Hundredths, rounded towards zero.
    #[must_use]
    pub const fn hundredths(self) -> i128 {
        self.over * 100 / self.under
    }
}

/// One key: what it can do and whose it is. The keys of one owner share a seat.
#[derive(Debug, Clone, Copy)]
struct Player {
    units: u64,
    owner: usize,
}

fn players(giant: bool, split: Option<(usize, u64)>) -> Vec<Player> {
    let sizes = [LAPTOP; LAPTOPS].into_iter().chain(giant.then_some(GIANT));
    let mut out = Vec::new();
    for (owner, size) in sizes.enumerate() {
        let parts = match split {
            Some((who, keys)) if who == owner => keys.min(size),
            _ => 1,
        };
        out.extend((0..parts).map(|k| Player {
            units: size / parts + u64::from(k < size % parts),
            owner,
        }));
    }
    out
}

/// Units that each key gets to do.
fn deal(players: &[Player], access: Access) -> Vec<u64> {
    let (mut left, mut got) = (POT, vec![0; players.len()]);
    if access == Access::Race {
        let speed = |owner: usize| -> u64 {
            let mine = players.iter().filter(|player| player.owner == owner);
            mine.map(|player| player.units).sum()
        };
        let mut order: Vec<usize> = (0..players.len()).collect();
        order.sort_by_key(|at| (Reverse(speed(players[*at].owner)), *at));
        for at in order {
            got[at] = players[at].units.min(left);
            left -= got[at];
        }
        return got;
    }
    let mut seats: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, player) in players.iter().enumerate() {
        let shared = access == Access::PerSeat;
        let seat = if shared { player.owner } else { at };
        seats.entry(seat).or_default().push(at);
    }
    // One unit at a time around the table, and in turn between the keys on each seat.
    while left > 0 {
        let before = left;
        for keys in seats.values_mut() {
            let next = keys.iter().position(|at| got[*at] < players[*at].units);
            if let Some(at) = next.filter(|_| left > 0) {
                got[keys[at]] += 1;
                left -= 1;
                keys.rotate_left(1);
            }
        }
        if left == before {
            break;
        }
    }
    got
}

struct Round {
    /// What each owner is paid, all of it over `under`.
    pay: BTreeMap<usize, i128>,
    under: i128,
    /// Units that were done, paid or not.
    work: u64,
}

impl Round {
    fn of(&self, owner: usize) -> Part {
        Part {
            over: self.pay.get(&owner).copied().unwrap_or(0),
            under: self.under,
        }
    }

    fn total(&self) -> Part {
        Part {
            over: self.pay.values().sum(),
            under: self.under,
        }
    }
}

fn play(design: Design, players: &[Player]) -> Round {
    let units: Vec<u64> = if design.pay == Pay::PerUnit || design.access != Access::Race {
        deal(players, design.access)
    } else {
        // A contest: everybody works, and the pot is divided afterwards.
        players.iter().map(|player| player.units).collect()
    };
    let best = units.iter().max().copied().unwrap_or(0);
    let weight = |units: u64| match design.pay {
        Pay::Winner => i128::from(units == best),
        Pay::Quadratic => i128::from(units) * i128::from(units),
        Pay::PotShare | Pay::PerUnit => i128::from(units),
    };
    let (pot, under) = match design.pay {
        Pay::PerUnit => (1, 1),
        _ => (
            i128::from(POT),
            units.iter().map(|units| weight(*units)).sum(),
        ),
    };
    let mut pay = BTreeMap::new();
    for (player, units) in players.iter().zip(&units) {
        *pay.entry(player.owner).or_insert(0) += pot * weight(*units);
    }
    Round {
        pay,
        under,
        work: units.iter().sum(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    SplittingNeverPays,
    PoolingNeverPays,
    CopyingNeverPays,
    ThePotIsEnough,
    ASmallPlayerKeepsItsPlace,
}

impl Check {
    #[must_use]
    pub const fn says(self) -> &'static str {
        match self {
            Self::SplittingNeverPays => "splitting work over more keys never pays",
            Self::PoolingNeverPays => "working under one key never pays more",
            Self::CopyingNeverPays => "copying an answer never pays",
            Self::ThePotIsEnough => "the pot is enough",
            Self::ASmallPlayerKeepsItsPlace => "a small player keeps its place",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Found {
    pub design: Design,
    pub fails: Vec<Check>,
    /// What one laptop earns beside the giant.
    pub laptop: Part,
    /// What the giant's arrival costs it.
    pub lost: Part,
    /// Units that somebody did for nothing.
    pub unpaid: i128,
    /// What one private method earns over all rounds.
    pub lead: u64,
}

#[must_use]
pub fn judge(design: Design) -> Found {
    let (small, giant, copier) = (0, LAPTOPS, LAPTOPS + 1);
    let everybody = players(true, None);
    let base = play(design, &everybody);
    let above = |more: Part| more.over > 0;
    let mut fails = Vec::new();

    let splits = [small, giant].iter().any(|owner| {
        SPLITS.iter().any(|keys| {
            let after = play(design, &players(true, Some((*owner, *keys))));
            above(after.of(*owner).less(base.of(*owner)))
        })
    });
    if splits {
        fails.push(Check::SplittingNeverPays);
    }

    // Two laptops under one key.
    let mut pooled = everybody[1..].to_vec();
    pooled[0] = Player {
        units: 2 * LAPTOP,
        owner: small,
    };
    let apart = Part {
        over: 2 * base.of(small).over,
        under: base.under,
    };
    if above(play(design, &pooled).of(small).less(apart)) {
        fails.push(Check::PoolingNeverPays);
    }

    // The copier hands in what a laptop showed, as if it had done the work.
    let mut copied = everybody;
    copied.push(Player {
        units: LAPTOP,
        owner: copier,
    });
    if design.answers == Answers::Open && above(play(design, &copied).of(copier)) {
        fails.push(Check::CopyingNeverPays);
    }

    if above(base.total().less(Part::whole(i128::from(POT)))) {
        fails.push(Check::ThePotIsEnough);
    }

    // All that a laptop can do, or an equal share if there is not enough work.
    let players_there = LAPTOPS as i128 + 1;
    let fair = Part {
        over: (i128::from(LAPTOP) * players_there).min(i128::from(POT)),
        under: players_there,
    };
    let laptop = base.of(small);
    if above(fair.less(laptop)) {
        fails.push(Check::ASmallPlayerKeepsItsPlace);
    }

    let unpaid = Part::whole(i128::from(base.work)).less(base.total());
    Found {
        design,
        fails,
        laptop,
        lost: play(design, &players(false, None))
            .of(small)
            .less(laptop),
        unpaid: unpaid.over / unpaid.under,
        lead: match design.method {
            Method::Private => LEAD * ROUNDS,
            Method::Published => LEAD,
        },
    }
}

// --- sealed rounds -------------------------------------------------------------------------------------------------

/// How a sealed round pays for moving the record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rise {
    /// The best answer takes the whole rise.
    Best,
    /// Every answer is paid its margin over the next one, and the lowest its margin over the record.
    Margins,
}

/// One step of the record is worth this much, so that up to six equal answers share it without a remainder.
pub const STEP: u64 = 60;

/// What each of these scores is paid. The record is 0.
#[must_use]
pub fn rise(rule: Rise, scores: &[u64]) -> Vec<u64> {
    let best = scores.iter().max().copied().unwrap_or(0);
    let pay = |score: &u64| {
        let lower = scores.iter().filter(|other| *other < score);
        let from = match rule {
            Rise::Best if *score < best => return 0,
            Rise::Best => 0,
            Rise::Margins => lower.max().copied().unwrap_or(0),
        };
        let equal = scores.iter().filter(|other| *other == score).count() as u64;
        (score - from) * STEP / equal
    };
    scores.iter().map(pay).collect()
}

/// The most that a second key adds for somebody whose best answer has the score `mine`, and what to hand in with it.
/// Anybody can hand in something worse than their best.
///
/// The best answer itself is left out here. Equal bests share by seat, so repeating it adds nothing on the same seat.
/// Somebody with two seats does count twice in a tie.
#[must_use]
pub fn second_key(rule: Rise, mine: u64, others: &[u64]) -> Option<(u64, u64)> {
    let pay = |keys: &[u64]| -> u64 {
        let scores = [keys, others].concat();
        rise(rule, &scores)[..keys.len()].iter().sum()
    };
    let gain = |second: u64| pay(&[mine, second]).checked_sub(pay(&[mine]));
    (1..mine)
        .filter_map(|second| Some((gain(second)?, second)))
        .filter(|(gain, _)| *gain > 0)
        .max_by_key(|(gain, second)| (*gain, Reverse(*second)))
}

// --- the table -----------------------------------------------------------------------------------------------------

/// Every design in one line each, and the comparison of the two ways to pay a sealed round.
#[must_use]
pub fn table() -> String {
    let mut out = String::from(
        "What one laptop earns in a round beside a machine 200 times larger, and what it loses when that machine \
         arrives, in units of work.\n\n",
    );
    for design in all() {
        let Design {
            pay,
            access,
            answers,
            method,
        } = design;
        let found = judge(design);
        let units = |part: Part| {
            let all = part.hundredths();
            format!("{}.{:02}", all / 100, all % 100)
        };
        let why: Vec<&str> = found.fails.iter().map(|check| check.says()).collect();
        let why = if why.is_empty() {
            "passes every check".to_owned()
        } else {
            format!("not true: {}", why.join("; "))
        };
        let row = [
            format!("{pay:?}"),
            format!("{access:?}"),
            format!("{answers:?}"),
            format!("{method:?}"),
            units(found.laptop),
            units(found.lost),
            why,
        ];
        let [pay, access, answers, method, laptop, lost, why] = row;
        out += &format!("{pay:<10}{access:<8}{answers:<7}{method:<10}{laptop:>5}{lost:>6}  {why}\n");
    }
    out += "\nOne person with a best score of 9, others with 7 and 4, record 0. Pay in steps of the record.\n";
    for rule in [Rise::Best, Rise::Margins] {
        let extra = match second_key(rule, 9, &[7, 4]) {
            Some((gain, score)) => {
                let steps = gain / STEP;
                format!("a second key that hands in a {score} adds {steps}")
            }
            None => "a second key adds nothing".to_owned(),
        };
        let paid = rise(rule, &[9, 7, 4]);
        let paid: Vec<u64> = paid.iter().map(|paid| paid / STEP).collect();
        out += &format!("{:<9}pays {paid:?}: {extra}\n", format!("{rule:?}"));
    }
    out
}
