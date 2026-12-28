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
use popperpad_commons::entry::Entry;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::{encode, key, reference, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// Everything that this peer had for us is here.
    finished: bool,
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
        }
    }

    /// One turn. An error means that this computer failed. Peers that cannot be reached are in the report.
    pub fn once(&self, now: u64) -> Result<Report> {
        let results = held(&self.turn);
        let store = &self.shared.store;
        invite::welcome(store, now)?;
        let turn = self.shared.turns.fetch_add(1, Ordering::Relaxed);
        let mut open = 0;
        for peer in self.choose(now)? {
            self.send_to(peer, turn, now);
            open += 1;
        }
        let mut met = Vec::new();
        let until = Instant::now() + self.policy.patience;
        while open > 0 {
            let left = until.saturating_duration_since(Instant::now());
            let Ok(one) = results.recv_timeout(left) else {
                break;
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

    fn send_to(&self, peer: Peer, turn: u64, now: u64) {
        let (shared, done) = (self.shared.clone(), self.done.clone());
        let until = Instant::now() + self.policy.meeting;
        std::thread::spawn(move || {
            let mut meeting = Meeting {
                link: Link::new(&peer.address, peer.chosen(), until),
                shared: &shared,
                peer: &peer,
                me: random().map_or(0, u64::from_be_bytes),
                now,
                report: Report::default(),
            };
            let trouble = meeting.meet().err();
            let report = std::mem::take(&mut meeting.report);
            drop(meeting);
            let finished = trouble.is_none();
            // Nobody listens any more once the program stops.
            let _ = done.send(Met {
                turn,
                peer,
                report,
                finished,
                trouble,
            });
        });
    }

    /// Remember who answered, and lift the guard on our own feed once it is known how far it goes.
    fn judge(&self, met: &[Met], now: u64) -> Result<()> {
        let store = &self.shared.store;
        let anybody = met.iter().any(|one| one.report.answered > 0);
        for one in met {
            let address = &one.peer.address;
            match &one.trouble {
                Some(Trouble::Lie(_)) => store.peer_answered(address, LIAR, now)?,
                _ if one.report.answered > 0 => store.peer_answered(address, 0, now)?,
                // When nobody answers, it is this computer that has no connection.
                _ if anybody => store.peer_answered(address, 1, now)?,
                _ => {}
            }
        }
        let mut chosen = met
            .iter()
            .filter(|one| one.peer.chosen() && one.report.answered > 0)
            .peekable();
        let certain = chosen.peek().is_some() && chosen.all(|one| one.finished);
        let waiting = matches!(store.unsure()?, Some(Unsure::Restored | Unsure::Copied));
        if waiting && certain {
            store.confirm()?;
        }
        Ok(())
    }
}

/// Failures that a broken rule counts for: about an hour of rest.
const LIAR: u64 = 8;

/// Doubling from 15 seconds up to about an hour.
fn rested(peer: &Peer, now: u64) -> bool {
    peer.fails == 0 || now >= peer.tried + (15 << peer.fails.min(LIAR))
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Tell others that a relay answers at this address. People who know us may try it.
pub fn announce(store: &Store, address: &Address, now: u64) -> Result<()> {
    let body = object! {"address" => address.to_string()};
    let me = store.me().id;
    let last = store.of_kind("peer")?;
    if last
        .iter()
        .find(|line| line.feed == me)
        .map(|line| &line.body)
        != Some(&body)
    {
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
    /// as long as both sides are where they were.
    idle: BTreeMap<Key, (Option<Ref>, Option<Ref>)>,
    /// Files that were sent already.
    given: BTreeSet<Ref>,
}

/// Room may appear without either side changing.
const FORGET: u64 = 3_600;

fn marks(pair: &Difference) -> (Option<Ref>, Option<Ref>) {
    (
        pair.ours.map(|row| row.mark),
        pair.theirs.map(|row| row.mark),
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
}

impl Errand {
    const fn new(feed: Key, from: u64, upto: Option<u64>) -> Self {
        Self {
            feed,
            from,
            at: from,
            upto,
            back: 16,
        }
    }
}

impl Meeting<'_> {
    fn meet(&mut self) -> Result<(), Trouble> {
        let (differ, wants) = self.look()?;
        self.give_files(wants)?;
        let differ = self.worth_it(differ)?;
        self.pull(&differ)?;
        let refused = self.push(&differ)?;
        self.remember_idle(&differ, &refused)?;
        self.fetch_files()
    }

    fn store(&self) -> &Store {
        &self.shared.store
    }

    fn remember<T>(&self, work: impl FnOnce(&mut Memory) -> T) -> T {
        let mut memory = held(&self.shared.memory);
        work(memory.entry(self.peer.address.clone()).or_default())
    }

    /// Which feeds differ, and which files of ours they lack.
    fn look(&mut self) -> Result<(Vec<Difference>, Vec<Ref>), Trouble> {
        let ours = self.store().rows(false)?;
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
        let mine = vec![self.store().me().id];
        let first = self.ask(&session, &[Range::ALL], &mine, shown.clone())?;
        self.report.answered = 1;
        let sides = [session, first.session];
        self.remember(|memory| memory.sides = Some(sides));
        if first.same {
            return match before {
                Some(before) if before == sides => Ok((Vec::new(), first.wants)),
                _ => Err(Trouble::Lie("nobody could know that yet".to_owned())),
            };
        }
        let (mut differ, mut open) = (Vec::new(), VecDeque::new());
        let mut some = vec![Range::ALL];
        let mut answers = first.answers;
        loop {
            for (range, answer) in some.iter().zip(&answers) {
                open.extend(lie(compare(&ours, range, answer, &sides, &mut differ))?);
            }
            if open.is_empty() {
                return Ok((differ, first.wants));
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
        self.remember(|memory| {
            differ.retain(|pair| memory.idle.get(&feed_of(pair)) != Some(&marks(pair)));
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
        self.remember(|memory| {
            for pair in differ {
                let feed = feed_of(pair);
                let same = after.get(&feed).copied() == pair.ours.map(|row| row.mark);
                if same && refused.contains(&feed) {
                    memory.idle.insert(feed, marks(pair));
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

    fn pull(&mut self, differ: &[Difference]) -> Result<(), Trouble> {
        let mut todo = VecDeque::new();
        for pair in differ {
            todo.extend(self.errand(pair)?);
        }
        while !todo.is_empty() {
            let mut batch: Vec<Errand> = todo.drain(..todo.len().min(MAX_FEEDS)).collect();
            batch.retain(|errand| self.shared.feeds.claim(errand.feed, self.me));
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
        inside.clear();
        self.give_files(wants)
    }

    // --- files --------------------------------------------------------------------------------------------------------

    fn give_files(&mut self, wants: Vec<Ref>) -> Result<(), Trouble> {
        let mut body = Vec::new();
        for name in wants {
            let new = self.remember(|memory| memory.given.insert(name));
            // What they had no room for is not sent every time.
            let Some(data) = self.store().blob(&name)?.filter(|_| new) else {
                continue;
            };
            if body.len() + FRAME + data.len() > MAX_BATCH && !body.is_empty() {
                self.link.must("PUT", "/v1/blobs", &body, 0)?;
                body.clear();
            }
            add_frame(&mut body, &data);
            self.report.given += 1;
        }
        if !body.is_empty() {
            self.link.must("PUT", "/v1/blobs", &body, 0)?;
        }
        Ok(())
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
    wants: Vec<Ref>,
}

fn read_heads(body: &[u8]) -> Result<Heads> {
    let value = read(body)?;
    let fields = Fields::of(&value, &["answers", "same", "session", "wants"], "answer")?;
    let answers = fields.list("answers")?.iter().map(Answer::read);
    let wants = fields.list("wants")?.iter().map(reference);
    Ok(Heads {
        answers: answers.collect::<Result<_>>()?,
        same: fields.flag("same")?,
        session: read_session(fields.at("session"))?,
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
