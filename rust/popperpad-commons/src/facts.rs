//! What a reader knows about one game, sorted by what the rules ask for.
//!
//! A line "arrived" when the host or a named witness stamped it in time. The game model in `rust/popperpad-models`
//! shows why the witness is needed: a host alone could deny that an opened answer ever came.

use crate::entry::{told_two_stories, Entry};
use crate::name::{bytes32, Key, Ref};
use crate::seed::Bytes;
use crate::terms::{self, Terms};
use crate::value::{key, reference, uint, Fields};
use popperpad_core::{Json, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// More shards than one person can ask for in a round.
pub const MAX_ASK: u64 = 1 << 20;

/// What a reader has besides the lines: the bytes they name, and the checkers.
pub trait World {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>>;
    /// Checked units of one shard, or the score of a sealed answer. An error for a wrong answer.
    fn score(
        &self,
        terms: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        seed: Option<&Bytes>,
    ) -> Result<u64>;
    /// The first line that is missing here on the way back from a line through its author's diary, if any is. Asked only
    /// before somebody is blamed for a page that rests on that line.
    fn gap(&self, line: &Ref) -> Option<Ref>;
}

/// The moments of one round. Every interval includes its start and excludes its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub asks_from: u64,
    pub start: u64,
    /// Requests or sealed answers have to arrive before this.
    pub close: u64,
    /// Most witnesses have to see the first page before this. Sealed with a draw, it is the middle of the time until
    /// `drop`, so that everybody who has to drop a value after that can still be confirmed by others. Dealt, it is a
    /// quarter of the time to work: whoever hears of their work at that moment still has three quarters of it.
    pub shown: u64,
    /// Sealed: pledged values have to arrive before this, and answers open from here on.
    pub drop: u64,
    /// Results or opened answers have to arrive before this.
    pub due: u64,
}

#[must_use]
pub fn window(terms: &Terms, n: u64) -> Window {
    let clock = terms.clock;
    if terms.dealt() {
        let start = clock.opens + n * clock.work;
        let asks_from = start.saturating_sub(clock.ask);
        return Window {
            asks_from,
            start,
            close: start,
            shown: start + clock.work.div_ceil(4),
            drop: start,
            due: start + clock.work + clock.open,
        };
    }
    let start = clock.opens + n * (clock.work + clock.ask + clock.open);
    let (close, drop) = (start + clock.work, start + clock.work + clock.ask);
    Window {
        asks_from: start,
        start,
        close,
        shown: drop - if terms.drawn() { clock.ask / 2 } else { 0 },
        drop,
        due: close + clock.ask + clock.open,
    }
}

/// The round whose work is under way, if the game is between its start and its end.
#[must_use]
pub fn round_at(terms: &Terms, now: u64) -> Option<u64> {
    let clock = terms.clock;
    let length = if terms.dealt() {
        clock.work
    } else {
        clock.work + clock.ask + clock.open
    };
    now.checked_sub(clock.opens)
        .map(|since| since / length)
        .filter(|n| *n < clock.rounds)
}

/// Where a line stands: its name, whose it is, its number and its date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mark {
    pub id: Ref,
    pub by: Key,
    pub seq: u64,
    pub at: u64,
}

/// A line of this game and what it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Said<T> {
    pub mark: Mark,
    pub what: T,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seal {
    pub round: u64,
    pub commit: Ref,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    pub answer: Ref,
    pub salt: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Deal,
    Lock,
    Settle,
}

/// By round, then by place: whatever has room for one line of a page. Several lines can compete for a place, because
/// people change their minds and a key can tell two stories. They are in the order of their numbers.
pub type Table<K, T> = BTreeMap<u64, BTreeMap<K, Vec<Said<T>>>>;

