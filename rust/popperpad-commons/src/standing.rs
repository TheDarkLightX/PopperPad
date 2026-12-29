//! What somebody has done, as each reader sees it for themselves.
//!
//! Three things that are never added together: experience (a memory of what you did), a track record (what others can
//! check again), and promises (`credit`). None of them changes pay, seats or odds: no function there takes a level.
//!
//! New keys cost nothing, so no score that everybody shares can keep an owner of many keys from praising themselves.
//! So there is no shared score. A reader counts what somebody did for people that reader knows, and keeps what they did
//! for strangers apart, because the strangers may all be one person. What a key did for itself counts for nobody. A
//! person who farms with keys of their own can only impress themselves.
//!
//! Everything is computed from the lines a reader has. Whoever wants their own memory to stay has to keep the feeds and
//! pages of the people they worked with.
//!
//! What is not held against anybody: work that was dealt and never handed in (computers get switched off), requests
//! nobody agreed to, and trouble in a game that has no proven culprit.

use crate::credit::{self, Deal, Ledger, State};
use crate::name::{Key, Ref};
use crate::pages::Settle;
use crate::replay::{self, Game};
use crate::rounds::{window, Facts, Said, Table};
use crate::seats::{LOBBY, MOST_ON_SEAT};
use crate::shelf::DAY;
use crate::terms::{Play, Reward, Terms};
use crate::value::{bad, MAX_INT};
use popperpad_core::{object, Json, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// --- deeds ---------------------------------------------------------------------------------------------------------

/// A kind of work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Frontier,
    RecordRun,
    BreakIt,
    LevelField,
    /// Answered somebody's request, for thanks or for new promises.
    Help,
    /// Did work that this person's own promises were spent on.
    PayBack,
    Shelf,
    Witness,
    Host,
    /// Got an answer to a request of their own. Worth remembering, but no track record.
    Asked,
}

impl Kind {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Frontier => "Frontier",
            Self::RecordRun => "Record runs",
            Self::BreakIt => "Break it",
            Self::LevelField => "Level Field",
            Self::Help => "Lending a hand",
            Self::PayBack => "Paying back",
            Self::Shelf => "Keeping files",
            Self::Witness => "Being a witness",
            Self::Host => "Hosting",
            Self::Asked => "Asking for help",
        }
    }

    const fn of(play: Play) -> Self {
        match play {
            Play::Sweep => Self::Frontier,
            Play::Relay => Self::RecordRun,
            Play::Duel => Self::BreakIt,
            Play::Field => Self::LevelField,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// It was checked and it held.
    Kept,
    /// They had said they would, and did not.
    Missed,
    /// They answered, and the answer failed the check.
    Wrong,
}

/// One thing somebody did, or did not do, for others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deed {
    pub by: Key,
    /// Whom it was for. Never empty, and never `by`.
    pub whom: Arc<[Key]>,
    pub kind: Kind,
    pub family: Arc<str>,
    pub outcome: Outcome,
    /// Usually 1. Games only say how many answers of a round were wrong.
    pub times: u64,
    /// Checked units, or 1 for something that has no size.
    pub units: u64,
    pub at: u64,
    /// Where to check it again.
    pub line: Ref,
}

/// A result with a name on it: the answer that settled a question, or that holds the best record a person reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Find {
    pub by: Key,
    pub host: Key,
    pub game: Ref,
    /// The line that opened the answer.
    pub line: Ref,
    pub title: String,
    pub text: String,
    pub at: u64,
}

/// Signed proof that a key broke a rule. It holds for every reader, whoever it was done to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Broke {
    Game(replay::Broke),
    Swap(credit::Broke),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fault {
    pub who: Key,
    pub what: Broke,
    pub lines: Vec<Ref>,
}

/// Everything standing is computed from.
#[derive(Debug, Clone, Default)]
pub struct Deeds {
    /// By date.
    pub deeds: Vec<Deed>,
    pub finds: Vec<Find>,
    pub faults: Vec<Fault>,
}

