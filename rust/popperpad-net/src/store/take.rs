//! Lines from other computers. Whatever the bytes contain, they are taken in or counted as refused.

use super::schema::{OVERHEAD, PER_NAME};
use super::{
    add_line, cost, feed, get, grow, held, names, new_feed, set, Db, Feed, Lane, Store, Unsure,
};
use popperpad_commons::bind;
use popperpad_commons::entry::{self, MAX_BYTES};
use popperpad_commons::name::{bytes32, Key, Ref};
use popperpad_commons::Entry;
use popperpad_core::Result;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::btree_map::Entry as Slot;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// Lines that one thread checks at a time: about two milliseconds of work, so that starting a thread costs little.
const SHARE: usize = 32;
/// The setting that says that the owner is strict, see [`Store::be_strict`].
const STRICT: &str = "app/strict";
/// Threads that check signatures: enough for the network of a home, and the rest of the computer stays free.
const THREADS: usize = 4;

#[derive(Debug, Clone, Default)]
pub struct Taken {
    pub added: Vec<Arc<Entry>>,
    /// Already here.
    pub copies: usize,
    /// The line before it has not come yet.
    pub waiting: usize,
    /// Not a valid line. Nobody honest passes such a line on.
    pub refused: usize,
    /// Signed with a date before the line it follows, so it was left out. That is the fault of its key and not of
    /// whoever brought it: the line may have waited here, or stand beside the first chain of a split feed there.
    pub backdated: usize,
    /// Feeds that have used up their space.
    pub full: BTreeSet<Key>,
    /// Feeds that were just caught telling two stories.
    pub split: BTreeSet<Key>,
    /// Feeds of which lines were left out that contradict what is here. Only for an owner who believes nothing but
    /// what the second signature covers: then a line that is not covered proves nothing.
    pub beside: BTreeSet<Key>,
    /// For such an owner: the last number of each feed that this batch covers and that is here now.
    pub covered: BTreeMap<Key, u64>,
}

/// Lines whose predecessor has not come yet. Whoever came first leaves first when there are too many.
#[derive(Default)]
pub(super) struct Waiting {
    lines: BTreeMap<(Key, u64), Entry>,
    order: VecDeque<(Key, u64)>,
    bytes: usize,
}

impl Waiting {
    fn add(&mut self, new: Entry, most: usize) {
        let slot = (new.feed, new.seq);
        if self.lines.contains_key(&slot) {
            return;
        }
        self.bytes += weight(&new);
        self.lines.insert(slot, new);
        self.order.push_back(slot);
        while self.bytes > most {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.remove(&oldest);
        }
        // Lines that were taken out leave their place in the order behind.
        if self.order.len() > 2 * self.lines.len() + SHARE {
            self.order.retain(|slot| self.lines.contains_key(slot));
        }
    }

    fn remove(&mut self, slot: &(Key, u64)) -> Option<Entry> {
        let found = self.lines.remove(slot)?;
        self.bytes -= weight(&found);
        Some(found)
    }

    #[cfg(test)]
    pub(super) fn is_within(&self, most: usize) -> bool {
        self.bytes <= most && self.order.len() <= 3 * self.lines.len() + SHARE
    }

    /// Everything of one feed.
    fn drain(&mut self, key: Key) -> Vec<Entry> {
        let slots = self.lines.range((key, 0)..=(key, u64::MAX));
        let slots: Vec<_> = slots.map(|(slot, _)| *slot).collect();
        slots.iter().flat_map(|slot| self.remove(slot)).collect()
    }
}

/// A line in memory: its bytes, and the same again and more for its parts.
fn weight(new: &Entry) -> usize {
    3 * new.raw.len() + 500
}

/// Whose line this is and its number, from the end of the bytes. Enough to pass over a copy before its signature is
/// checked. Exact for every valid line, because nothing after its feed can look like a feed.
pub(crate) fn whose(raw: &[u8]) -> Option<(Key, u64)> {
    /// The longest end of a line, from its feed on: 74 bytes for the feed, 138 for the keys, 26 for the kind, 81 for
    /// the line before, 23 for the number and 139 for the signature.
    const END: usize = 74 + 138 + 26 + 81 + 23 + 139;
    // The cut may fall inside a letter of the body, which does not matter.
    let end = String::from_utf8_lossy(&raw[raw.len().saturating_sub(END)..]);
    let (_, rest) = end.rsplit_once(",\"feed\":\"")?;
    let feed = bytes32(rest.get(..64)?).ok()?;
    let (_, rest) = rest.split_once(",\"seq\":")?;
    let (seq, _) = rest.split_once(',')?;
    Some((Key(feed), seq.parse().ok()?))
}

