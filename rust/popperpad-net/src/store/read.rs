//! Looking things up. Lines come back as they were taken in, with both branches of a feed that is split.

use super::schema::SWAPS;
use super::{feed, feed_of, held, known, Db, Feed, Head, Lane, Store, FEED};
use crate::wire::MAX_BATCH;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::terms::Terms;
use popperpad_commons::{entry, Entry};
use popperpad_core::Result;
use rusqlite::{params, Connection, OptionalExtension, ToSql};
use std::cmp::Reverse;
use std::collections::btree_map::Entry as Place;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where a feed stands, as computers tell each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub feed: Key,
    pub seq: u64,
    /// The name of the last line. For a split feed the name of all lines from the split on.
    pub mark: Ref,
    pub split: Option<u64>,
}

/// Lines of one feed, and the number to go on with when not all of them fitted.
pub(crate) struct Part {
    pub lines: Vec<Vec<u8>>,
    pub more: Option<u64>,
}

/// Bytes used on the disk, for the owner to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sizes {
    pub own: u64,
    /// Files that somebody here asked for or made.
    pub kept: u64,
    pub friends: u64,
    pub players: u64,
    pub newcomers: u64,
}

/// Reading a table that is larger than this takes a while, so a relay that is written to all the time does not read it
/// again for every question.
const SLOW: Duration = Duration::from_millis(10);
/// It then spends at most one part in this many of its time on that.
const RARELY: u32 = 20;

/// All feeds in the order of their keys, read again only when something changed.
pub(super) struct Watch {
    db: Connection,
    seen: Option<Seen>,
}

struct Seen {
    version: i64,
    heads: Arc<Vec<Head>>,
    rows: Arc<Vec<Row>>,
    /// When it was read, and how long that took.
    at: Instant,
    took: Duration,
}

impl Watch {
    pub(super) fn new(db: Connection) -> Self {
        Self { db, seen: None }
    }

    /// `lately`: a table from a moment ago will do.
    fn look(&mut self, lately: bool) -> Db<&Seen> {
        // This connection writes nothing, so the number changes with every write by any other.
        let version: i64 = self
            .db
            .pragma_query_value(None, "data_version", |row| row.get(0))?;
        let good = self.seen.as_ref().is_some_and(|seen| {
            seen.version == version
                || lately && seen.took > SLOW && seen.at.elapsed() < seen.took * RARELY
        });
        if !good {
            self.seen = None;
        }
        match &mut self.seen {
            Some(seen) => Ok(seen),
            none => Ok(none.insert(all_feeds(&self.db, version)?)),
        }
    }
}

fn all_feeds(db: &Connection, version: i64) -> Db<Seen> {
    let at = Instant::now();
    let mut find = db.prepare_cached(&format!("{FEED} ORDER BY key"))?;
    let feeds = find
        .query_map([], feed_of)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let rows = feeds.iter().map(Feed::shown).collect();
    Ok(Seen {
        version,
        heads: Arc::new(feeds.into_iter().map(|feed| feed.head).collect()),
        rows: Arc::new(rows),
        at,
        took: at.elapsed(),
    })
}

impl Feed {
    fn shown(&self) -> Row {
        Row {
            feed: self.head.feed,
            seq: self.head.seq,
            mark: self.mark.unwrap_or(self.head.id),
            split: self.head.split,
        }
    }
}

/// Vouches of one person that are looked at. Whoever brought somebody is among the first they vouch for.
const VOUCHES: usize = 16;
/// Steps from one player towards a seat, over all branches. Real ones take a few.
const STEPS: usize = 64;

/// The vouches that can lead from a player to a seat. An invitation counts when both sides vouched, so each step goes
/// from a person to somebody who vouched back. A crowd that vouches for each other costs a fixed amount per player.
fn invitations(db: &Connection, players: Vec<i64>, ids: &mut BTreeSet<i64>) -> Db<()> {
    let sql = "SELECT mine.id, theirs.id, theirs.feed FROM \
               (SELECT id, whom, feed FROM entries WHERE feed = ?1 AND whom IS NOT NULL ORDER BY seq LIMIT ?2) mine \
               JOIN feeds ON feeds.key = mine.whom JOIN entries theirs ON theirs.id = (SELECT min(id) FROM entries \
               WHERE feed = feeds.id AND whom = (SELECT key FROM feeds WHERE id = mine.feed))";
    let mut find = db.prepare_cached(sql)?;
    let mut friends: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for player in players {
        // Each player is looked at alone. Otherwise it would depend on who came first whose friends are found.
        let mut met = BTreeSet::from([player]);
        let (mut todo, mut steps) = (VecDeque::from([player]), 0);
        while let Some(person) = todo.pop_front().filter(|_| steps < STEPS) {
            steps += 1;
            if let Place::Vacant(place) = friends.entry(person) {
                let mut found = Vec::new();
                let mut rows = find.query(params![person, VOUCHES])?;
                while let Some(row) = rows.next()? {
                    ids.extend([row.get::<_, i64>(0)?, row.get(1)?]);
                    found.push(row.get(2)?);
                }
                place.insert(found);
            }
            let known = friends[&person].iter().copied();
            todo.extend(known.filter(|other| met.insert(*other)));
        }
    }
    Ok(())
}

