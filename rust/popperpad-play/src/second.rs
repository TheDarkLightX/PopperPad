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
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const SLOT: &str = "strict";
/// How long own lines may wait for the second signature. It makes a line of about eleven kilobytes, as much as a day of
/// ordinary lines, and signing takes a good part of a second.
const DAY: u64 = 86_400;

#[derive(Default)]
pub struct Second {
    strict: AtomicBool,
    /// The lines with a second signature that this computer has, oldest first, for every feed.
    binds: Mutex<BTreeMap<Key, Vec<(u64, Ref)>>>,
    /// Whether such a line holds. That never changes, and finding out takes about a millisecond.
    checked: Mutex<HashMap<Ref, bool>>,
    /// What the best signature of each feed covers, as it was worked out last.
    chains: Mutex<HashMap<Key, Arc<Chain>>>,
    /// When the oldest own line was written that is not covered yet.
    open: Mutex<Option<u64>>,
}

impl Second {
    pub fn load(store: &Store) -> Result<Self> {
        let strict = store.setting(SLOT)?.is_some();
        Ok(Self {
            strict: AtomicBool::new(strict),
            ..Self::default()
        })
    }

    /// Whether only covered lines are believed.
    pub fn strict(&self) -> bool {
        self.strict.load(Ordering::SeqCst)
    }

    pub fn set(&self, store: &Store, strict: bool) -> Result<()> {
        store.set_setting(SLOT, strict.then_some("1"))?;
        self.strict.store(strict, Ordering::SeqCst);
        Ok(())
    }

    /// Take note of a line that arrived or was written here.
    pub fn note(&self, line: &Entry, me: Key) {
        if line.kind == bind::KIND {
            let mut binds = lock(&self.binds);
            binds
                .entry(line.feed)
                .or_default()
                .push((line.seq, line.id));
        }
        if line.feed == me {
            let mut open = lock(&self.open);
            if line.kind == bind::KIND {
                *open = None;
            } else {
                open.get_or_insert(line.at);
            }
        }
    }

    /// Whether it is time to sign everything said so far. A reader who is strict lives among people who are, so there
    /// it is always time.
    pub fn due(&self, now: u64) -> bool {
        lock(&self.open).is_some_and(|since| self.strict() || now >= since + DAY)
    }

    /// The last line of a feed that its second key stands behind, and every line before it.
    ///
    /// A signature names one line, that line names the one before it, and so on. Lines with other names are not covered,
    /// whatever their numbers are: whoever can forge the first signature can put lines beside the real ones.
    pub fn covered(&self, store: &Store, feed: &Key) -> Option<Arc<Entry>> {
        self.chain(store, feed).map(|chain| chain.last.clone())
    }

    fn chain(&self, store: &Store, feed: &Key) -> Option<Arc<Chain>> {
        let head = store.head(feed).ok().flatten()?;
        let mut rows = lock(&self.binds).get(feed).cloned().unwrap_or_default();
        // The one that covers most, and of those the one with the lowest name, so that everybody takes the same.
        rows.sort_unstable_by_key(|(seq, id)| (std::cmp::Reverse(*seq), *id));
        for (_, id) in rows {
            let before = lock(&self.chains).get(feed).cloned();
            if let Some(chain) =
                before.filter(|chain| (chain.bind, chain.split) == (id, head.split))
            {
                return Some(chain);
            }
            let Some(line) = store.entry(&id).ok().flatten() else {
                continue;
            };
            let known = lock(&self.checked).get(&id).copied();
            let good = known.unwrap_or_else(|| bind::read(&line).is_ok());
            lock(&self.checked).insert(id, good);
            let last = line.prev.filter(|_| good);
            let Some(last) = last.and_then(|prev| store.entry(&prev).ok().flatten()) else {
                continue;
            };
            let chain = Arc::new(Chain {
                bind: id,
                split: head.split,
                beside: head.split.and_then(|split| beside(store, &last, split)),
                last,
            });
            if head.split.is_none() || chain.beside.is_some() {
                lock(&self.chains).insert(*feed, chain.clone());
                return Some(chain);
            }
        }
        None
    }

    /// Whether this computer believes that a line was written by the person it names.
    pub fn believes(&self, store: &Store, line: &Entry) -> bool {
        if !self.strict() || line.feed == store.me().id {
            return true;
        }
        let Some(chain) = self.chain(store, &line.feed) else {
            return false;
        };
        match (chain.split, &chain.beside) {
            (Some(split), Some(real)) if line.seq >= split => real.contains(&line.id),
            _ => line.seq <= chain.last.seq,
        }
    }
}

/// What one second signature covers.
struct Chain {
    bind: Ref,
    last: Arc<Entry>,
    /// Where the feed was split when this was worked out. Before that number there is only one line for each.
    split: Option<u64>,
    /// The names of the covered lines from there on.
    beside: Option<HashSet<Ref>>,
}

/// The names of the lines from a number on that lead to `last`. Nothing if one of them is not here.
fn beside(store: &Store, last: &Arc<Entry>, from: u64) -> Option<HashSet<Ref>> {
    let lines = store.feed(&last.feed, from, usize::MAX >> 1).ok()?;
    let by_name: HashMap<Ref, &Arc<Entry>> = lines.iter().map(|line| (line.id, line)).collect();
    let (mut found, mut next) = (HashSet::new(), last);
    while next.seq >= from {
        found.insert(next.id);
        let Some(before) = next.prev else { break };
        if next.seq == from {
            // The line before belongs to the part that is not split.
            store.entry(&before).ok().flatten()?;
            break;
        }
        next = by_name.get(&before)?;
    }
    Some(found)
}