/// One valid line or none for each of the given bytes, in their order.
///
/// Every signature is checked by itself. Checking many at once would be faster, but it accepts some that the single
/// check refuses, and then two honest readers could disagree about a line for ever.
fn check(raws: &[&[u8]]) -> Vec<Option<Entry>> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    check_on(raws, (raws.len() / SHARE).clamp(1, THREADS.min(cores)))
}

pub(super) fn check_on(raws: &[&[u8]], threads: usize) -> Vec<Option<Entry>> {
    let one = |raw: &&[u8]| entry::read(raw).ok().filter(bind::holds);
    if threads == 1 {
        return raws.iter().map(one).collect();
    }
    std::thread::scope(|scope| {
        let parts = raws.chunks(raws.len().div_ceil(threads));
        let work: Vec<_> = parts
            .map(|part| scope.spawn(move || part.iter().map(one).collect::<Vec<_>>()))
            .collect();
        let done = work.into_iter().map(|thread| thread.join());
        done.flat_map(|part| part.expect("reading a line does not panic"))
            .collect()
    })
}

impl Store {
    /// Accept what is valid, new and in order. An error means that this computer failed, not that the bytes are bad.
    pub fn take<'a>(&self, raws: impl IntoIterator<Item = &'a [u8]>, now: u64) -> Result<Taken> {
        let mut taken = Taken::default();
        let worth = self.read(|db| self.screen(db, raws, &mut taken))?;
        let checked = check(&worth);
        let mut feeds: BTreeMap<Key, Vec<Entry>> = BTreeMap::new();
        for found in checked {
            match found {
                Some(new) => feeds.entry(new.feed).or_default().push(new),
                None => taken.refused += 1,
            }
        }
        if feeds.is_empty() {
            return Ok(taken);
        }
        self.write(|db| {
            for (key, mut new) in feeds {
                // Of two lines with one number, the first to come stays the first.
                new.sort_by_key(|line| line.seq);
                self.take_feed(db, key, new.into(), now, &mut taken)?;
            }
            let mine = |line: &Arc<Entry>| line.feed == self.me.id;
            if taken.added.iter().any(mine) && get(db, "unsure")?.is_none() {
                // This computer did not write that line, so another one uses the same key.
                set(db, "unsure", Unsure::Behind.name())?;
            }
            self.make_room(db, now)
        })?;
        Ok(taken)
    }

    /// Leave out what is not worth checking a signature: copies, and lines of feeds that are full.
    fn screen<'a>(
        &self,
        db: &Connection,
        raws: impl IntoIterator<Item = &'a [u8]>,
        taken: &mut Taken,
    ) -> Db<Vec<&'a [u8]>> {
        let mut feeds: BTreeMap<Key, Option<Feed>> = BTreeMap::new();
        let mut same =
            db.prepare_cached("SELECT 1 FROM entries WHERE feed = ? AND seq = ? AND raw = ?")?;
        let mut worth = Vec::new();
        for raw in raws {
            let Some((key, seq)) = Some(raw)
                .filter(|raw| raw.len() <= MAX_BYTES)
                .and_then(whose)
            else {
                taken.refused += 1;
                continue;
            };
            let known: &Option<Feed> = match feeds.entry(key) {
                Slot::Occupied(known) => known.into_mut(),
                Slot::Vacant(slot) => slot.insert(feed(db, key)?),
            };
            if let Some(Feed {
                row, head, apart, ..
            }) = known
            {
                if same.exists(params![row, seq, raw])? {
                    taken.copies += 1;
                    continue;
                }
                let size = raw.len() as u64;
                let full = match head.split {
                    Some(_) => apart + size > self.limits.apart,
                    // A line with a number that is taken may prove something, however full the feed is.
                    None => seq > head.seq && head.bytes + size > self.limits.feed(head.lane),
                };
                if full {
                    taken.full.insert(key);
                    continue;
                }
            }
            worth.push(raw);
        }
        Ok(worth)
    }

    /// Whether a feed and its lane can take more on top of what is written down.
    fn fits_lane(&self, db: &Connection, lane: Lane, bytes: u64, more: u64) -> Db<bool> {
        Ok(bytes + more <= self.limits.feed(lane) && self.has_room(db, lane, more)?)
    }

    /// Valid lines of one feed in the order of their numbers.
    fn take_feed(
        &self,
        db: &Connection,
        key: Key,
        todo: VecDeque<Entry>,
        now: u64,
        taken: &mut Taken,
    ) -> Db<()> {
        if strict(db)? {
            self.take_covered(db, key, todo, now, taken)
        } else {
            self.take_lines(db, key, todo, now, taken, true)
        }
    }

    /// The same. `proves` says whether a line that contradicts what is here shows that its author told two stories.
    fn take_lines(
        &self,
        db: &Connection,
        key: Key,
        mut todo: VecDeque<Entry>,
        now: u64,
        taken: &mut Taken,
        proves: bool,
    ) -> Db<()> {
        let known = feed(db, key)?;
        if known.as_ref().is_some_and(|feed| feed.head.split.is_some()) {
            if !proves {
                taken.beside.insert(key);
                return Ok(());
            }
            return self.take_apart(db, key, todo, now, taken);
        }
        let mut end = End::of(known.as_ref());
        let lane = match &known {
            Some(feed) => feed.head.lane,
            None => self.lane(db, key)?,
        };
        while let Some(new) = todo.pop_front() {
            match end.place(db, &new)? {
                Place::Copy => taken.copies += 1,
                Place::Backdated => taken.backdated += 1,
                Place::Later => {
                    held(&self.waiting).add(new, self.limits.waiting);
                    taken.waiting += 1;
                }
                Place::Next => {
                    let size = cost(&new, names(&new.body).len());
                    if !self.fits_lane(db, lane, end.bytes, end.more + size)? {
                        taken.full.insert(key);
                        break;
                    }
                    let row = match end.row {
                        Some(row) => row,
                        None => new_feed(db, &new, lane, now)?,
                    };
                    end.more += add_line(db, row, &new, true)?;
                    if let Some(next) = held(&self.waiting).remove(&(key, new.seq + 1)) {
                        todo.push_front(next);
                    }
                    let new = Arc::new(new);
                    (end.row, end.last) = (Some(row), Some((new.seq, new.id, new.at)));
                    end.newest = Some(new.clone());
                    taken.added.push(new);
                }
                Place::Contradicts if !proves => {
                    taken.beside.insert(key);
                }
                Place::Contradicts => {
                    end.write(db, now)?;
                    todo.push_front(new);
                    todo.extend(held(&self.waiting).drain(key));
                    taken.split.insert(key);
                    return self.take_apart(db, key, todo, now, taken);
                }
            }
        }
        end.write(db, now)
    }

    /// Lines of a feed that is split or about to be, in any order. They are kept beside the first chain.
    fn take_apart(
        &self,
        db: &Connection,
        key: Key,
        todo: VecDeque<Entry>,
        now: u64,
        taken: &mut Taken,
    ) -> Db<()> {
        let Some(Feed {
            row, head, apart, ..
        }) = feed(db, key)?
        else {
            return Ok(());
        };
        let (mut split, mut more) = (head.split, 0);
        for new in todo {
            let mut here = db.prepare_cached("SELECT 1 FROM entries WHERE ref = ?")?;
            if here.exists([new.id.0])? {
                taken.copies += 1;
                continue;
            }
            let size = more + cost(&new, names(&new.body).len());
            let fits = apart + size <= self.limits.apart
                && self.fits_lane(db, head.lane, head.bytes, size)?;
            // The first one is the proof, and that has to be kept.
            if split.is_some() && !fits {
                taken.full.insert(key);
                continue;
            }
            // A line that does not follow the first chain has another line before it, be it here or not.
            let before = new.seq.saturating_sub(1);
            let twice = match line_at(db, row, before)? {
                first if new.seq == 0 || first == new.prev => new.seq,
                _ => before,
            };
            more += add_line(db, row, &new, false)?;
            if split.is_none() {
                let sql = "INSERT INTO forks SELECT ?1, id, ?2, ?3 FROM entries \
                           WHERE feed = ?1 AND seq = ?4 AND main = 1";
                db.execute(sql, params![row, db.last_insert_rowid(), now, twice])?;
            }
            split = Some(split.map_or(twice, |split| split.min(twice)));
            taken.added.push(Arc::new(new));
        }
        let Some(split) = split.filter(|_| more > 0) else {
            return Ok(());
        };
        let sql = "UPDATE feeds SET split = ?1, mark = ?2, apart = apart + ?3, bytes = bytes + ?3, touched = ?4 \
                   WHERE id = ?5";
        let mark = mark(db, row, split)?;
        db.prepare_cached(sql)?
            .execute(params![split, mark.0, more, now, row])?;
        Ok(())
    }
}