impl Deeds {
    /// Read the deeds out of replayed games and orders. `games` must not list a game twice.
    #[must_use]
    pub fn of<'a>(games: impl IntoIterator<Item = (&'a Facts, &'a Game)>, book: &Ledger) -> Self {
        let mut out = Self::default();
        for (facts, game) in games {
            out.game(facts, game);
        }
        for deal in book.deals.values() {
            out.order(deal);
        }
        out.faults.extend(book.faults.iter().map(|fault| Fault {
            who: fault.who,
            what: Broke::Swap(fault.what),
            lines: fault.lines.clone(),
        }));
        out.faults.sort_unstable();
        out.faults.dedup();
        out.deeds
            .sort_unstable_by_key(|deed| (deed.at, deed.line, deed.by, deed.kind));
        // Somebody who asks again and again for the same promise shows one refusal, not a hundred.
        let mut refused = BTreeMap::new();
        out.deeds.retain(|deed| {
            let missed = deed.outcome == Outcome::Missed;
            let mine = deed.kind == Kind::PayBack;
            let before = mine && refused.insert((deed.by, deed.whom[0]), missed) == Some(true);
            !(before && missed)
        });
        out
    }

    fn game(&mut self, facts: &Facts, game: &Game) {
        let terms = &facts.terms;
        let family = Arc::from(terms.family.as_str());
        let host: Arc<[Key]> = [terms.host].into();
        let deed = |by, kind, units, at, line| Deed {
            by,
            whom: host.clone(),
            kind,
            family: Arc::clone(&family),
            outcome: Outcome::Kept,
            times: 1,
            units,
            at,
            line,
        };
        // Which answer each line opened, and who had opened an answer in the rounds before.
        let openings = facts.opened.values().flat_map(BTreeMap::values).flatten();
        let opened: BTreeMap<Ref, Ref> = openings
            .map(|said| (said.mark.id, said.what.answer))
            .collect();
        let mut public: BTreeMap<Ref, BTreeSet<Key>> = BTreeMap::new();
        // One card for each person, with the best they reached.
        let mut cards = BTreeMap::new();
        let mut record = match terms.reward {
            Reward::Sealed(prices) => prices.start,
            Reward::Dealt { .. } => 0,
        };
        for round in &game.rounds {
            let Some(settle) = &round.settle else {
                continue;
            };
            // The terms fix this moment, so no player can choose the week a deed falls in.
            let (at, kind) = (window(terms, round.n).due, Kind::of(terms.play));
            let held: Vec<(Key, u64, Ref)> = match settle {
                Settle::Paid(page) => {
                    let held = page.results.iter().filter(|row| row.3 > 0);
                    held.map(|(who, _, line, units)| (*who, *units, *line))
                        .collect()
                }
                Settle::Scored(page) => {
                    // An answer that does not beat what is public already helps nobody, and neither does a program that
                    // somebody else has opened in an earlier round.
                    let copied = |who: &Key, line: &Ref| {
                        let first = opened.get(line).and_then(|answer| public.get(answer));
                        first.is_some_and(|who_had| !who_had.contains(who))
                    };
                    let useful = |(who, _, score, line): &&(Key, String, u64, Ref)| {
                        if terms.drawn() {
                            !copied(who, line)
                        } else {
                            *score > record
                        }
                    };
                    // More newcomers with the same score than fit on a seat are most likely one person with many keys.
                    // Then the lot decides whose deed it is: the scores are in the order that was drawn for the round.
                    let mut held: Vec<_> = page.scores.iter().filter(useful).collect();
                    let mut same: BTreeMap<u64, usize> = BTreeMap::new();
                    held.retain(|row| {
                        let count = same.entry(row.2).or_insert(0);
                        *count += usize::from(row.1 == LOBBY);
                        terms.drawn() || row.1 != LOBBY || *count <= MOST_ON_SEAT
                    });
                    let held = held
                        .into_iter()
                        .map(|(who, _, _, line)| (*who, 1, *line))
                        .collect();
                    for (who, _, _, line) in &page.scores {
                        if let Some(answer) = opened.get(line) {
                            public.entry(*answer).or_default().insert(*who);
                        }
                    }
                    held
                }
            };
            for (who, units, line) in &held {
                self.add(deed(*who, kind, *units, at, *line));
            }
            for (who, line) in settle.missed() {
                self.add(Deed {
                    outcome: Outcome::Wrong,
                    ..deed(*who, kind, 0, at, *line)
                });
            }
            if let Settle::Scored(page) = settle {
                if !terms.drawn() && page.record > record {
                    let best = page.scores.iter().map(|row| row.2).max();
                    let winners = || page.scores.iter().filter(|row| Some(row.2) == best);
                    let others = winners().count() - 1;
                    for (who, _, _, line) in winners() {
                        let moved = (record, page.record);
                        cards.insert(*who, card(terms, *who, moved, others, at, *line));
                    }
                }
                record = page.record;
            }
            // A round in which nobody else had an answer that held was of no use to anybody.
            let served: BTreeSet<Key> = held
                .iter()
                .map(|(who, _, _)| *who)
                .filter(|who| *who != terms.host)
                .collect();
            if served.is_empty() {
                continue;
            }
            for who in stamped(facts, round.n, &round.first_line, at) {
                if terms.witnesses.contains(&who) {
                    self.add(deed(who, Kind::Witness, 1, at, round.first_line));
                }
            }
            self.add(Deed {
                whom: served.into_iter().collect(),
                ..deed(terms.host, Kind::Host, 1, at, round.first_line)
            });
        }
        cards.remove(&terms.host);
        self.finds.extend(cards.into_values());
        // The other faults say that something went wrong, but not whose doing it was.
        let proven = game.faults.iter().filter(|fault| fault.what.stops());
        self.faults.extend(proven.map(|fault| Fault {
            who: fault.who,
            what: Broke::Game(fault.what),
            lines: fault.lines.clone(),
        }));
    }

    fn order(&mut self, deal: &Deal) {
        let order = &deal.order;
        // Their own promises were spent on this, so they had said they would.
        let owed = order.issuer.is_some() && order.issuer == order.to;
        let kind = match (&order.keep, owed) {
            (Some(_), _) => Kind::Shelf,
            (None, true) => Kind::PayBack,
            (None, false) => Kind::Help,
        };
        let deed = |by, whom, outcome, at, line| Deed {
            by,
            whom: [whom].into(),
            kind,
            family: Arc::from(order.family.as_str()),
            outcome,
            times: 1,
            units: 0,
            at,
            line,
        };
        // Everybody can hand in a copy of an answer to an open request, so only the one that was thanked for is a deed.
        let helps = deal.helps.iter();
        for help in helps.filter(|help| order.to.is_some() || deal.thanked == Some(help.line)) {
            // Nobody answers a request before it is made.
            let at = help.at.max(order.at);
            let units = if order.keep.is_some() { 1 } else { help.units };
            let kept = deed(help.by, order.author, Outcome::Kept, at, help.line);
            self.add(Deed { units, ..kept });
            let asked = deed(order.author, help.by, Outcome::Kept, at, help.line);
            self.add(Deed {
                kind: Kind::Asked,
                ..asked
            });
        }
        // Slips on the way to an answer that holds are nobody's business, and neither is how often somebody tried.
        let mut slipped: BTreeSet<Key> = deal.helps.iter().map(|help| help.by).collect();
        for (who, line) in &deal.wrong {
            if slipped.insert(*who) {
                self.add(deed(*who, order.author, Outcome::Wrong, order.at, *line));
            }
        }
        let Some(to) = order.to else {
            return;
        };
        let over = |state: &State| matches!(state, State::Missed | State::Refused);
        if order.keep.is_some() {
            if let Some(asked) = lost_at(deal).and_then(|window| deal.asked.get(&window)) {
                let missed = Outcome::Missed;
                self.add(deed(to, order.author, missed, asked.at, asked.line));
            }
        } else if kind == Kind::PayBack && deal.covered && over(&deal.state) {
            // A request that left less than a day is no fair test. A plain no is an answer at any time.
            if deal.state == State::Refused || order.due - order.at >= DAY {
                let missed = Outcome::Missed;
                self.add(deed(to, order.author, missed, order.due, order.id));
            }
        }
    }

    /// What a key does for itself is nobody's business.
    fn add(&mut self, deed: Deed) {
        if deed.times > 0 && !deed.whom.contains(&deed.by) {
            self.deeds.push(deed);
        }
    }
}

