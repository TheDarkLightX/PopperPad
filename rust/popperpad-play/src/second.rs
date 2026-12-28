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
use std::collections::{BTreeMap, HashMap};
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

    /// The last line of a feed that its second key stands behind. A store keeps one unbroken row of lines for a feed, so
    /// everything before it is covered as well.
    pub fn covered(&self, store: &Store, feed: &Key) -> Option<Arc<Entry>> {
        let rows = lock(&self.binds).get(feed).cloned().unwrap_or_default();
        for (_, id) in rows.iter().rev() {
            let Some(line) = store.entry(id).ok().flatten() else {
                continue;
            };
            let known = lock(&self.checked).get(id).copied();
            let good = known.unwrap_or_else(|| bind::read(&line).is_ok());
            lock(&self.checked).insert(*id, good);
            if good {
                return line.prev.and_then(|prev| store.entry(&prev).ok().flatten());
            }
        }
        None
    }

    /// Whether this computer believes that a line was written by the person it names.
    pub fn believes(&self, store: &Store, line: &Entry) -> bool {
        !self.strict()
            || line.feed == store.me().id
            || self
                .covered(store, &line.feed)
                .is_some_and(|last| line.seq <= last.seq)
    }
}
