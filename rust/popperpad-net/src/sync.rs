//! Meet other computers: ask what they have, fetch what is new, and give them what they lack.
//!
//! This side only makes outgoing requests, so it works behind any home router. Every peer is met in a thread of its
//! own. One that lies, stalls or is gone costs its own time and nobody else's.

use crate::address::Address;
use crate::compare::{
    compare, print, read_session, Answer, Difference, Range, Session, MOST_RANGES,
};
use crate::identity::random;
use crate::invite;
use crate::store::{whose, Lane, Peer, Row, Store, Taken, Unsure};
use crate::wire::{
    add_frame, frames, lie, lines, read, Link, Trouble, FRAME, MAX_BATCH, MAX_FEEDS, MAX_FILES,
};
use popperpad_commons::entry::{self, Entry};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::{encode, key, reference, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How much time and trust others get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// Peers met in one turn: enough to notice when one of them holds something back.
    pub peers: usize,
    /// Addresses that others told us about, tried while fewer than this many chosen ones are known.
    pub heard: usize,
    /// A turn waits this long for its peers. Slower ones go on by themselves and are not asked again until then.
    pub patience: Duration,
    /// After this time a meeting ends wherever it is. What came until then stays.
    pub meeting: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            peers: 8,
            heard: 3,
            patience: Duration::from_secs(20),
            meeting: Duration::from_secs(60),
        }
    }
}

/// How often a turn looks up from waiting, to see whether it should stop.
const LOOK_UP: Duration = Duration::from_millis(50);

/// What a turn brought.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Peers that were asked, and those that answered.
    pub peers: usize,
    pub answered: usize,
    /// New lines and files here.
    pub added: usize,
    pub blobs: usize,
    /// New lines and files there.
    pub given: usize,
    /// Seconds between this computer's clock and the nearest one among the peers that answered.
    pub apart: Option<u64>,
    /// What that clock said.
    pub time: Option<u64>,
    /// People who were just caught telling two stories.
    pub forks: BTreeSet<Key>,
    /// Peers whose answers broke the rules, and how.
    pub lies: Vec<(Address, String)>,
}

pub struct Sync {
    shared: Arc<Shared>,
    policy: Policy,
    done: Sender<Met>,
    /// Held during a turn, so that there is one at a time.
    turn: Mutex<Receiver<Met>>,
    stopped: AtomicBool,
}

struct Shared {
    store: Arc<Store>,
    turns: AtomicU64,
    busy: Mutex<BTreeSet<Address>>,
    /// What another thread is fetching right now need not be fetched twice.
    feeds: Claims<Key>,
    files: Claims<Ref>,
    memory: Mutex<BTreeMap<Address, Memory>>,
}

/// The result of one meeting.
struct Met {
    turn: u64,
    peer: Peer,
    report: Report,
    /// Whether all that this peer showed of our own feed is here. Nothing if it showed none of it.
    knows_us: Option<bool>,
    trouble: Option<Trouble>,
}

impl Sync {
    #[must_use]
    pub fn new(store: Arc<Store>) -> Self {
        Self::with(store, Policy::default())
    }

    #[must_use]
    pub fn with(store: Arc<Store>, policy: Policy) -> Self {
        let (done, turn) = channel();
        let shared = Shared {
            store,
            turns: AtomicU64::new(0),
            busy: Mutex::default(),
            feeds: Claims::default(),
            files: Claims::default(),
            memory: Mutex::default(),
        };
        Self {
            shared: Arc::new(shared),
            policy,
            done,
            turn: Mutex::new(turn),
            stopped: AtomicBool::new(false),
        }
    }