/// Whether the owner only believes what the second signature covers.
fn strict(db: &Connection) -> Db<bool> {
    Ok(get(db, STRICT)?.is_some())
}

/// Part of a batch that the second key of its feed stands behind.
struct Covered {
    /// The line before it, if it does not begin with the first line of all.
    before: Option<Ref>,
    first: u64,
    /// The last covered line, and the line with the signature. That one is not covered itself: whoever can forge the
    /// first signature can write a copy of it with another date.
    last: u64,
    bind: Ref,
    /// Without those that were here already, so this can be empty.
    lines: BTreeSet<Ref>,
}

/// The parts of a batch that are covered. There is more than one if somebody told two stories and signed both twice.
///
/// Those come first that leave the lines before them last. What is here already up to such a point is covered by them, and
/// that has to show before another part is compared with it.
fn covered(batch: &VecDeque<Entry>) -> Vec<Covered> {
    let by_name: BTreeMap<Ref, &Entry> = batch.iter().map(|line| (line.id, line)).collect();
    let mut binds: Vec<&Entry> = batch
        .iter()
        .filter(|line| line.kind == bind::KIND)
        .collect();
    binds.sort_by_key(|line| (Reverse(line.seq), line.id));
    let mut found: Vec<Covered> = Vec::new();
    for bind in binds {
        // A signature on what is covered already says nothing new.
        let old = |part: &Covered| bind.prev.is_none_or(|last| part.lines.contains(&last));
        if found.iter().any(old) {
            continue;
        }
        let mut lines = BTreeSet::new();
        let (mut before, mut first) = (bind.prev, bind.seq);
        while let Some(line) = before.and_then(|name| by_name.get(&name)) {
            lines.insert(line.id);
            (before, first) = (line.prev, line.seq);
        }
        if let Some(last) = bind.seq.checked_sub(1) {
            found.push(Covered {
                before,
                first,
                last,
                bind: bind.id,
                lines,
            });
        }
    }
    found.sort_by_key(|part| Reverse(part.first));
    found
}