/// Everything a reader knows about one game, indexed. Build it with [`gather`].
#[derive(Debug, Clone)]
pub struct Facts {
    pub terms: Terms,
    /// Every valid line of this game.
    pub lines: BTreeMap<Ref, Mark>,
    /// Which stampers stamped a line, and when.
    pub stamps: BTreeMap<Ref, Vec<Mark>>,
    /// Lines that a stamp names and that are not here.
    pub lacking: BTreeSet<Ref>,
    /// The last line of each stamper.
    pub heads: BTreeMap<Key, Mark>,
    /// When each stamper wrote something.
    pub wrote: BTreeMap<Key, BTreeSet<u64>>,
    /// Stampers who told two stories. Their word proves nothing.
    pub split: BTreeSet<Key>,
    /// Shards wanted.
    pub asks: Table<Key, u64>,
    /// The answer to one shard.
    pub results: Table<(Key, u64), Ref>,
    pub seals: Table<Key, Seal>,
    pub sealed: BTreeMap<Ref, Said<Seal>>,
    /// By (player, seal).
    pub opened: Table<(Key, Ref), Opened>,
    /// The rounds in which somebody opened a seal.
    pub opened_in: BTreeMap<(Key, Ref), BTreeSet<u64>>,
    pub drops: Table<Key, Bytes>,
    pub pledges: BTreeMap<Key, Vec<Said<Bytes>>>,
    /// The pages of the host.
    pub host: BTreeMap<(Step, u64), Said<Ref>>,
    /// (who vouched, for whom) -> when they first did.
    pub vouches: BTreeMap<(Key, Key), Mark>,
    /// Settlements by hosts the terms honor: line -> page.
    pub outside: BTreeMap<Ref, (Ref, u64)>,
    /// Everybody known to have told two stories. `split` has only those who stamp.
    pub forked: BTreeSet<Key>,
    /// Every vouch: who wrote the line, and for whom.
    pub vouched: BTreeMap<Ref, (Key, Key)>,
}

/// Index the lines of one game. Their order does not matter. Lines that say nothing valid are ignored.
///
/// Give it every line that names the game, the vouches between its players and the settlements of the hosts it honors,
/// and of each feed everything up to some number. `split` holds the keys that are known to have told two stories.
#[must_use]
pub fn gather<'a>(
    terms: Terms,
    entries: impl IntoIterator<Item = &'a Entry>,
    split: &BTreeSet<Key>,
) -> Facts {
    let (stampers, honors) = (terms.stampers(), terms.honors.clone());
    let game = Json::from(terms.id);
    let mut facts = Facts {
        terms,
        lines: BTreeMap::new(),
        stamps: BTreeMap::new(),
        lacking: BTreeSet::new(),
        heads: BTreeMap::new(),
        wrote: BTreeMap::new(),
        split: split.intersection(&stampers).copied().collect(),
        asks: BTreeMap::new(),
        results: BTreeMap::new(),
        seals: BTreeMap::new(),
        sealed: BTreeMap::new(),
        opened: BTreeMap::new(),
        opened_in: BTreeMap::new(),
        drops: BTreeMap::new(),
        pledges: BTreeMap::new(),
        host: BTreeMap::new(),
        vouches: BTreeMap::new(),
        outside: BTreeMap::new(),
        forked: split.clone(),
        vouched: BTreeMap::new(),
    };
    let entries: Vec<&Entry> = entries.into_iter().collect();
    // The checked work that earns a seat in each frontier of a host these terms honor. Their units differ, so work there
    // counts by the measure of that frontier.
    let bars: BTreeMap<Ref, u64> = entries
        .iter()
        .filter(|entry| entry.kind == "game" && honors.contains(&entry.feed))
        .filter_map(|entry| terms::read(entry).ok())
        .filter(Terms::dealt)
        .map(|terms| (terms.id, terms.bar))
        .collect();
    let mut feeds: BTreeMap<Key, Vec<&Entry>> = BTreeMap::new();
    for entry in entries {
        if entry.kind == "vouch" {
            if let Some(Ok(guest)) = entry.body.get("key").map(key) {
                let mark = Mark {
                    id: entry.id,
                    by: entry.feed,
                    seq: entry.seq,
                    at: entry.at,
                };
                facts.vouched.insert(entry.id, (entry.feed, guest));
                let first = facts.vouches.entry((entry.feed, guest)).or_insert(mark);
                if (mark.at, mark.id) < (first.at, first.id) {
                    *first = mark;
                }
            }
        }
        if entry.kind == "settle" && honors.contains(&entry.feed) {
            let named = |name| entry.body.get(name).and_then(|line| reference(line).ok());
            let bar = named("game").and_then(|game| bars.get(&game));
            if let (Some(page), Some(bar)) = (named("page"), bar) {
                facts.outside.insert(entry.id, (page, *bar));
            }
        }
        if entry.body.get("game") == Some(&game) && !facts.lines.contains_key(&entry.id) {
            // A line that breaks the form says nothing, as if it had not been written.
            if facts.add(entry, &stampers).is_ok() && stampers.contains(&entry.feed) {
                feeds.entry(entry.feed).or_default().push(entry);
            }
        }
    }
    for (who, mut lines) in feeds {
        lines.sort_unstable_by_key(|line| (line.seq, line.id));
        if lines
            .windows(2)
            .any(|pair| told_two_stories(pair[0], pair[1]))
        {
            facts.split.insert(who);
        }
    }
    facts.in_order();
    facts
}

