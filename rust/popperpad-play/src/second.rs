//! The second signature: when to give it, and believing only what it covers.
//!
//! Every line has an Ed25519 signature, which a large quantum computer would break. Now and then everybody also signs
//! their whole history with a second key that rests on SHA-256 alone (see [`popperpad_commons::bind`]). As long as the
//! first signature is sound, nobody has to look at the second one. The day it is not, a reader switches to believing
//! only covered lines, and no name has to change.

use crate::engine::lock;
use popperpad_commons::bind;
use popperpad_commons::entry::Entry;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::Result;
use popperpad_net::Store;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// How long own lines may wait for the second signature. It makes a line of about eleven kilobytes and takes a good part
/// of a second. One a week is half a megabyte a year.
const WEEK: u64 = 7 * 86_400;
/// Or how many bytes. A diary comes in parts of one megabyte, and it has to be clear within each that it is real.
const MOST_OPEN: usize = 256 << 10;
/// Seconds between two of them among people who believe nothing else. More often it would fill their disks.
const SOON: u64 = 300;

/// The lines with a second signature of one feed: (number, name).
type Binds = Vec<(u64, Ref)>;
/// The last line of a feed, and what was covered when it was the last one.
type Seen = ((Ref, u64), Option<Arc<Chain>>);

#[derive(Default)]
pub struct Second {
    strict: AtomicBool,
    /// Those that this computer has and that may hold, for every feed.
    binds: Mutex<BTreeMap<Key, Binds>>,
    /// What the best of them covers.
    chains: Mutex<HashMap<Key, Seen>>,
    own: Mutex<Own>,
}

/// Own lines that are not covered yet.
#[derive(Default)]
struct Own {
    /// When the oldest of them was written, and how many bytes they have.
    since: Option<u64>,
    bytes: usize,
    /// When the last second signature was given.
    last: u64,
}

impl Second {
    pub fn load(store: &Store) -> Result<Self> {
        Ok(Self {
            strict: AtomicBool::new(store.is_strict()?),
            ..Self::default()
        })
    }

    /// Whether only covered lines are believed.
    pub fn strict(&self) -> bool {
        self.strict.load(Ordering::SeqCst)
    }

    pub fn set(&self, store: &Store, strict: bool, now: u64) -> Result<()> {
        store.be_strict(strict, now)?;
        self.strict.store(strict, Ordering::SeqCst);
        Ok(())
    }

    /// Take note of a line that arrived or was written here.
    pub fn note(&self, line: &Entry, me: Key) {
        let seals = line.kind == bind::KIND;
        if seals {
            let mut binds = lock(&self.binds);
            let binds = binds.entry(line.feed).or_default();
            binds.push((line.seq, line.id));
        }
        if line.feed == me {
            let mut own = lock(&self.own);
            if seals {
                *own = Own {
                    last: line.at,
                    ..Own::default()
                };
            } else {
                own.since.get_or_insert(line.at);
                own.bytes += line.raw.len();
            }
        }
    }

    /// Forget the signatures of people whom the disk has forgotten.
    pub fn only(&self, here: &std::collections::BTreeSet<Key>) {
        lock(&self.binds).retain(|who, _| here.contains(who));
        lock(&self.chains).retain(|who, _| here.contains(who));
    }

    /// Whether it is time to sign everything said so far. A reader who is strict lives among people who are, so there it
    /// is soon time.
    pub fn due(&self, now: u64) -> bool {
        let own = lock(&self.own);
        let Some(since) = own.since else { return false };
        let soon = self.strict() && now >= own.last.saturating_add(SOON);
        soon || own.bytes >= MOST_OPEN || now >= since.saturating_add(WEEK)
    }

    /// The last line of a feed that its second key stands behind, and every line before it.
    ///
    /// A signature names one line, that line names the one before it, and so on. Lines with other names are not covered,
    /// whatever their numbers are: whoever can forge the first signature can put lines beside the real ones. A store for
    /// an owner who is strict keeps only one line for each number.
    pub fn covered(&self, store: &Store, feed: &Key) -> Option<Arc<Entry>> {
        self.chain(store, feed).map(|chain| chain.last.clone())
    }