/// `others` had an answer that is just as good in the same round.
fn card(terms: &Terms, by: Key, (from, to): (u64, u64), others: usize, at: u64, line: Ref) -> Find {
    let mut text = if terms.play == Play::Duel {
        "Settled it. One answer was enough, and anybody can check it again.".to_owned()
    } else {
        format!("Moved the record from {from} to {to}.")
    };
    match others {
        0 => {}
        1 => text += " One other key did the same in that round.",
        _ => text += &format!(" {others} other keys did the same in that round."),
    }
    Find {
        by,
        host: terms.host,
        game: terms.id,
        line,
        title: terms.title.clone(),
        text,
        at,
    }
}

/// Skipped questions in a row after which a keeper may have given the space away: one to notice the silence, and one
/// that `credit::Task::Stop` asks a keeper to wait.
const SILENCE: u64 = 2;

/// The window in which a keeper who had taken a file in could not show it any more. Whoever gave a right answer after
/// its time still had the file, and maybe the question came too late. That never shows in public, so a keeper who had to
/// answer late as often in a row may stop as well.
///
/// One lost file is one broken promise, however many questions it fails, and an owner who asks with old dates cannot
/// make more of it either. Nobody is blamed whose owner had been silent before.
fn lost_at(deal: &Deal) -> Option<u64> {
    // The keeper showed the file before window 0.
    let mut since = 0;
    for (window, state) in &deal.windows {
        match state {
            State::Done => since = window + 1,
            State::Missed if deal.late.contains(window) => {}
            State::Missed | State::Refused if window - since < SILENCE => return Some(*window),
            _ => {}
        }
    }
    None
}