/// A line from our own disk, which was checked when it came in.
fn line(raw: &[u8]) -> Db<Arc<Entry>> {
    Ok(Arc::new(entry::trusted(raw)?))
}

fn lines(db: &Connection, end: &str, values: impl rusqlite::Params) -> Db<Vec<Arc<Entry>>> {
    let mut find = db.prepare_cached(&format!("SELECT raw FROM entries WHERE {end}"))?;
    let mut rows = find.query(values)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(line(
            row.get_ref(0)?.as_blob().map_err(rusqlite::Error::from)?,
        )?);
    }
    Ok(found)
}

/// Lines with the number of the last one, or `last` if there are none.
fn numbered(
    db: &Connection,
    sql: &str,
    values: impl rusqlite::Params,
    last: i64,
) -> Db<(i64, Vec<Arc<Entry>>)> {
    let mut find = db.prepare_cached(sql)?;
    let mut rows = find.query(values)?;
    let (mut last, mut found) = (last, Vec::new());
    while let Some(row) = rows.next()? {
        last = row.get(0)?;
        found.push(line(
            row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?,
        )?);
    }
    Ok((last, found))
}

impl Store {
    // --- feeds --------------------------------------------------------------------------------------------------------

    pub fn head(&self, key: &Key) -> Result<Option<Head>> {
        self.read(|db| Ok(feed(db, *key)?.map(|feed| feed.head)))
    }

    /// Every feed that is here, the one that something last arrived for first. Cheap: it is kept in memory.
    pub fn heads(&self) -> Result<Vec<Head>> {
        let all = held(&self.watch).look(false)?.heads.clone();
        let mut heads = all.to_vec();
        heads.sort_by_key(|head| Reverse(head.touched));
        Ok(heads)
    }

    /// All feeds in the order of their keys.
    pub(crate) fn rows(&self, lately: bool) -> Result<Arc<Vec<Row>>> {
        Ok(held(&self.watch).look(lately)?.rows.clone())
    }

    /// Those of the given feeds that are here.
    pub(crate) fn rows_of(&self, keys: &[Key]) -> Result<Vec<Row>> {
        self.read(|db| {
            let mut found = Vec::new();
            for key in keys {
                found.extend(feed(db, *key)?.as_ref().map(Feed::shown));
            }
            Ok(found)
        })
    }

    /// Lines of one feed as they were signed, from number `from`, at most `most` bytes. Lines with the same number
    /// come together or not at all, so asking again from the next number misses none.
    pub fn raws(&self, key: &Key, from: u64, most: usize) -> Result<Vec<Vec<u8>>> {
        Ok(self.part(key, from, most)?.lines)
    }

    pub(crate) fn part(&self, key: &Key, from: u64, most: usize) -> Result<Part> {
        let sql = "SELECT seq, raw FROM entries WHERE feed = (SELECT id FROM feeds WHERE key = ?) AND seq >= ? \
                   ORDER BY seq, main DESC, id";
        self.read(|db| {
            let mut find = db.prepare_cached(sql)?;
            let mut rows = find.query(params![key.0, from])?;
            let (mut found, mut size): (Vec<(u64, Vec<u8>)>, usize) = (Vec::new(), 0);
            let mut more = None;
            while let (Some(row), None) = (rows.next()?, more) {
                let (seq, raw): (u64, Vec<u8>) = (row.get(0)?, row.get(1)?);
                size += raw.len();
                if size <= most {
                    found.push((seq, raw));
                } else if most >= MAX_BATCH && found.first().is_some_and(|(first, _)| *first == seq)
                {
                    // The limits keep the lines of one number well below a batch. If they ever do not, whoever asks
                    // has to get on all the same.
                    more = Some(seq + 1);
                } else {
                    found.retain(|(other, _)| *other != seq);
                    more = Some(seq);
                }
            }
            Ok(Part {
                lines: found.into_iter().map(|(_, raw)| raw).collect(),
                more,
            })
        })
    }