/// Where covered lines belong in a feed.
enum Fits {
    /// Nothing here contradicts them.
    Follows,
    /// From this number on they, or the signature itself, contradict lines that nobody signed twice. Those may be forged.
    TakesPlace(u64),
    /// They contradict lines that are covered as well. Only the owner of both keys can have written both.
    TwoStories,
    /// The line before them is not in the first chain. If two stories are here already, they may go on with the other one.
    Nowhere,
}

impl Store {
    /// For an owner who only believes what the second signature covers. Lines that somebody forged leave when covered
    /// ones come, so it does not matter who came first. **A covered line never leaves for another one.** A page may rest
    /// on it, and somebody may have worked for it. Whoever signs two stories twice has told two stories, and is treated
    /// like anybody who did that without the switch.
    fn take_covered(
        &self,
        db: &Connection,
        key: Key,
        mut todo: VecDeque<Entry>,
        now: u64,
        taken: &mut Taken,
    ) -> Db<()> {
        let parts = covered(&todo);
        for part in &parts {
            let mine = |line: &Entry| line.id == part.bind || part.lines.contains(&line.id);
            let (lines, rest) = todo.into_iter().partition(mine);
            todo = rest;
            let fits = match feed(db, key)? {
                Some(here) => where_it_fits(db, &here, part)?,
                None if part.first == 0 => Fits::Follows,
                None => Fits::Nowhere,
            };
            let mut proves = feed(db, key)?.is_some_and(|here| here.head.split.is_some());
            // What waits for the lines before it must not get ahead of these.
            let mut waiting = held(&self.waiting);
            for line in &lines {
                waiting.remove(&(key, line.seq));
            }
            drop(waiting);
            match fits {
                Fits::Nowhere => {}
                Fits::Follows => {
                    taken.covered.insert(key, part.last);
                }
                // What is in our own diary was written here. And where two covered stories are here already, nothing
                // leaves any more: these lines go beside them.
                Fits::TakesPlace(from) if key != self.me.id && !proves => {
                    let here = feed(db, key)?.expect("a feed that parts");
                    cut(db, here.row, from, now)?;
                    taken.covered.insert(key, part.last);
                }
                Fits::TakesPlace(_) | Fits::TwoStories => proves = true,
            }
            self.take_lines(db, key, lines, now, taken, proves)?;
        }
        // Whatever somebody forges in our own name, only what we signed twice can be from another copy of us.
        if key != self.me.id && !todo.is_empty() {
            self.take_lines(db, key, todo, now, taken, false)?;
        }
        Ok(())
    }