/// Everybody who stamped a line of this round before it was over.
fn stamped(facts: &Facts, n: u64, first: &Ref, due: u64) -> BTreeSet<Key> {
    fn lines<K, T>(table: &Table<K, T>, n: u64) -> impl Iterator<Item = Ref> + '_ {
        let line = |said: &Said<T>| said.mark.id;
        let rows = table.get(&n).into_iter().flatten();
        rows.flat_map(move |(_, lines)| lines.iter().map(line))
    }
    lines(&facts.asks, n)
        .chain(lines(&facts.results, n))
        .chain(lines(&facts.seals, n))
        .chain(lines(&facts.opened, n))
        .chain(lines(&facts.drops, n))
        .chain([*first])
        .filter_map(|line| facts.stamps.get(&line))
        .flatten()
        .filter(|mark| mark.at < due)
        .map(|mark| mark.by)
        .collect()
}

// --- track record --------------------------------------------------------------------------------------------------

/// Whoever looks, and whom they know. "Know" is the reader's own word, like their vouches or their list of friends. It
/// must never include people who are only known to somebody else.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    pub me: Key,
    pub knows: &'a BTreeSet<Key>,
}

impl Reader<'_> {
    fn knows(&self, who: &Key) -> bool {
        *who == self.me || self.knows.contains(who)
    }

    /// Your own deeds are your own memory. Those of others count only as far as people you know can speak for them.
    fn counts(&self, by: Key, whom: &[Key]) -> bool {
        by == self.me || whom.iter().any(|whom| self.knows(whom))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    pub kept: u64,
    pub missed: u64,
    pub wrong: u64,
}

impl Tally {
    fn add(&mut self, other: Self) {
        self.kept = self.kept.saturating_add(other.kept);
        self.missed = self.missed.saturating_add(other.missed);
        self.wrong = self.wrong.saturating_add(other.wrong);
    }
}

/// One kind of work of one person.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    /// For people the reader knows, or anything the reader did.
    pub counts: Tally,
    /// For strangers, who may all be one person. Show it apart from the other, or not at all.
    pub others: Tally,
    /// The people it was for whom the reader knows, and the others.
    pub known: BTreeSet<Key>,
    pub unknown: BTreeSet<Key>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Record {
    pub rows: BTreeMap<Kind, Row>,
    pub faults: Vec<Fault>,
}

impl Record {
    /// All kinds of work together, as far as it counts for the reader.
    #[must_use]
    pub fn total(&self) -> Tally {
        self.rows.values().fold(Tally::default(), |mut sum, row| {
            sum.add(row.counts);
            sum
        })
    }
}

/// The track record of everybody who has one, as this reader sees it.
#[must_use]
pub fn records(deeds: &Deeds, reader: &Reader<'_>) -> BTreeMap<Key, Record> {
    let mut out: BTreeMap<Key, Record> = BTreeMap::new();
    for deed in deeds.deeds.iter().filter(|deed| deed.kind != Kind::Asked) {
        let row = out.entry(deed.by).or_default();
        let row = row.rows.entry(deed.kind).or_default();
        for whom in deed.whom.iter() {
            let side = if reader.knows(whom) {
                &mut row.known
            } else {
                &mut row.unknown
            };
            side.insert(*whom);
        }
        let mut one = Tally::default();
        *match deed.outcome {
            Outcome::Kept => &mut one.kept,
            Outcome::Missed => &mut one.missed,
            Outcome::Wrong => &mut one.wrong,
        } = deed.times;
        if reader.counts(deed.by, &deed.whom) {
            row.counts.add(one);
        } else {
            row.others.add(one);
        }
    }
    for fault in &deeds.faults {
        let record = out.entry(fault.who).or_default();
        record.faults.push(fault.clone());
    }
    out
}