    /// End the current turn and all later ones at once, when the program stops. Meetings that are under way may hold the
    /// store open until their last question is answered.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    /// One turn. An error means that this computer failed. Peers that cannot be reached are in the report.
    pub fn once(&self, now: u64) -> Result<Report> {
        let results = held(&self.turn);
        let store = &self.shared.store;
        invite::welcome(store, now)?;
        let turn = self.shared.turns.fetch_add(1, Ordering::Relaxed);
        let mut open = 0;
        let peers = if self.stopped.load(Ordering::SeqCst) {
            Vec::new()
        } else {
            self.choose(now)?
        };
        for peer in peers {
            open += usize::from(self.send_to(peer, turn, now));
        }
        let mut met = Vec::new();
        let until = Instant::now() + self.policy.patience;
        while open > 0 && Instant::now() < until && !self.stopped.load(Ordering::SeqCst) {
            let Ok(one) = results.recv_timeout(LOOK_UP) else {
                continue;
            };
            // Somebody from an earlier turn may only be done now.
            open -= usize::from(one.turn == turn);
            met.push(one);
        }
        met.extend(results.try_iter());
        self.judge(&met, now)?;
        invite::welcome(store, now)?;
        let mut report = Report::default();
        for one in met {
            report.peers += 1;
            report.answered += one.report.answered;
            report.added += one.report.added;
            report.blobs += one.report.blobs;
            report.given += one.report.given;
            let one_clock = |report: &Report| Some((report.apart?, report.time?));
            let clocks = [one_clock(&report), one_clock(&one.report)];
            let nearest = clocks.into_iter().flatten().min();
            (report.apart, report.time) = nearest.unzip();
            report.forks.extend(one.report.forks);
            match one.trouble {
                Some(Trouble::Lie(why)) => report.lies.push((one.peer.address, why)),
                Some(Trouble::Here(error)) => return Err(error),
                _ => {}
            }
        }
        Ok(report)
    }

    /// Peers that the owner chose come first. Those that failed get a longer and longer rest.
    fn choose(&self, now: u64) -> Result<Vec<Peer>> {
        let mut busy = held(&self.shared.busy);
        let peers = self.shared.store.peers()?;
        let chosen = peers.iter().filter(|peer| peer.chosen()).count();
        let mut due: Vec<Peer> = peers.into_iter().filter(|peer| rested(peer, now)).collect();
        due.sort_by_key(|peer| (!peer.chosen(), peer.fails, peer.tried));
        let heard = self.policy.heard.saturating_sub(chosen);
        let mut strangers = 0;
        due.retain(|peer| {
            strangers += usize::from(!peer.chosen());
            (peer.chosen() || strangers <= heard) && !busy.contains(&peer.address)
        });
        due.truncate(self.policy.peers);
        busy.extend(due.iter().map(|peer| peer.address.clone()));
        Ok(due)
    }

    /// Whether the meeting began.
    fn send_to(&self, peer: Peer, turn: u64, now: u64) -> bool {
        let (shared, done) = (self.shared.clone(), self.done.clone());
        let until = Instant::now() + self.policy.meeting;
        let address = peer.address.clone();
        let started = std::thread::Builder::new().spawn(move || {
            let mut meeting = Meeting {
                link: Link::new(&peer.address, peer.chosen(), until),
                shared: &shared,
                peer: &peer,
                me: random().map_or(0, u64::from_be_bytes),
                now,
                report: Report::default(),
                knows_us: None,
                skipped: BTreeSet::new(),
            };
            let trouble = meeting.meet().err();
            let (report, knows_us) = (std::mem::take(&mut meeting.report), meeting.knows_us);
            drop(meeting);
            // Nobody listens any more once the program stops.
            let _ = done.send(Met {
                turn,
                peer,
                report,
                knows_us,
                trouble,
            });
        });
        if started.is_err() {
            // The system has no room for another thread. The peer is asked again next time.
            held(&self.shared.busy).remove(&address);
        }
        started.is_ok()
    }

    /// Remember who answered, and lift the guard on our own feed once it is known how far it goes.
    fn judge(&self, met: &[Met], now: u64) -> Result<()> {
        let store = &self.shared.store;
        let honest =
            |one: &Met| one.report.answered > 0 && !matches!(one.trouble, Some(Trouble::Lie(_)));
        let anybody = met.iter().any(honest);
        for one in met {
            let address = &one.peer.address;
            match &one.trouble {
                _ if honest(one) => store.peer_answered(address, 0, now)?,
                // When nobody gives a fair answer, it is this computer that has no connection, or one that shows
                // everybody the same page to log in.
                _ if !anybody => {}
                Some(Trouble::Lie(_)) => store.peer_answered(address, LIAR, now)?,
                _ => store.peer_answered(address, 1, now)?,
            }
        }
        // Somebody who has never seen this key proves nothing about what it wrote elsewhere.
        let mut shown = met
            .iter()
            .filter(|one| one.peer.chosen() && honest(one))
            .filter_map(|one| one.knows_us)
            .peekable();
        let certain = shown.peek().is_some() && shown.all(|all_here| all_here);
        let waiting = matches!(store.unsure()?, Some(Unsure::Restored | Unsure::Copied));
        if waiting && certain {
            store.confirm()?;
        }
        Ok(())
    }
}