    /// Believe only what the second signature covers, or trust the first one again. What stands beside the first chain
    /// of a diary is sorted in again, as if it came now. So what is covered stays, whichever came first, and the rest
    /// proves nothing any more and leaves. Without the switch it comes back from others.
    pub fn be_strict(&self, strict: bool, now: u64) -> Result<()> {
        self.write(|db| {
            if !strict {
                return super::unset(db, STRICT);
            }
            set(db, STRICT, "1")?;
            let mut find = db.prepare("SELECT id, key FROM feeds WHERE split IS NOT NULL")?;
            let feeds = find.query_map([], |row| Ok((row.get(0)?, Key(row.get(1)?))))?;
            for (id, key) in feeds.collect::<rusqlite::Result<Vec<(i64, Key)>>>()? {
                let sql =
                    "SELECT raw FROM entries WHERE feed = ? AND main IS NULL ORDER BY seq, id";
                let mut find = db.prepare_cached(sql)?;
                let raws = find.query_map([id], |row| row.get::<_, Vec<u8>>(0))?;
                let mut beside = VecDeque::new();
                for raw in raws {
                    beside.push_back(entry::read(&raw?)?);
                }
                tidy(db, id)?;
                self.take_covered(db, key, beside, now, &mut Taken::default())?;
            }
            Ok(())
        })
    }

    pub fn is_strict(&self) -> Result<bool> {
        self.read(strict)
    }
}

/// Compare covered lines with what is here.
fn where_it_fits(db: &Connection, here: &Feed, part: &Covered) -> Db<Fits> {
    if let Some(before) = part.before {
        let first = part.first.checked_sub(1);
        let ours = first.map(|seq| line_at(db, here.row, seq)).transpose()?;
        if ours.flatten() != Some(before) {
            return Ok(Fits::Nowhere);
        }
    }
    let mut find = db.prepare_cached(
        "SELECT seq, ref FROM entries WHERE feed = ? AND seq BETWEEN ? AND ? AND main = 1 ORDER BY seq",
    )?;
    let ours = find.query_map(params![here.row, part.first, part.last], |row| {
        Ok((row.get::<_, u64>(0)?, Ref(row.get(1)?)))
    })?;
    for line in ours {
        let (seq, id) = line?;
        if !part.lines.contains(&id) {
            return Ok(match is_covered(db, here.row, seq)? {
                true => Fits::TwoStories,
                false => Fits::TakesPlace(seq),
            });
        }
    }
    // Something else may stand where the signature belongs, and then nothing here would show that these lines are
    // covered. Another copy of the signature does.
    let seq = part.last + 1;
    let sql = "SELECT 1 FROM entries WHERE feed = ? AND seq = ? AND main = 1 AND kind != ?";
    let other = db
        .prepare_cached(sql)?
        .exists(params![here.row, seq, bind::KIND])?;
    Ok(match other && !is_covered(db, here.row, seq)? {
        true => Fits::TakesPlace(seq),
        false => Fits::Follows,
    })
}

/// Whether a second signature in the first chain of a feed covers the line with this number. Every one that is here holds.
fn is_covered(db: &Connection, feed: i64, seq: u64) -> Db<bool> {
    let sql = "SELECT 1 FROM entries WHERE feed = ? AND seq > ? AND main = 1 AND kind = ?";
    let mut find = db.prepare_cached(sql)?;
    Ok(find.exists(params![feed, seq, bind::KIND])?)
}