// --- experience ----------------------------------------------------------------------------------------------------

/// Points for doing something `have` times: one for the first time and one for every doubling. A thousand times is
/// worth ten points, so trying something new beats doing more of the same, and nobody gains by leaving a machine on.
#[must_use]
pub const fn marks(have: u64) -> u64 {
    match have.checked_ilog2() {
        Some(doublings) => doublings as u64 + 1,
        None => 0,
    }
}

/// How often it takes for the next point.
#[must_use]
pub const fn next_mark(have: u64) -> u64 {
    if have > MAX_INT / 2 {
        MAX_INT
    } else {
        (have + 1).next_power_of_two()
    }
}

/// From the first swim to knowing the whole lake.
pub const LEVELS: [&str; 12] = [
    "Cygnet",
    "Paddler",
    "Reed Scout",
    "Fledgling",
    "Glider",
    "Far Flyer",
    "Wayfinder",
    "Lookout",
    "Nest Builder",
    "Flock Guide",
    "Lake Keeper",
    "Grand Swan",
];

/// Experience at which a level begins, from level 1 up: 0, 2, 6, 12, 20 and so on to 132.
///
/// The first step takes two points, so one useful evening is a step. Each later step takes two more than the one before,
/// because a person who stays finds more to do. New kinds of work and doublings become rare in time, but every week of
/// helping is a point, so the last and longest step takes at most 22 weeks, and no level is out of reach for a small
/// computer. Weeks alone lead to the top in two and a half years.
#[must_use]
pub const fn needs(level: u64) -> u64 {
    level * level.saturating_sub(1)
}

/// 1 to 12.
#[must_use]
pub fn level(experience: u64) -> u64 {
    (1..LEVELS.len() as u64)
        .take_while(|level| needs(level + 1) <= experience)
        .count() as u64
        + 1
}

/// Harder tools that the page brings out after some practice, so that the first screens stay simple. This is a matter
/// of looks only: no rule asks for a level, and the page can show any of them earlier to whoever looks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    /// Post a problem of your own. After one useful evening, a person knows what others will make of it.
    Post,
    /// Propose a circle of debts. It needs promises first, and those take a few swaps.
    Circle,
    /// Write programs for the Level Field.
    Program,
}

impl Tool {
    #[must_use]
    pub const fn level(self) -> u64 {
        match self {
            Self::Post => 2,
            Self::Circle => 3,
            Self::Program => 4,
        }
    }
}

const WEEK: u64 = 7 * DAY;
/// Half a year fits on a screen.
const SHOWN_WEEKS: u64 = 26;
/// Helping in `GLOW` of the last `GLOW_OF` weeks keeps the glow, so every second week is enough and a holiday costs
/// nothing for good.
const GLOW: usize = 2;
const GLOW_OF: u64 = 4;
/// Things still ahead that are shown at once. More would be a wall of zeros.
const HINTS: usize = 2;
/// The kind of puzzle that is counted apart from the others.
pub const SECOND_LOOK: &str = "second-look";