fn sort<K: Ord, T>(table: &mut Table<K, T>) {
    for lines in table.values_mut().flat_map(BTreeMap::values_mut) {
        lines.sort_unstable_by_key(|said| (said.mark.seq, said.mark.id));
    }
}

fn put<K: Ord, T>(table: &mut Table<K, T>, n: u64, place: K, mark: Mark, what: T) {
    let place = table.entry(n).or_default().entry(place).or_default();
    place.push(Said { mark, what });
}

impl Facts {
    fn add(&mut self, entry: &Entry, stampers: &BTreeSet<Key>) -> Result<()> {
        let (by, body) = (entry.feed, &entry.body);
        let mark = Mark {
            id: entry.id,
            by,
            seq: entry.seq,
            at: entry.at,
        };
        let last = self.terms.clock.rounds - 1;
        let round = |fields: &Fields<'_>| uint(fields.at("round"), last);
        let bytes = |fields: &Fields<'_>, name| bytes32(fields.at(name).as_str().unwrap_or(""));
        match entry.kind.as_str() {
            "ask" => {
                let said = Fields::of(body, &["game", "round", "units"], "ask")?;
                let units = said.between("units", 1, MAX_ASK)?;
                put(&mut self.asks, round(&said)?, by, mark, units);
            }
            "result" => {
                let said = Fields::of(body, &["game", "round", "shard", "answer"], "result")?;
                let (shard, answer) = (said.uint("shard")?, said.reference("answer")?);
                put(&mut self.results, round(&said)?, (by, shard), mark, answer);
            }
            "seal" => {
                let said = Fields::of(body, &["game", "round", "commit"], "seal")?;
                let (round, commit) = (round(&said)?, said.reference("commit")?);
                let what = Seal { round, commit };
                put(&mut self.seals, round, by, mark, what);
                self.sealed.insert(entry.id, Said { mark, what });
            }
            "open" => {
                let said = Fields::of(body, &["game", "round", "seal", "answer", "salt"], "open")?;
                let what = Opened {
                    answer: said.reference("answer")?,
                    salt: bytes(&said, "salt")?,
                };
                let place = (by, said.reference("seal")?);
                let round = round(&said)?;
                put(&mut self.opened, round, place, mark, what);
                self.opened_in.entry(place).or_default().insert(round);
            }
            kind @ ("deal" | "lock" | "settle") if by == self.terms.host => {
                let said = Fields::of(body, &["game", "round", "page"], kind)?;
                let step = match kind {
                    "deal" => Step::Deal,
                    "lock" => Step::Lock,
                    _ => Step::Settle,
                };
                let (place, what) = ((step, round(&said)?), said.reference("page")?);
                let first = self.host.entry(place).or_insert(Said { mark, what });
                if (mark.seq, mark.id) < (first.mark.seq, first.mark.id) {
                    *first = Said { mark, what };
                }
            }
            "pledge" if self.terms.drawn() && self.terms.witnesses.contains(&by) => {
                let said = Fields::of(body, &["game", "top"], "pledge")?;
                let what = bytes(&said, "top")?;
                if entry.at < self.terms.clock.opens {
                    let mine = self.pledges.entry(by).or_default();
                    mine.push(Said { mark, what });
                }
            }
            "drop" if self.terms.drawn() && self.terms.witnesses.contains(&by) => {
                let said = Fields::of(body, &["game", "round", "value"], "drop")?;
                let value = bytes(&said, "value")?;
                put(&mut self.drops, round(&said)?, by, mark, value);
            }
            "stamp" if stampers.contains(&by) => {
                let said = Fields::of(body, &["game", "seen"], "stamp")?;
                let seen = said.list("seen")?.iter().map(reference);
                for line in seen.collect::<Result<BTreeSet<_>>>()? {
                    self.stamps.entry(line).or_default().push(mark);
                }
            }
            _ => return Ok(()),
        }
        self.lines.insert(entry.id, mark);
        if stampers.contains(&by) {
            self.wrote.entry(by).or_default().insert(mark.at);
            let head = self.heads.entry(by).or_insert(mark);
            if (head.at, head.seq, head.id) < (mark.at, mark.seq, mark.id) {
                *head = mark;
            }
        }
        Ok(())
    }

    fn in_order(&mut self) {
        sort(&mut self.asks);
        sort(&mut self.results);
        sort(&mut self.seals);
        sort(&mut self.opened);
        sort(&mut self.drops);
        for pledges in self.pledges.values_mut() {
            pledges.sort_unstable_by_key(|said| (said.mark.seq, said.mark.id));
        }
        for marks in self.stamps.values_mut() {
            marks.sort_unstable();
        }
        let here = &self.lines;
        let absent = self.stamps.keys().filter(|line| !here.contains_key(line));
        self.lacking = absent.copied().collect();
    }

