//! Checking answers without letting anybody's answer hold up the rest.
//!
//! A check can run a program that a stranger wrote. Its steps are limited, but a second is a long time for an engine
//! that also keeps deadlines. So new checks get a little time in each turn, and what is left waits for the next one. An
//! answer whose check has to wait counts as one whose bytes have not arrived: the rules then conclude nothing from it and
//! blame nobody, and everything else in the game goes on.

use crate::engine::{lock, Engine};
use popperpad_commons::name::Ref;
use popperpad_commons::rounds::World;
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Terms;
use popperpad_commons::value::bad;
use popperpad_commons::Result;
use popperpad_net::Store;
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Time for new checks of one game, or of all swaps, in one turn. The check that is under way when it is over is
/// finished. Short enough that a click never waits long.
pub const SLICE: Duration = Duration::from_millis(100);
/// Results remembered so that no answer is checked twice. About 20 MB.
const MOST: usize = 200_000;
/// A check that took longer than this is remembered on the disk, so that a new start does not repeat it.
const DEAR: Duration = Duration::from_millis(10);
/// Results kept on the disk, about 100 bytes each.
const MOST_SAVED: usize = 20_000;
const KIND: &str = "checked";

/// Results of checks. The same question about the same answer has the same result for ever.
#[derive(Default)]
pub struct Checks(Mutex<Table>);

#[derive(Default)]
struct Table {
    results: HashMap<Bytes, Option<u64>>,
    saved: usize,
}

impl Checks {
    pub fn load(store: &Store) -> Result<Self> {
        let saved = store.privates(KIND)?;
        let mut table = Table::default();
        // Old results are only a saving of time. When there are too many, a fresh start costs less than sorting them.
        let full = saved.len() >= MOST_SAVED;
        for (name, value) in saved {
            if full {
                store.drop_private(KIND, &name)?;
                continue;
            }
            let question = hex::decode(name).ok().and_then(|raw| raw.try_into().ok());
            let result = std::str::from_utf8(&value)
                .ok()
                .map(|text| text.parse().ok());
            if let (Some(question), Some(result)) = (question, result) {
                table.results.insert(question, result);
                table.saved += 1;
            }
        }
        Ok(Self(Mutex::new(table)))
    }

    pub fn known(&self, question: &Bytes) -> Option<Result<u64>> {
        let result = *lock(&self.0).results.get(question)?;
        Some(result.map_or_else(|| bad("this answer does not hold"), Ok))
    }

    /// Run a check and remember what came out. Returns that, and the time it took.
    pub fn run(
        &self,
        store: &Store,
        question: Bytes,
        check: impl FnOnce() -> Result<u64>,
    ) -> (Result<u64>, Duration) {
        let began = Instant::now();
        let found = check();
        let took = began.elapsed();
        let result = found.as_ref().ok().copied();
        let mut table = lock(&self.0);
        if table.results.len() >= MOST {
            table.results.clear();
        }
        table.results.insert(question, result);
        if took > DEAR && table.saved < MOST_SAVED {
            let text = result.map_or_else(|| "no".to_owned(), |score| score.to_string());
            // Without room on the disk it is checked again next time, and that is all.
            if store
                .keep_private(KIND, &hex::encode(question), text.as_bytes())
                .is_ok()
            {
                table.saved += 1;
            }
        }
        (found, took)
    }
}

/// The name of a question about an answer.
pub fn question(about: &Ref, shard: Option<u64>, answer: &[u8], seed: Option<&Bytes>) -> Bytes {
    Sha256::new()
        .chain_update(about.0)
        .chain_update(shard.map_or([0xff; 8], u64::to_be_bytes))
        .chain_update(seed.unwrap_or(&[0; 32]))
        .chain_update(answer)
        .finalize()
        .into()
}

/// The engine's world with a limited time for new checks.
pub struct Slice<'a> {
    engine: &'a Engine,
    left: Cell<Duration>,
    /// Answers whose turn has not come.
    waiting: RefCell<BTreeSet<Ref>>,
    /// Whether one was found since the last look. Then what was concluded meanwhile does not count.
    unfinished: Cell<bool>,
}

impl<'a> Slice<'a> {
    pub const fn new(engine: &'a Engine, left: Duration) -> Self {
        Self {
            engine,
            left: Cell::new(left),
            waiting: RefCell::new(BTreeSet::new()),
            unfinished: Cell::new(false),
        }
    }

    /// What `work` makes of this world once every answer in it is either checked or left out, and whether some are.
    pub fn read<T>(&self, work: impl Fn(&Self) -> T) -> (T, bool) {
        loop {
            self.unfinished.set(false);
            let found = work(self);
            // Each time round at least one more answer is left out, so this ends.
            if !self.unfinished.get() {
                return (found, !self.waiting.borrow().is_empty());
            }
        }
    }

    pub const fn left(&self) -> Duration {
        self.left.get()
    }

    /// Whether a check had to wait since the last look.
    pub const fn unfinished(&self) -> bool {
        self.unfinished.get()
    }

    /// The result of a check, or `None` if its turn has not come.
    pub fn check(
        &self,
        question: Bytes,
        answer: &[u8],
        run: impl FnOnce() -> Result<u64>,
    ) -> Option<Result<u64>> {
        if let Some(known) = self.engine.checks.known(&question) {
            return Some(known);
        }
        if self.left.get().is_zero() {
            self.unfinished.set(true);
            self.waiting.borrow_mut().insert(Ref::of(answer));
            return None;
        }
        let (found, took) = self.engine.checks.run(&self.engine.store, question, run);
        self.left.set(self.left.get().saturating_sub(took));
        Some(found)
    }
}

impl World for Slice<'_> {
    fn blob(&self, name: &Ref) -> Option<Arc<[u8]>> {
        if self.waiting.borrow().contains(name) {
            return None;
        }
        self.engine.blob(name)
    }

    fn score(
        &self,
        terms: &Terms,
        shard: Option<u64>,
        answer: &[u8],
        seed: Option<&Bytes>,
    ) -> Result<u64> {
        let question = question(&terms.id, shard, answer, seed);
        let run = || popperpad_kernels::score(terms, shard, answer, seed);
        self.check(question, answer, run)
            .unwrap_or_else(|| bad("not checked yet"))
    }

    fn gap(&self, line: &Ref) -> Option<Ref> {
        self.engine.gap(line)
    }
}