/// Take the lines of a feed away from number `from` on. None of them is covered, and nothing stands beside them.
fn cut(db: &Connection, feed: i64, from: u64, now: u64) -> Db<()> {
    if from == 0 {
        // Nothing is left of it. It keeps its place among the known ones by its key.
        return super::known::drop_feed(db, feed);
    }
    db.prepare_cached("DELETE FROM entries WHERE feed = ? AND seq >= ? AND main = 1")?
        .execute(params![feed, from])?;
    tidy(db, feed)?;
    let sql = "SELECT raw FROM entries WHERE feed = ? AND seq = ? AND main = 1";
    let raw: Vec<u8> = db
        .prepare_cached(sql)?
        .query_row(params![feed, from - 1], |row| row.get(0))?;
    grow(db, feed, &entry::read(&raw)?, 0, now)
}

/// Leave only the first chain of a feed, and work out again what it takes up.
fn tidy(db: &Connection, feed: i64) -> Db<()> {
    db.prepare_cached("DELETE FROM forks WHERE feed = ?")?
        .execute([feed])?;
    db.prepare_cached("DELETE FROM entries WHERE feed = ? AND main IS NULL")?
        .execute([feed])?;
    let sql = "UPDATE feeds SET split = NULL, mark = NULL, apart = 0, bytes = \
               (SELECT ifnull(sum(length(raw) + ?2), 0) FROM entries WHERE feed = ?1) + \
               (SELECT count(*) * ?3 FROM names WHERE feed = ?1) + \
               (SELECT ifnull(sum(size), 0) FROM blobs WHERE feed = ?1) WHERE id = ?1";
    db.prepare_cached(sql)?
        .execute(params![feed, OVERHEAD, PER_NAME])?;
    Ok(())
}

/// Where a line belongs in the first chain of a feed.
enum Place {
    Copy,
    Next,
    /// Lines between are still missing.
    Later,
    /// Signed as the next line, but with a date before the one it follows.
    Backdated,
    /// Its key has used one number for two different lines.
    Contradicts,
}

/// The end of a feed while a batch is taken in.
struct End {
    row: Option<i64>,
    /// Number, name and date.
    last: Option<(u64, Ref, u64)>,
    /// What the feed takes up without this batch.
    bytes: u64,
    /// What this batch adds, and its last line.
    more: u64,
    newest: Option<Arc<Entry>>,
}

impl End {
    fn of(feed: Option<&Feed>) -> Self {
        Self {
            row: feed.map(|feed| feed.row),
            last: feed.map(|Feed { head, .. }| (head.seq, head.id, head.at)),
            bytes: feed.map_or(0, |feed| feed.head.bytes),
            more: 0,
            newest: None,
        }
    }

    fn place(&self, db: &Connection, new: &Entry) -> Db<Place> {
        let (Some((seq, id, at)), Some(row)) = (self.last, self.row) else {
            return Ok(if new.seq == 0 {
                Place::Next
            } else {
                Place::Later
            });
        };
        Ok(if new.seq > seq + 1 {
            Place::Later
        } else if new.seq <= seq {
            match line_at(db, row, new.seq)? {
                // The same words signed twice are still the same words.
                Some(old) if old == new.id => Place::Copy,
                _ => Place::Contradicts,
            }
        } else if new.prev != Some(id) {
            Place::Contradicts
        } else if new.at < at {
            Place::Backdated
        } else {
            Place::Next
        })
    }

    fn write(&self, db: &Connection, now: u64) -> Db<()> {
        match (&self.newest, self.row) {
            (Some(last), Some(row)) => grow(db, row, last, self.more, now),
            _ => Ok(()),
        }
    }
}

/// The line of the first chain with this number.
fn line_at(db: &Connection, feed: i64, seq: u64) -> Db<Option<Ref>> {
    let sql = "SELECT ref FROM entries WHERE feed = ? AND seq = ? AND main = 1";
    let mut find = db.prepare_cached(sql)?;
    let id = find.query_row(params![feed, seq], |row| Ok(Ref(row.get(0)?)));
    Ok(id.optional()?)
}

/// One name for all lines from a number on, whatever the order they came in and whichever came first.
fn mark(db: &Connection, feed: i64, split: u64) -> Db<Ref> {
    let sql = "SELECT ref FROM entries WHERE feed = ? AND seq >= ? ORDER BY ref";
    let mut find = db.prepare_cached(sql)?;
    let mut all = Sha256::new_with_prefix(b"popperpad/commons/split/1\n");
    for id in find.query_map(params![feed, split], |row| row.get::<_, [u8; 32]>(0))? {
        all.update(id?);
    }
    Ok(Ref(all.finalize().into()))
}