    fn chain(&self, store: &Store, feed: &Key) -> Option<Arc<Chain>> {
        let head = store.head(feed).ok().flatten()?;
        let split = head.split.is_some();
        // Every new line of theirs changes one of these, also one beside the first chain.
        let now = (head.id, head.bytes);
        let before = lock(&self.chains).get(feed).cloned();
        let before = match before {
            Some((then, chain)) if then == now => return chain,
            Some((_, chain)) => chain,
            None => None,
        };
        let chain = self.work_out(store, feed, before, split);
        lock(&self.chains).insert(*feed, (now, chain.clone()));
        chain
    }

    /// The signature that covers most, of those that hold. If somebody told two stories and signed both twice, the lines of
    /// both are theirs. Whoever can forge the first signature can send any number of worthless second ones, so each is
    /// looked at once and then forgotten.
    fn work_out(
        &self,
        store: &Store,
        feed: &Key,
        before: Option<Arc<Chain>>,
        split: bool,
    ) -> Option<Arc<Chain>> {
        let mut rows = lock(&self.binds).get(feed).cloned()?;
        rows.sort_unstable_by_key(|(seq, id)| (Reverse(*seq), *id));
        let mut useless = HashSet::new();
        let mut best: Option<Arc<Chain>> = None;
        for (_, id) in rows {
            if best.as_ref().is_some_and(|best| best.names.contains(&id)) {
                continue;
            }
            // One that is not on the disk any more had to make room for others, and comes again if it is needed.
            let first = store.on_first_chain(&id).unwrap_or(false);
            if !first && !(split && store.entry(&id).ok().flatten().is_some()) {
                useless.insert(id);
                continue;
            }
            // A signature names everything before it, so what it covers never changes.
            if let Some(chain) = before.as_ref().filter(|chain| chain.bind == id && !split) {
                best = Some(chain.clone());
                break;
            }
            let line = store.entry(&id).ok().flatten();
            let Some(line) = line.filter(|line| bind::read(line).is_ok()) else {
                useless.insert(id);
                continue;
            };
            let last = line.prev.and_then(|prev| store.entry(&prev).ok().flatten());
            let Some(last) = last else {
                continue;
            };
            let mut names = match first {
                true => store.names(feed, last.seq).ok()?,
                false => names_before(store, feed, &last)?,
            };
            let mut chain = Chain {
                bind: id,
                last,
                names: HashSet::new(),
            };
            if let Some(best) = best {
                names.extend(&best.names);
                (chain.bind, chain.last) = (best.bind, best.last.clone());
            }
            chain.names = names;
            best = Some(Arc::new(chain));
            if !split {
                break;
            }
        }
        if let Some(rows) = lock(&self.binds).get_mut(feed) {
            rows.retain(|(_, id)| !useless.contains(id));
        }
        best
    }

    /// Whether this computer believes that a line was written by the person it names.
    pub fn believes(&self, store: &Store, line: &Entry) -> bool {
        if !self.strict() || line.feed == store.me().id {
            return true;
        }
        let chain = self.chain(store, &line.feed);
        chain.is_some_and(|chain| chain.names.contains(&line.id))
    }
}

/// A line beside the first chain of a feed and every line before it that is here.
fn names_before(store: &Store, feed: &Key, last: &Arc<Entry>) -> Option<HashSet<Ref>> {
    let mut names = HashSet::new();
    let mut next = Some(last.clone());
    while let Some(line) = next {
        if store.on_first_chain(&line.id).ok()? {
            names.extend(store.names(feed, line.seq).ok()?);
            break;
        }
        names.insert(line.id);
        next = line.prev.and_then(|line| store.entry(&line).ok().flatten());
    }
    Some(names)
}

/// What one second signature covers, or two that contradict each other.
struct Chain {
    bind: Ref,
    last: Arc<Entry>,
    names: HashSet<Ref>,
}