/// Failures that a broken rule counts for: a quarter of an hour of rest.
const LIAR: u64 = 6;

/// Doubling from 15 seconds up to about an hour. A clock that was set back does not make it longer.
fn rested(peer: &Peer, now: u64) -> bool {
    let rest = 15 << peer.fails.min(8);
    peer.fails == 0 || now >= peer.tried + rest || now < peer.tried
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tell others that a relay answers at this address, or with `None` that it does not any more. People who know us may
/// try it.
pub fn announce(store: &Store, address: Option<&Address>, now: u64) -> Result<()> {
    let body = object! {"address" => address.map(Address::to_string)};
    let me = store.me().id;
    let lines = store.of_kind("peer")?;
    let said = lines.iter().find(|line| line.feed == me);
    // Somebody who never had a relay need not say that there is none.
    if said.map_or(address.is_some(), |line| line.body != body) {
        store.append("peer", body, now, &[], &[])?;
    }
    Ok(())
}

// --- who does what ---------------------------------------------------------------------------------------------------

/// What one thread is busy with. It loses its claim when it has brought nothing for a while.
struct Claims<T>(Mutex<BTreeMap<T, (u64, Instant)>>);

/// Longer than a fair answer takes, short enough that a stalling peer delays nobody much.
const CLAIM: Duration = Duration::from_secs(10);

impl<T> Default for Claims<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Ord + Copy> Claims<T> {
    fn claim(&self, what: T, who: u64) -> bool {
        let mut claims = held(&self.0);
        match claims.get(&what) {
            Some((other, since)) if *other != who && since.elapsed() < CLAIM => false,
            _ => {
                claims.insert(what, (who, Instant::now()));
                true
            }
        }
    }

    fn release(&self, who: u64) {
        held(&self.0).retain(|_, (owner, _)| *owner != who);
    }
}

/// What is worth knowing at the next meeting with the same peer.
#[derive(Default)]
struct Memory {
    since: u64,
    /// The random numbers of both sides. With them one fingerprint shows that nothing has changed.
    sides: Option<[Session; 2]>,
    /// Some differences stay, for example when a relay has no room for a stranger. Working on them again is of no use
    /// as long as both sides are where they were and nothing else of theirs is needed.
    idle: BTreeMap<Key, Standstill>,
    /// Files that were sent already.
    given: BTreeSet<Ref>,
}

/// Room may appear without either side changing.
const FORGET: u64 = 3_600;
/// More people than most relays know, and 20 MB.
const MOST_IDLE: usize = 100_000;
/// Differences worked on in one meeting, 80 MB. The next one goes on with the rest.
const MOST_DIFFERENT: usize = 400_000;

/// Where both sides are with one feed, and whether this one was strict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Standstill(Option<Ref>, Option<Ref>, bool);

fn marks(strict: bool, pair: &Difference) -> Standstill {
    Standstill(
        pair.ours.map(|row| row.mark),
        pair.theirs.map(|row| row.mark),
        strict,
    )
}

// --- one meeting -----------------------------------------------------------------------------------------------------

struct Meeting<'a> {
    link: Link,
    shared: &'a Shared,
    peer: &'a Peer,
    /// A number for claims.
    me: u64,
    now: u64,
    report: Report,
    knows_us: Option<bool>,
    /// Feeds that another thread was fetching.
    skipped: BTreeSet<Key>,
}

/// Whatever happened, others may go on where this meeting ended.
impl Drop for Meeting<'_> {
    fn drop(&mut self) {
        held(&self.shared.busy).remove(&self.peer.address);
        self.shared.feeds.release(self.me);
        self.shared.files.release(self.me);
    }
}