    /// Whether a line is on the first chain of its feed. Then everything before it is here as well.
    pub fn on_first_chain(&self, id: &Ref) -> Result<bool> {
        let sql = "SELECT 1 FROM entries WHERE ref = ? AND main = 1";
        self.read(|db| Ok(db.prepare_cached(sql)?.exists([id.0])?))
    }

    /// The names of the first lines of a feed, up to number `last`.
    pub fn names(&self, key: &Key, last: u64) -> Result<HashSet<Ref>> {
        let sql = "SELECT ref FROM entries WHERE feed = (SELECT id FROM feeds WHERE key = ?) AND seq <= ? AND main = 1";
        self.read(|db| {
            let mut find = db.prepare_cached(sql)?;
            let names = find.query_map(params![key.0, last], |row| Ok(Ref(row.get(0)?)))?;
            Ok(names.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub(crate) fn has_line(&self, id: &Ref) -> Result<bool> {
        let sql = "SELECT 1 FROM entries WHERE ref = ?";
        self.read(|db| Ok(db.prepare_cached(sql)?.exists([id.0])?))
    }

    /// Up to `count` lines of one feed from number `from`, in the order of their numbers.
    pub fn feed(&self, key: &Key, from: u64, count: usize) -> Result<Vec<Arc<Entry>>> {
        let end = "feed = (SELECT id FROM feeds WHERE key = ?) AND seq >= ? ORDER BY seq, main DESC, id LIMIT ?";
        self.read(|db| lines(db, end, params![key.0, from, count]))
    }

    /// Two lines that together prove to anybody that this key told two stories.
    pub fn proof(&self, key: &Key) -> Result<Option<[Arc<Entry>; 2]>> {
        let end = "id IN (SELECT a FROM forks WHERE feed = (SELECT id FROM feeds WHERE key = ?1) UNION \
                   SELECT b FROM forks WHERE feed = (SELECT id FROM feeds WHERE key = ?1)) ORDER BY seq, id";
        self.read(|db| Ok(lines(db, end, [key.0])?.try_into().ok()))
    }

    /// Everybody here who told two stories.
    pub fn forked(&self) -> Result<Vec<Key>> {
        let sql = "SELECT key FROM forks JOIN feeds ON feeds.id = forks.feed ORDER BY key";
        self.read(|db| {
            let mut find = db.prepare_cached(sql)?;
            let keys = find.query_map([], |row| Ok(Key(row.get(0)?)))?;
            Ok(keys.collect::<rusqlite::Result<_>>()?)
        })
    }

    // --- lines --------------------------------------------------------------------------------------------------------

    pub fn entry(&self, id: &Ref) -> Result<Option<Arc<Entry>>> {
        self.read(|db| Ok(lines(db, "ref = ?", [id.0])?.pop()))
    }

    /// All lines of this kind, the newest arrival first.
    pub fn of_kind(&self, kind: &str) -> Result<Vec<Arc<Entry>>> {
        self.read(|db| lines(db, "kind = ? ORDER BY id DESC", [kind]))
    }

    /// Everything that one person wrote about swaps, in the order of the numbers.
    pub fn swaps_of(&self, key: &Key) -> Result<Vec<Arc<Entry>>> {
        let end =
            format!("feed = (SELECT id FROM feeds WHERE key = ?) AND {SWAPS} ORDER BY seq, id");
        self.read(|db| lines(db, &end, [key.0]))
    }

    /// How many bytes that is.
    pub fn size_of_swaps(&self, key: &Key) -> Result<u64> {
        let sql = format!(
            "SELECT ifnull(sum(length(raw)), 0) FROM entries \
             WHERE feed = (SELECT id FROM feeds WHERE key = ?) AND {SWAPS}"
        );
        self.read(|db| {
            let mut find = db.prepare_cached(&sql)?;
            Ok(find.query_row([key.0], |row| row.get(0))?)
        })
    }

    /// Lines of one kind about one game.
    pub fn of_kind_in(&self, kind: &str, game: &Ref) -> Result<Vec<Arc<Entry>>> {
        self.read(|db| {
            lines(
                db,
                "game = ? AND kind = ? ORDER BY id",
                params![game.0, kind],
            )
        })
    }

    /// The order itself and every line that names it.
    pub fn of_order(&self, order: &Ref) -> Result<Vec<Arc<Entry>>> {
        self.read(|db| lines(db, "job = ? ORDER BY id", [order.0]))
    }

    /// Answers to an order by people of whom some file is here, in the order in which they arrived.
    pub fn answers_with_files(&self, order: &Ref) -> Result<Vec<Arc<Entry>>> {
        let end = "job = ? AND kind = 'deliver' AND EXISTS(SELECT 1 FROM names JOIN blobs ON blobs.ref = names.ref \
                   WHERE names.feed = entries.feed) ORDER BY id";
        self.read(|db| lines(db, end, [order.0]))
    }

    /// What a person last said about themselves.
    pub fn profile(&self, key: &Key) -> Result<Option<Arc<Entry>>> {
        let end = "feed = (SELECT id FROM feeds WHERE key = ?) AND kind = 'profile' ORDER BY seq DESC, main DESC LIMIT 1";
        self.read(|db| Ok(lines(db, end, [key.0])?.pop()))
    }

    /// Everybody this person vouched for, the oldest first.
    pub fn vouches(&self, key: &Key) -> Result<Vec<Arc<Entry>>> {
        let end = "feed = (SELECT id FROM feeds WHERE key = ?) AND whom IS NOT NULL ORDER BY id";
        self.read(|db| lines(db, end, [key.0]))
    }

    /// Everybody who vouched for this person, the oldest first.
    pub fn vouched_for(&self, key: &Key) -> Result<Vec<Arc<Entry>>> {
        self.read(|db| lines(db, "whom = ? ORDER BY id", [key.0]))
    }

    /// Up to `count` such lines that arrived after `last`, and the number to pass next time.
    pub(crate) fn new_vouches(
        &self,
        key: &Key,
        last: i64,
        count: usize,
    ) -> Result<(i64, Vec<Arc<Entry>>)> {
        self.read(|db| {
            let sql = "SELECT id, raw FROM entries WHERE whom = ? AND id > ? ORDER BY id LIMIT ?";
            numbered(db, sql, params![key.0, last, count], last)
        })
    }

    /// The number of the last line that arrived.
    pub fn latest(&self) -> Result<i64> {
        let sql = "SELECT ifnull(max(id), 0) FROM entries";
        self.read(|db| Ok(db.query_row(sql, [], |row| row.get(0))?))
    }

    /// What it takes to read a game: its lines, settlements by the hosts it honors, and the vouches that can lead from
    /// one of its players to a seat. In the order in which they arrived.
    pub fn of_game(&self, terms: &Terms) -> Result<Vec<Arc<Entry>>> {
        self.read(|db| {
            let mut ids: BTreeSet<i64> = BTreeSet::new();
            let mut find = |sql: &str, values: &[&dyn ToSql]| -> Db<()> {
                let mut find = db.prepare_cached(sql)?;
                for id in find.query_map(values, |row| row.get(0))? {
                    ids.insert(id?);
                }
                Ok(())
            };
            find("SELECT id FROM entries WHERE game = ?", &[&terms.id.0])?;
            // What work elsewhere counts depends on the game it was done in, so these lines are needed too.
            for kind in ["settle", "game"] {
                let sql = format!("SELECT id FROM entries WHERE kind = '{kind}' AND feed = (SELECT id FROM feeds WHERE key = ?)");
                for who in &terms.honors {
                    find(&sql, &[&who.0])?;
                }
            }
            let sql = "SELECT DISTINCT feed FROM entries WHERE game = ?";
            let mut players = db.prepare_cached(sql)?;
            let players = players.query_map([terms.id.0], |row| row.get(0))?;
            invitations(db, players.collect::<rusqlite::Result<_>>()?, &mut ids)?;
            let mut read = db.prepare_cached("SELECT raw FROM entries WHERE id = ?")?;
            let mut raw = |id: i64| -> Db<Arc<Entry>> { line(&read.query_row([id], |row| row.get::<_, Vec<u8>>(0))?) };
            ids.into_iter().map(&mut raw).collect()
        })
    }

    /// Up to `count` lines that arrived after `last`, and the number to pass next time.
    pub fn since(&self, last: i64, count: usize) -> Result<(i64, Vec<Arc<Entry>>)> {
        self.read(|db| {
            let sql = "SELECT id, raw FROM entries WHERE id > ? ORDER BY id LIMIT ?";
            numbered(db, sql, params![last, count], last)
        })
    }

    pub fn sizes(&self) -> Result<Sizes> {
        self.read(|db| {
            let sql = "SELECT ifnull(sum(size), 0) FROM blobs WHERE feed IS NULL";
            let kept = db.query_row(sql, [], |row| row.get(0)).optional()?;
            Ok(Sizes {
                own: known::used(db, Lane::Own)?,
                kept: kept.unwrap_or(0),
                friends: known::used(db, Lane::Friend)?,
                players: known::used(db, Lane::Player)?,
                newcomers: known::used(db, Lane::Newcomer)?,
            })
        })
    }
}