/// The number of a week that begins on a Monday. The first of January 1970 was a Thursday.
fn week(at: u64) -> u64 {
    (at + 3 * DAY) / WEEK
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Practice {
    pub id: &'static str,
    pub title: &'static str,
    pub text: &'static str,
    pub have: u64,
    pub next: u64,
    pub at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub skill: &'static str,
    pub kept: u64,
    /// Broken promises and answers that failed the check.
    pub missed: u64,
    pub faults: u64,
    pub known: u64,
    pub unknown: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Week {
    pub start: u64,
    pub helped: bool,
    pub units: u64,
}

/// Everything about one person that a page shows, as one reader sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Portrait {
    pub level: u64,
    pub level_name: &'static str,
    pub experience: u64,
    /// Where the next level begins. At the last level, what there is.
    pub next: u64,
    /// Weeks with something done for somebody else. It only ever goes up.
    pub weeks_helped: u64,
    pub glow: bool,
    /// Latest first, then something new to try.
    pub practice: Vec<Practice>,
    pub record: Vec<Skill>,
    /// Latest first.
    pub finds: Vec<Find>,
    /// The last 26, oldest first.
    pub weeks: Vec<Week>,
}

/// (id, title, what it says, the kinds of work it counts), easiest first.
const PRACTICE: [(&str, &str, &str, &[Kind]); 11] = [
    (
        "hand",
        "Solved by hand",
        "Puzzles without a computer's help.",
        &[],
    ),
    (
        "look",
        "Took a second look",
        "You said how sure you were, then looked.",
        &[],
    ),
    (
        "checked",
        "Covered new ground",
        "Pieces of a Frontier that your computer worked out, and that held.",
        &[Kind::Frontier],
    ),
    (
        "helped",
        "Lent a hand",
        "Requests you answered, and promises you kept.",
        &[Kind::Help, Kind::PayBack],
    ),
    (
        "asked",
        "Asked for help",
        "Somebody answered your question.",
        &[Kind::Asked],
    ),
    (
        "host",
        "Posted a problem",
        "Rounds in which others worked on something you asked.",
        &[Kind::Host],
    ),
    (
        "kept",
        "Kept a file safe",
        "Times you showed that a file was still there.",
        &[Kind::Shelf],
    ),
    (
        "witness",
        "Was a witness",
        "Rounds you watched over, so that nobody could cheat.",
        &[Kind::Witness],
    ),
    (
        "record",
        "Beat a record",
        "Answers that were better than anything known before.",
        &[Kind::RecordRun],
    ),
    (
        "settled",
        "Settled a claim",
        "Claims you proved, or broke with a single case.",
        &[Kind::BreakIt],
    ),
    (
        "field",
        "Raced on equal terms",
        "Programs of yours that ran on the Level Field.",
        &[Kind::LevelField],
    ),
];

/// What `reader` can say about `who` at `now`.
///
/// `by_hand` counts puzzles solved by hand, by kind. Only their owner's computer knows them, so they are ignored when
/// somebody else looks. Dates after `now` are left out until their time has come.
#[must_use]
pub fn portrait(
    deeds: &Deeds,
    by_hand: &BTreeMap<String, u64>,
    who: Key,
    reader: &Reader<'_>,
    now: u64,
) -> Portrait {
    let own = who == reader.me;
    let mine = deeds
        .deeds
        .iter()
        .filter(|deed| deed.by == who && deed.outcome == Outcome::Kept && deed.at <= now)
        .filter(|deed| reader.counts(who, &deed.whom));
    let (mut done, mut families) = (BTreeMap::new(), BTreeMap::new());
    let mut weeks: BTreeMap<u64, u64> = BTreeMap::new();
    for deed in mine {
        // Deeds are sorted by date, so the last one wins.
        let (count, at) = done.entry(deed.kind).or_insert((0_u64, 0));
        (*count, *at) = (count.saturating_add(deed.times), deed.at);
        families.entry(&*deed.family).or_insert(deed.at);
        if deed.kind != Kind::Asked {
            let units = weeks.entry(week(deed.at)).or_default();
            *units = units.saturating_add(deed.units).min(MAX_INT);
        }
    }
    let hand: BTreeMap<&str, u64> = by_hand
        .iter()
        .filter(|(_, count)| own && **count > 0)
        .map(|(kind, count)| (kind.as_str(), *count))
        .collect();
    let practice = practices(&done, &families, &hand, own);
    let weeks_helped = weeks.len() as u64;
    let experience = practice
        .iter()
        .fold(weeks_helped, |sum, row| sum + marks(row.have));
    let level = level(experience);
    let this = week(now);
    let recent = |span: u64| (this + 1).saturating_sub(span)..=this;
    let mut finds: Vec<Find> = deeds
        .finds
        .iter()
        .filter(|find| find.by == who && find.at <= now && reader.counts(who, &[find.host]))
        .cloned()
        .collect();
    finds.sort_unstable_by_key(|find| (std::cmp::Reverse(find.at), find.game));
    Portrait {
        level,
        level_name: LEVELS[level as usize - 1],
        experience,
        next: if level < LEVELS.len() as u64 {
            needs(level + 1)
        } else {
            experience
        },
        weeks_helped,
        glow: weeks.range(recent(GLOW_OF)).count() >= GLOW,
        practice: if experience == 0 {
            Vec::new()
        } else {
            practice
        },
        record: skills(records(deeds, reader).remove(&who).unwrap_or_default()),
        finds,
        weeks: recent(SHOWN_WEEKS)
            .map(|number| Week {
                start: (number * WEEK).saturating_sub(3 * DAY),
                helped: weeks.contains_key(&number),
                units: weeks.get(&number).copied().unwrap_or(0),
            })
            .collect(),
    }
}

fn practices(
    done: &BTreeMap<Kind, (u64, u64)>,
    families: &BTreeMap<&str, u64>,
    by_hand: &BTreeMap<&str, u64>,
    own: bool,
) -> Vec<Practice> {
    let look = by_hand.get(SECOND_LOOK).copied().unwrap_or(0);
    let row = |id, title, text, have, at| Practice {
        id,
        title,
        text,
        have,
        next: next_mark(have),
        at,
    };
    let kinds = (families.len() + by_hand.len()) as u64;
    let first = row(
        "new",
        "Tried something new",
        "Different kinds of problems you have had a hand in.",
        kinds,
        families.values().max().copied(),
    );
    let rest = PRACTICE.iter().map(|(id, title, text, kinds)| {
        let of = kinds.iter().filter_map(|kind| done.get(kind));
        let have = match *id {
            "look" => look,
            "hand" => {
                by_hand
                    .values()
                    .fold(0, |sum: u64, n| sum.saturating_add(*n))
                    - look
            }
            _ => of
                .clone()
                .fold(0, |sum: u64, (n, _)| sum.saturating_add(*n)),
        };
        row(id, title, text, have, of.map(|(_, at)| *at).max())
    });
    let (mut out, ahead): (Vec<_>, Vec<_>) = [first]
        .into_iter()
        .chain(rest)
        .partition(|row| row.have > 0);
    // The sort keeps the order of the list for things without a date.
    out.sort_by_key(|row| std::cmp::Reverse(row.at));
    if own {
        out.extend(ahead.into_iter().take(HINTS));
    }
    out
}

fn skills(record: Record) -> Vec<Skill> {
    let faults = |of: fn(&Broke) -> bool| {
        let mine = record.faults.iter().filter(|fault| of(&fault.what));
        mine.count() as u64
    };
    let (hosting, stories) = (
        faults(|what| matches!(what, Broke::Game(_))),
        faults(|what| matches!(what, Broke::Swap(_))),
    );
    let mut rows = record.rows;
    if hosting > 0 {
        rows.entry(Kind::Host).or_default();
    }
    let mut out: Vec<Skill> = rows
        .into_iter()
        .map(|(kind, row)| Skill {
            skill: kind.title(),
            kept: row.counts.kept,
            missed: row.counts.missed.saturating_add(row.counts.wrong),
            faults: if kind == Kind::Host { hosting } else { 0 },
            known: row.known.len() as u64,
            unknown: row.unknown.len() as u64,
        })
        .collect();
    if stories > 0 {
        out.push(Skill {
            skill: "Telling one story",
            kept: 0,
            missed: 0,
            faults: stories,
            known: 0,
            unknown: 0,
        });
    }
    out
}

impl Portrait {
    /// Units in the last four weeks, and in the four before them: the one rival who is always your size.
    #[must_use]
    pub fn past(&self) -> (u64, u64) {
        let sum = |weeks: &[Week]| weeks.iter().fold(0, |sum: u64, week| sum + week.units);
        let (older, recent) = self
            .weeks
            .split_at(self.weeks.len().saturating_sub(GLOW_OF as usize));
        let before = older.len().saturating_sub(GLOW_OF as usize);
        (sum(recent), sum(&older[before..]))
    }

    /// The short part of it, for wherever a person is shown.
    #[must_use]
    pub fn brief(&self) -> Json {
        object! {
            "level" => self.level, "level_name" => self.level_name, "xp" => self.experience, "xp_next" => self.next,
            "weeks" => self.weeks_helped, "glow" => self.glow,
        }
    }

    /// The parts of the page about a person: `experience`, `record`, `finds` and `weeks`.
    #[must_use]
    pub fn json(&self) -> Json {
        let practice = self.practice.iter().map(|row| {
            object! {
                "id" => row.id, "title" => row.title, "text" => row.text, "have" => row.have, "next" => row.next,
                "at" => row.at,
            }
        });
        let record = self.record.iter().map(|row| {
            object! {
                "skill" => row.skill, "kept" => row.kept, "missed" => row.missed, "faults" => row.faults,
                "known" => row.known, "unknown" => row.unknown,
            }
        });
        let finds = self.finds.iter().map(|find| {
            object! {
                "ref" => find.game, "title" => find.title.as_str(), "text" => find.text.as_str(), "at" => find.at,
                "claim" => Json::Null,
            }
        });
        let weeks = self.weeks.iter().map(
            |week| object! {"start" => week.start, "helped" => week.helped, "units" => week.units},
        );
        object! {
            "experience" => practice.collect::<Vec<_>>(), "record" => record.collect::<Vec<_>>(),
            "finds" => finds.collect::<Vec<_>>(), "weeks" => weeks.collect::<Vec<_>>(),
        }
    }
}

// --- boards --------------------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// Counted from 1. Equal amounts share a place.
    pub place: u64,
    pub who: Key,
    pub amount: u64,
}