/// Lines to fetch from one feed.
#[derive(Debug, Clone, Copy)]
struct Errand {
    feed: Key,
    from: u64,
    /// The next number to ask for, and the last one there is. A split feed is asked until nothing more comes.
    at: u64,
    upto: Option<u64>,
    /// How much further back to look when even the first line does not follow ours.
    back: u64,
    /// Asked for with no other feed, so that as much as possible of it comes at once.
    alone: bool,
    /// Covered lines of it have found their place, so there is no need to look further back.
    placed: bool,
}

impl Errand {
    const fn new(feed: Key, from: u64, upto: Option<u64>) -> Self {
        Self {
            feed,
            from,
            at: from,
            upto,
            back: 16,
            alone: false,
            placed: false,
        }
    }
}

/// What two computers find out about each other first.
struct Seen {
    /// Which feeds differ.
    differ: Vec<Difference>,
    /// Files of ours that they lack.
    wants: Vec<Ref>,
    /// How far our own feed goes there, if they have it.
    own: Option<Row>,
}

impl Meeting<'_> {
    fn meet(&mut self) -> Result<(), Trouble> {
        let me = self.store().me().id;
        let seen = self.look()?;
        self.give_files(&[me], seen.wants)?;
        let differ = self.worth_it(seen.differ)?;
        let (own, others): (Vec<_>, Vec<_>) = differ.iter().partition(|pair| feed_of(pair) == me);
        self.pull(&own)?;
        self.knows_us = seen.own.map(|row| self.is_here(&row)).transpose()?;
        self.pull(&others)?;
        let refused = self.push(&differ)?;
        self.remember_idle(&differ, &refused)?;
        self.fetch_files()?;
        self.fetch_lines()
    }

    fn store(&self) -> &Store {
        &self.shared.store
    }

    fn remember<T>(&self, work: impl FnOnce(&mut Memory) -> T) -> T {
        let mut memory = held(&self.shared.memory);
        work(memory.entry(self.peer.address.clone()).or_default())
    }

    /// Whether all lines that a row stands for are here.
    fn is_here(&self, theirs: &Row) -> Result<bool> {
        let ours = self.store().rows_of(&[theirs.feed])?;
        Ok(ours.iter().any(|ours| ours.mark == theirs.mark)
            || self.store().has_line(&theirs.mark)?)
    }

    fn look(&mut self) -> Result<Seen, Trouble> {
        let ours = self.store().rows(false)?;
        let me = self.store().me().id;
        let own = ours.binary_search_by_key(&me, |row| row.feed);
        let own = own.ok().map(|at| ours[at]);
        let before = self.remember(|memory| {
            if self.now >= memory.since + FORGET {
                *memory = Memory::default();
                memory.since = self.now;
            }
            memory.sides
        });
        let session = match before {
            Some([session, _]) => session,
            None => random()?,
        };
        let shown = before.map(|sides| hex::encode(print(&ours, &sides)));
        // Only the first question asks what they lack of ours.
        let first = self.ask(&session, &[Range::ALL], &[me], shown)?;
        self.report.answered = 1;
        self.report.apart = first.time.map(|time| time.abs_diff(self.now));
        self.report.time = first.time;
        let sides = [session, first.session];
        self.remember(|memory| memory.sides = Some(sides));
        if first.same {
            if before != Some(sides) {
                return Err(Trouble::Lie("nobody could know that yet".to_owned()));
            }
            return Ok(Seen {
                differ: Vec::new(),
                wants: first.wants,
                own,
            });
        }
        let (mut differ, mut open) = (Vec::new(), VecDeque::new());
        let mut some = vec![Range::ALL];
        let mut answers = first.answers;
        loop {
            for (range, answer) in some.iter().zip(&answers) {
                open.extend(lie(compare(&ours, range, answer, &sides, &mut differ))?);
            }
            if open.is_empty() || differ.len() >= MOST_DIFFERENT {
                let own = match differ.iter().find(|pair| feed_of(pair) == me) {
                    Some(pair) => pair.theirs,
                    // No difference, so they have the same. Unless the feed was not looked at.
                    None => own.filter(|_| open.is_empty()),
                };
                return Ok(Seen {
                    differ,
                    wants: first.wants,
                    own,
                });
            }
            some = open.drain(..open.len().min(MOST_RANGES)).collect();
            some.sort_by_key(|range| range.from);
            let next = self.ask(&session, &some, &[], None)?;
            if next.session != sides[1] {
                return Err(Trouble::Lie(
                    "another random number in the middle".to_owned(),
                ));
            }
            answers = next.answers;
        }
    }

    fn ask(
        &self,
        session: &Session,
        ranges: &[Range],
        feeds: &[Key],
        print: Option<String>,
    ) -> Result<Heads, Trouble> {
        let question = object! {
            "feeds" => feeds.to_vec(), "print" => print,
            "ranges" => ranges.iter().map(Range::json).collect::<Vec<_>>(), "session" => hex::encode(session),
        };
        let body = self
            .link
            .must("POST", "/v1/heads", &encode(&question)?, MAX_BATCH)?;
        let heads = lie(read_heads(&body))?;
        if !heads.same && heads.answers.len() != ranges.len() {
            return Err(Trouble::Lie("answers to another question".to_owned()));
        }
        Ok(heads)
    }

    /// People we know first, so that a crowd of strangers cannot keep them waiting. Our own feed before all.
    fn worth_it(&self, mut differ: Vec<Difference>) -> Result<Vec<Difference>, Trouble> {
        let known: BTreeSet<Key> = self.store().known(None)?.into_iter().collect();
        let strict = self.store().is_strict()?;
        self.remember(|memory| {
            differ.retain(|pair| {
                let before = memory.idle.get(&feed_of(pair));
                before.is_none_or(|before| *before != marks(strict, pair))
            });
        });
        let me = self.store().me().id;
        differ.sort_by_key(|pair| {
            let feed = feed_of(pair);
            (feed != me, !known.contains(&feed))
        });
        Ok(differ)
    }

    fn remember_idle(&self, differ: &[Difference], refused: &BTreeSet<Key>) -> Result<(), Trouble> {
        let keys: Vec<Key> = differ.iter().map(feed_of).collect();
        let rows = self.store().rows_of(&keys)?;
        let after: BTreeMap<Key, Ref> = rows.iter().map(|row| (row.feed, row.mark)).collect();
        let strict = self.store().is_strict()?;
        self.remember(|memory| {
            for pair in differ {
                if memory.idle.len() >= MOST_IDLE {
                    break;
                }
                let feed = feed_of(pair);
                let same = after.get(&feed).copied() == pair.ours.map(|row| row.mark);
                if same && refused.contains(&feed) && !self.skipped.contains(&feed) {
                    memory.idle.insert(feed, marks(strict, pair));
                }
            }
        });
        Ok(())
    }

    // --- lines from them ----------------------------------------------------------------------------------------------

    fn errand(&self, pair: &Difference) -> Result<Option<Errand>> {
        let Some(theirs) = pair.theirs else {
            return Ok(None);
        };
        let (store, feed) = (self.store(), theirs.feed);
        let upto = theirs.split.is_none().then_some(theirs.seq);
        let from = match (pair.ours.map(|ours| (ours, ours.split)), theirs.split) {
            (None, _) => {
                // Somebody who had to leave may come back with something newer.
                let left = store.gone(&[feed])?[0];
                (left.is_none_or(|last| last < theirs.seq)).then_some(0)
            }
            (Some((ours, None)), None) if theirs.seq > ours.seq => Some(ours.seq + 1),
            (Some(_), None) if store.has_line(&theirs.mark)? => None,
            (Some((_, None)), None) => Some(theirs.seq),
            (Some((_, Some(split))), None) => Some(split),
            (Some((ours, None)), Some(split)) => Some(split.min(ours.seq + 1)),
            (Some((_, Some(split))), Some(other)) => Some(split.min(other)),
        };
        Ok(from.map(|from| Errand::new(feed, from, upto)))
    }

    fn pull(&mut self, differ: &[&Difference]) -> Result<(), Trouble> {
        let mut todo = VecDeque::new();
        for pair in differ {
            todo.extend(self.errand(pair)?);
        }
        while !todo.is_empty() {
            let together = todo
                .iter()
                .take(MAX_FEEDS)
                .take_while(|errand| !errand.alone);
            let count = together.count().max(1);
            let mut batch: Vec<Errand> = todo.drain(..count).collect();
            batch.retain(|errand| {
                let free = self.shared.feeds.claim(errand.feed, self.me);
                if !free {
                    self.skipped.insert(errand.feed);
                }
                free
            });
            if batch.is_empty() {
                continue;
            }
            let more = self.fetch(&batch)?;
            for errand in more.into_iter().rev() {
                todo.push_front(errand);
            }
        }
        Ok(())
    }

    /// Ask by name for lines that something rests on and that did not come with their feeds.
    fn fetch_lines(&mut self) -> Result<(), Trouble> {
        let names = self.store().sought(MAX_FEEDS)?;
        if names.is_empty() {
            return Ok(());
        }
        let question = encode(&names.clone().into())?;
        let body = self.link.must("POST", "/v1/lines", &question, MAX_BATCH)?;
        for raw in lines(&body) {
            let line = entry::read(raw)
                .ok()
                .filter(|line| names.contains(&line.id));
            let Some(line) = line else {
                return Err(Trouble::Lie("lines that nobody asked for".to_owned()));
            };
            self.report.added += usize::from(self.store().spare(line));
        }
        Ok(())
    }

    /// Ask for one batch. Gives what is still to be fetched afterwards.
    fn fetch(&mut self, batch: &[Errand]) -> Result<Vec<Errand>, Trouble> {
        let question = batch.iter().map(|errand| {
            let row: Vec<Json> = vec![errand.feed.into(), errand.at.into()];
            Json::from(row)
        });
        let question = encode(&question.collect::<Vec<_>>().into())?;
        let body = self.link.must("POST", "/v1/feeds", &question, MAX_BATCH)?;
        let from: BTreeMap<Key, u64> = batch
            .iter()
            .map(|errand| (errand.feed, errand.at))
            .collect();
        let mut last: BTreeMap<Key, u64> = BTreeMap::new();
        for line in lines(&body) {
            let asked =
                whose(line).filter(|(feed, seq)| from.get(feed).is_some_and(|at| seq >= at));
            let Some((feed, seq)) = asked else {
                return Err(Trouble::Lie("lines that nobody asked for".to_owned()));
            };
            let slot = last.entry(feed).or_insert(seq);
            *slot = (*slot).max(seq);
        }
        let taken = self.store().take(lines(&body), self.now)?;
        self.note(&taken)?;
        if taken.refused > 0 {
            return Err(Trouble::Lie("lines that fail their own check".to_owned()));
        }
        let mut more = Vec::new();
        for errand in batch {
            if taken.full.contains(&errand.feed) {
                continue;
            }
            if taken.beside.contains(&errand.feed) {
                more.extend(match taken.covered.get(&errand.feed) {
                    // Go on behind the last line that is certain. What came after it may have been forged.
                    Some(last) if *last >= errand.at => Some(Errand {
                        at: last + 1,
                        alone: true,
                        placed: true,
                        ..*errand
                    }),
                    _ => Self::from_further_back(errand),
                });
                continue;
            }
            match last.get(&errand.feed) {
                // The answer was full before its turn came, or there is nothing.
                None if !body.is_empty() => more.push(*errand),
                Some(seq) if errand.upto.is_none_or(|upto| *seq < upto) => more.push(Errand {
                    at: seq + 1,
                    ..*errand
                }),
                _ => more.extend(self.further_back(errand)?),
            }
        }
        Ok(more)
    }

    /// For an owner who believes only covered lines: what came contradicts what is here. If it is covered it takes that
    /// place, but only together with the line where the two part. So ask again from further back, and for this feed
    /// alone.
    fn from_further_back(errand: &Errand) -> Option<Errand> {
        if errand.placed || (errand.alone && errand.from == 0) {
            return None;
        }
        let from = match errand.alone {
            true => errand.from.saturating_sub(errand.back),
            false => errand.from,
        };
        Some(Errand {
            from,
            at: from,
            back: errand.back.saturating_mul(16),
            alone: true,
            ..*errand
        })
    }

    /// Two chains that part before the first line we asked for. Look for the place where they part.
    fn further_back(&self, errand: &Errand) -> Result<Option<Errand>> {
        let split = match self.store().rows_of(&[errand.feed])?.first() {
            Some(row) => row.split,
            None => None,
        };
        if split.is_none_or(|split| split >= errand.from) {
            return Ok(None);
        }
        let from = errand.from.saturating_sub(errand.back);
        Ok(Some(Errand {
            from,
            at: from,
            upto: Some(errand.from - 1),
            back: errand.back.saturating_mul(16),
            ..*errand
        }))
    }

    fn note(&mut self, taken: &Taken) -> Result<()> {
        self.report.added += taken.added.len();
        self.report.forks.extend(&taken.split);
        for line in taken.added.iter().filter(|line| line.kind == "peer") {
            self.hear_of(line)?;
        }
        Ok(())
    }

    /// Somebody we know says where a relay is. It is only a hint, and never leads into a private network.
    fn hear_of(&self, line: &Entry) -> Result<()> {
        let known = self.store().head(&line.feed)?;
        let address = line.body.get("address").and_then(Json::as_str);
        let address = address.and_then(|text| text.parse::<Address>().ok());
        if let (Some(address), true) = (
            address,
            known.is_some_and(|head| head.lane < Lane::Newcomer),
        ) {
            self.store()
                .add_peer(&address.to_string(), "heard", self.now)?;
        }
        Ok(())
    }

    // --- lines for them -----------------------------------------------------------------------------------------------

    /// Where to begin with what they lack of a feed. Only people we know are passed on.
    fn first_missing(&self, pair: &Difference) -> Result<Option<u64>> {
        let (store, feed) = (self.store(), feed_of(pair));
        let known = store
            .head(&feed)?
            .is_some_and(|head| head.lane < Lane::Newcomer);
        let Some(ours) = store.rows_of(&[feed])?.pop().filter(|_| known) else {
            return Ok(None);
        };
        let Some(theirs) = pair.theirs else {
            return Ok(Some(0));
        };
        Ok(match (ours.split, theirs.split) {
            _ if ours.mark == theirs.mark => None,
            (None, None) => {
                (ours.seq > theirs.seq && store.has_line(&theirs.mark)?).then_some(theirs.seq + 1)
            }
            (Some(split), None) => Some(split.min(theirs.seq + 1)),
            (Some(split), Some(other)) => Some(split.min(other)),
            (None, Some(_)) => None,
        })
    }

    /// Returns the feeds that nothing was taken of.
    fn push(&mut self, differ: &[Difference]) -> Result<BTreeSet<Key>, Trouble> {
        let mut refused: BTreeSet<Key> = differ.iter().map(feed_of).collect();
        let mut body = Vec::new();
        let mut inside = BTreeSet::new();
        for pair in differ {
            let feed = feed_of(pair);
            let Some(mut at) = self.first_missing(pair)? else {
                continue;
            };
            loop {
                let part = self.store().part(&feed, at, MAX_BATCH - body.len())?;
                if !part.lines.is_empty() {
                    body.extend(part.lines.concat());
                    inside.insert(feed);
                }
                let Some(next) = part.more else { break };
                at = next;
                self.send(&mut body, &mut inside, &mut refused)?;
            }
        }
        self.send(&mut body, &mut inside, &mut refused)?;
        Ok(refused)
    }

    fn send(
        &mut self,
        body: &mut Vec<u8>,
        inside: &mut BTreeSet<Key>,
        refused: &mut BTreeSet<Key>,
    ) -> Result<(), Trouble> {
        if body.is_empty() {
            return Ok(());
        }
        let answer = self.link.must("POST", "/v1/entries", body, MAX_BATCH)?;
        let (added, full, wants) = lie(read_entries(&answer))?;
        self.report.given += added;
        if added > 0 {
            refused.retain(|feed| !inside.contains(feed) || full.contains(feed));
        }
        body.clear();
        let feeds = std::mem::take(inside).into_iter().take(MAX_FEEDS);
        self.give_files(&feeds.collect::<Vec<_>>(), wants)
    }

    // --- files --------------------------------------------------------------------------------------------------------

    /// Send the files they lack of these feeds, as long as they name new ones.
    fn give_files(&mut self, feeds: &[Key], mut wants: Vec<Ref>) -> Result<(), Trouble> {
        while self.send_files(&wants)? > 0 && wants.len() >= MAX_FILES {
            wants = self.ask(&Session::default(), &[], feeds, None)?.wants;
        }
        Ok(())
    }

    /// Returns how many were sent. What they had no room for is not sent every time.
    fn send_files(&mut self, wants: &[Ref]) -> Result<usize, Trouble> {
        let (mut body, mut count) = (Vec::new(), 0);
        for name in wants {
            if self.remember(|memory| memory.given.contains(name)) {
                continue;
            }
            let Some(data) = self.store().blob(name)? else {
                continue;
            };
            self.remember(|memory| memory.given.insert(*name));
            if body.len() + FRAME + data.len() > MAX_BATCH && !body.is_empty() {
                self.link.must("PUT", "/v1/blobs", &body, 0)?;
                body.clear();
            }
            add_frame(&mut body, &data);
            count += 1;
        }
        if !body.is_empty() {
            self.link.must("PUT", "/v1/blobs", &body, 0)?;
        }
        self.report.given += count;
        Ok(count)
    }

    fn fetch_files(&mut self) -> Result<(), Trouble> {
        let mut asked: BTreeSet<Ref> = BTreeSet::new();
        loop {
            let mut names = self.store().missing(MAX_FILES)?;
            names.retain(|name| !asked.contains(name) && self.shared.files.claim(*name, self.me));
            if names.is_empty() {
                return Ok(());
            }
            let question = encode(&names.clone().into())?;
            let most = MAX_BATCH + FRAME * MAX_FILES;
            let body = self.link.must("POST", "/v1/blobs", &question, most)?;
            let found = lie(frames(&body))?;
            if found.is_empty() || found.len() > names.len() {
                return Err(Trouble::Lie("files that nobody asked for".to_owned()));
            }
            let mut good = Vec::new();
            for (name, data) in names.iter().zip(found) {
                asked.insert(*name);
                if !data.is_empty() {
                    if Ref::of(data) != *name {
                        return Err(Trouble::Lie("a file with another name".to_owned()));
                    }
                    good.push((*name, data));
                }
            }
            self.report.blobs += self.store().put_blobs(&good, self.now)?;
        }
    }
}