    /// Two people know each other when each has vouched for the other. One side alone could put a stranger on a
    /// crowded seat.
    #[must_use]
    pub fn invited(&self, guest: Key, by: Key) -> bool {
        self.vouches.contains_key(&(by, guest)) && self.vouches.contains_key(&(guest, by))
    }
}

// --- how much of the record a page rests on -------------------------------------------------------------------------

/// The last line of each witness that a page was based on: its number and its name. Time never runs backwards in a
/// feed, so once a witness has a line dated at or after a deadline, no stamp from before it can still turn up.
pub type Upto = BTreeMap<Key, (u64, Ref)>;

/// The stamps a page rests on: those of the witnesses up to a line of each, and the host's own from before the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    pub upto: Upto,
    /// The number of the page's own line.
    pub own: u64,
}

/// Whether most witnesses saw a lock before anybody opened an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// They did. Without that, a host could show the lock too late for others to open, or add a copy of an answer it
    /// has already read.
    InTime,
    /// So many witnesses are past the moment without having seen it that it can never have been most of them.
    Late,
    /// Too few witnesses have been heard to say either.
    Unclear,
}

impl Facts {
    /// All that this reader has. A witness who told two stories is treated as one who sleeps.
    #[must_use]
    pub fn everything(&self) -> Reach {
        let honest = |(who, _): &(&Key, &Mark)| {
            self.terms.witnesses.contains(who) && !self.split.contains(who)
        };
        let heads = self.heads.iter().filter(honest);
        Reach {
            upto: heads
                .map(|(who, last)| (*who, (last.seq, last.id)))
                .collect(),
            own: u64::MAX,
        }
    }

    #[must_use]
    pub fn covers(&self, stamp: &Mark, reach: &Reach) -> bool {
        if stamp.by == self.terms.host {
            return stamp.seq < reach.own;
        }
        let last = reach.upto.get(&stamp.by);
        last.is_some_and(|(last, _)| stamp.seq <= *last)
    }