/// `me`, up to `around` people above and as many below. The top is never shown unless it is near, because looking at
/// stars makes people stop. Somebody who is not on the board sees its end, where they would come in.
#[must_use]
pub fn neighbours(amounts: &BTreeMap<Key, u64>, me: Key, around: usize) -> Vec<Place> {
    let mut rows: Vec<(Key, u64)> = amounts
        .iter()
        .map(|(who, amount)| (*who, *amount))
        .collect();
    // Among equals I come first, so nobody seems to be ahead of me who is not.
    rows.sort_by_key(|(who, amount)| (std::cmp::Reverse(*amount), *who != me, *who));
    let at = rows.iter().position(|(who, _)| *who == me);
    let at = at.unwrap_or(rows.len());
    let to = (at + around + 1).min(rows.len());
    let place = |amount: u64| rows.partition_point(|row| row.1 > amount) as u64 + 1;
    rows[at.saturating_sub(around)..to]
        .iter()
        .map(|(who, amount)| Place {
            place: place(*amount),
            who: *who,
            amount: *amount,
        })
        .collect()
}

// --- how sure to be ------------------------------------------------------------------------------------------------

/// The most one judgement can score.
pub const FULL: u64 = SURE * SURE;
/// Percent, because people know it and a finer scale would only pretend to be more exact.
const SURE: u64 = 100;