fn feed_of(pair: &Difference) -> Key {
    let row: Option<Row> = pair.ours.or(pair.theirs);
    row.expect("a difference has at least one side").feed
}

struct Heads {
    answers: Vec<Answer>,
    /// They have exactly what the fingerprint says that we have.
    same: bool,
    session: Session,
    /// What their clock says, if they tell.
    time: Option<u64>,
    wants: Vec<Ref>,
}

fn read_heads(body: &[u8]) -> Result<Heads> {
    let value = read(body)?;
    // A meeting place of an older version does not tell the time.
    let old = ["answers", "same", "session", "wants"];
    let new = ["answers", "same", "session", "time", "wants"];
    let names = if value.get("time").is_none() {
        &old[..]
    } else {
        &new[..]
    };
    let fields = Fields::of(&value, names, "answer")?;
    let answers = fields.list("answers")?.iter().map(Answer::read);
    let wants = fields.list("wants")?.iter().map(reference);
    Ok(Heads {
        answers: answers.collect::<Result<_>>()?,
        same: fields.flag("same")?,
        session: read_session(fields.at("session"))?,
        time: value
            .get("time")
            .map(|time| uint(time, MAX_INT))
            .transpose()?,
        wants: wants.collect::<Result<_>>()?,
    })
}

fn read_entries(body: &[u8]) -> Result<(usize, BTreeSet<Key>, Vec<Ref>)> {
    let value = read(body)?;
    let fields = Fields::of(&value, &["added", "full", "wants"], "answer")?;
    let added = uint(fields.at("added"), MAX_INT)?;
    Ok((
        usize::try_from(added).unwrap_or(usize::MAX),
        fields
            .list("full")?
            .iter()
            .map(key)
            .collect::<Result<_>>()?,
        fields
            .list("wants")?
            .iter()
            .map(reference)
            .collect::<Result<_>>()?,
    ))
}