    /// Who stamped this line before a moment, among the stamps a page rests on. A name can come twice.
    pub fn stamped<'a>(
        &'a self,
        line: &Ref,
        before: u64,
        reach: &'a Reach,
    ) -> impl Iterator<Item = Key> + 'a {
        let stamps = self.stamps.get(line).into_iter().flatten();
        stamps
            .filter(move |mark| mark.at < before && self.covers(mark, reach))
            .map(|mark| mark.by)
    }

    #[must_use]
    pub fn arrived(&self, line: &Ref, before: u64, reach: &Reach) -> bool {
        self.stamped(line, before, reach).next().is_some()
    }

    /// Whether the lines of a witness that a page rests on go as far as a moment.
    #[must_use]
    pub fn past(&self, who: &Key, moment: u64, reach: &Reach) -> bool {
        let last = reach.upto.get(who).and_then(|(_, id)| self.lines.get(id));
        last.is_some_and(|mark| mark.at >= moment)
    }

    /// Whether a page may say what had not arrived by a moment.
    ///
    /// It has to rest on more than half of the witnesses beyond that moment. An honest majority shares at least one
    /// honest witness with them, and that one stamped whatever it saw in time. So nobody can pass something over by
    /// not having heard of it, and an honest host never has to wait for a witness who is asleep.
    #[must_use]
    pub fn quorum(&self, moment: u64, reach: &Reach) -> bool {
        let witnesses = &self.terms.witnesses;
        let past = witnesses.iter().filter(|who| self.past(who, moment, reach));
        witnesses.is_empty() || past.count() >= self.terms.most()
    }

    #[must_use]
    pub fn shown(&self, lock: &Ref, before: u64, reach: &Reach) -> Shown {
        self.shown_to(&self.stamped(lock, before, reach).collect(), before, reach)
    }

    /// The same if nobody believes a witness who told two stories. Somebody may have been shown the story without the
    /// stamp only, so a page can say that the lock was not seen, unless an answer was opened under it.
    #[must_use]
    pub fn doubted(&self, lock: &Ref, before: u64, reach: &Reach) -> Shown {
        let seen = self.stamped(lock, before, reach);
        let seen = seen.filter(|who| !self.split.contains(who)).collect();
        self.shown_to(&seen, before, reach)
    }

    /// Whether most witnesses confirmed a line in time in any story they told. That is enough to open an answer, and
    /// whoever knows it can prove it.
    #[must_use]
    pub fn seen_by_most(&self, line: &Ref, before: u64) -> bool {
        let stamps = self.stamps.get(line).into_iter().flatten();
        let who = stamps.filter(|mark| mark.at < before && mark.by != self.terms.host);
        who.map(|mark| mark.by).collect::<BTreeSet<_>>().len() >= self.terms.most()
    }

    /// Whether a deal was shown so late that most witnesses missed it although they were there: each of them wrote
    /// something after the round began and before the moment, as they all do when they are awake, and none of them
    /// confirmed the deal by then. Whoever sleeps through that time proves nothing about the host.
    #[must_use]
    pub fn dealt_late(&self, deal: &Ref, n: u64, reach: &Reach) -> bool {
        let span = window(&self.terms, n);
        let seen: BTreeSet<Key> = self.stamped(deal, span.shown, reach).collect();
        let missed = |who: &&Key| {
            let mut wrote = self.wrote.get(who).into_iter();
            !self.split.contains(who)
                && !seen.contains(who)
                && self.past(who, span.shown, reach)
                && wrote.any(|dates| dates.range(span.close..span.shown).next().is_some())
        };
        let missed = self.terms.witnesses.iter().filter(missed);
        !self.terms.witnesses.is_empty() && missed.count() >= self.terms.most()
    }

    /// Whether a lock may have come too late if every line that a page names and that is not here speaks against it.
    #[must_use]
    pub fn may_be_late(&self, lock: &Ref, before: u64, reach: &Reach) -> bool {
        let seen: BTreeSet<Key> = self.stamped(lock, before, reach).collect();
        let hidden = |who: &Key| {
            let last = reach.upto.get(who);
            last.is_some_and(|(_, line)| !self.lines.contains_key(line))
        };
        let missed =
            self.terms.witnesses.iter().filter(|who| {
                !seen.contains(who) && (self.past(who, before, reach) || hidden(who))
            });
        missed.count() + self.terms.most() > self.terms.witnesses.len()
    }

    fn shown_to(&self, seen: &BTreeSet<Key>, before: u64, reach: &Reach) -> Shown {
        let (witnesses, most) = (&self.terms.witnesses, self.terms.most());
        let yes = witnesses.iter().filter(|who| seen.contains(who)).count();
        let no = witnesses
            .iter()
            .filter(|who| !seen.contains(who) && self.past(who, before, reach));
        if yes >= most {
            Shown::InTime
        } else if no.count() + most > witnesses.len() {
            Shown::Late
        } else {
            Shown::Unclear
        }
    }

    /// Whether the host stamped this line in time, before it published the page.
    #[must_use]
    pub fn host_had(&self, line: &Ref, before: u64, reach: &Reach) -> bool {
        self.stamped(line, before, reach)
            .any(|who| who == self.terms.host)
    }

    /// The witnesses who stamped a line in time, as far as this reader knows. One honest witness is among any
    /// [`Terms::few`] of them, so then the line could be had. A witness who told two stories may have shown the stamp
    /// to some readers only, and does not count.
    #[must_use]
    pub fn witnesses_of(&self, line: &Ref, before: u64) -> BTreeSet<Key> {
        let stamps = self.stamps.get(line).into_iter().flatten();
        stamps
            .filter(|mark| mark.at < before && mark.by != self.terms.host)
            .map(|mark| mark.by)
            .filter(|who| !self.split.contains(who))
            .collect()
    }

    /// Whether a page itself rests on proof that the host could have had a line.
    #[must_use]
    pub fn known_to_host(&self, line: &Ref, before: u64, reach: &Reach) -> bool {
        let who: BTreeSet<Key> = self.stamped(line, before, reach).collect();
        let witnesses = who.iter().filter(|who| !self.split.contains(who));
        who.contains(&self.terms.host) || witnesses.count() >= self.terms.few()
    }

    /// Whether enough witnesses may still turn out to have stamped a line in time to prove that it could be had:
    /// those who did, and those who have not been heard since. A host does not publish without such a line.
    #[must_use]
    pub fn may_be_wanted(&self, line: &Ref, before: u64, reach: &Reach) -> bool {
        let mut could: BTreeSet<Key> = self.stamped(line, before, reach).collect();
        could.remove(&self.terms.host);
        if could.is_empty() {
            return false;
        }
        let silent = |who: &&Key| !self.past(who, before, reach);
        could.extend(self.terms.witnesses.iter().filter(silent));
        could.len() >= self.terms.few()
    }
}