/// Points for saying "I am `sure` percent sure that this is right". The square of the miss is taken off, so whoever says
/// what they really believe can expect the most, and being sure and wrong costs everything. "I can't tell" gives three
/// quarters.
pub fn points(sure: u64, right: bool) -> Result<u64> {
    if sure > SURE {
        return bad("how sure you are goes from 0 to 100");
    }
    let miss = if right { SURE - sure } else { sure };
    Ok(FULL - miss * miss)
}

/// A whole desk, out of 100, for the screen.
#[must_use]
pub fn score(judgements: &[(u64, bool)]) -> u64 {
    let all = judgements
        .iter()
        .map(|(sure, right)| points((*sure).min(SURE), *right).unwrap_or(0));
    all.sum::<u64>() * SURE / (FULL * judgements.len().max(1) as u64)
}

/// Judgements of about the same confidence: how sure they were, and how often they were right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sureness {
    pub count: u64,
    /// Percent, on average.
    pub said: u64,
    /// Percent of them that were right.
    pub right: u64,
}

/// The last number of each group: surely wrong, probably wrong, can't tell, probably right, surely right.
const GROUPS: [u64; 5] = [9, 39, 60, 90, SURE];

/// How well a person knows what they know. Groups without a judgement are left out.
#[must_use]
pub fn calibration(judgements: &[(u64, bool)]) -> Vec<Sureness> {
    let mut sums = [(0, 0, 0); GROUPS.len()];
    for (sure, right) in judgements {
        let sure = (*sure).min(SURE);
        let sum = &mut sums[GROUPS.partition_point(|last| *last < sure)];
        *sum = (sum.0 + 1, sum.1 + sure, sum.2 + u64::from(*right));
    }
    // Rounded to the nearest whole percent.
    let mean = |sum: u64, count: u64| (2 * sum + count) / (2 * count);
    sums.into_iter()
        .filter(|(count, _, _)| *count > 0)
        .map(|(count, said, right)| Sureness {
            count,
            said: mean(said, count),
            right: mean(right * SURE, count),
        })
        .collect()
}
