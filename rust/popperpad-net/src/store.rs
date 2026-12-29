//! What this computer keeps: its own feed, copies of other people's, the files they name, and a few secrets.
//!
//! One SQLite file. A line of our own, the bytes it names and the secrets behind it land in one transaction, so a
//! crash leaves all of them or none. Other people's lines come in only through [`Store::take`], in order and after a
//! check of the signature.
//!
//! Disk space is split into lanes that cannot take from each other. New keys cost nothing to make, so a crowd of them
//! shares one fixed lane, where the longest silent leave first. Nobody in the other lanes ever has to leave for them.
//!
//! A key that signed two different lines with one number is split. The chain that was here first is frozen from that
//! number on. Lines that contradict it are kept beside it, within limits, because a game may have been settled on
//! either branch, and because the two lines together prove what the key did.
//!
//! Every method may be called from any thread. Readers never wait for a writer.

mod blobs;
#[cfg(test)]
pub(crate) mod crash_tests;
mod known;
mod read;
mod schema;
mod take;
#[cfg(test)]
mod tests;

use crate::identity::{self, step, Me};
use popperpad_commons::bind;
use popperpad_commons::entry::{self, Draft};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::page::MAX_PAGE;
use popperpad_commons::value::{bad, key, reference};
use popperpad_commons::Entry;
use popperpad_core::{Error, Json, Result};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use schema::{connect, prepare, say, Db, OVERHEAD, PER_NAME};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub use known::Peer;
pub use read::{Row, Sizes};
pub(crate) use take::whose;
pub use take::Taken;

const FILE: &str = "commons.db";
/// A round's page is the largest thing a line names. Longer files travel in pieces.
pub const MAX_BLOB: usize = MAX_PAGE;
/// Seconds a clock may be set back before writing stops. Normal corrections are smaller.
const CLOCK_SLIP: u64 = 300;
/// Connections kept open for the next reader: about as many as read at the same moment.
const READERS: usize = 8;
/// The class of the error that [`Store::append`] gives while [`Store::unsure`] has a reason.
pub const NOT_SURE: &str = "NotSure";

/// Whose disk space somebody uses, the most protected first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lane {
    Own,
    Friend,
    Player,
    Newcomer,
}

impl Lane {
    fn of(number: i64) -> Self {
        match number {
            0 => Self::Own,
            1 => Self::Friend,
            2 => Self::Player,
            _ => Self::Newcomer,
        }
    }
}

/// How much disk and memory the lines and files of others may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes for everything others wrote: two million lines, unnoticed on a laptop.
    pub disk: u64,
    /// One part in this many is for strangers: room for tens of thousands, and little to lose.
    pub newcomers: u64,
    /// One part in this many is for people in games we joined, where most of the traffic is.
    pub players: u64,
    /// No stranger fills more than one part in this many of the strangers' lane.
    pub one_newcomer: u64,
    /// And nobody we know more than one part in this many of theirs.
    pub one_known: u64,
    /// Bytes for the lines of one split key that contradict the first chain: about 400 lines, a long game.
    pub apart: u64,
    /// Bytes of lines whose predecessor has not come yet, kept in memory.
    pub waiting: usize,
    /// Addresses heard from others: more than are ever tried in a day.
    pub addresses: usize,
    /// Strangers remembered after they left, so that they do not come straight back (6 MB).
    pub gone: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            disk: 2 << 30,
            newcomers: 8,
            players: 2,
            one_newcomer: 16,
            one_known: 16,
            apart: 256 << 10,
            waiting: 4 << 20,
            addresses: 256,
            gone: 65_536,
        }
    }
}

impl Limits {
    /// Bytes for one lane. Our own lines have no limit.
    #[must_use]
    pub fn lane(&self, lane: Lane) -> u64 {
        let part = |parts: u64| self.disk / parts.max(1);
        let (newcomers, players) = (part(self.newcomers), part(self.players));
        match lane {
            Lane::Own => u64::MAX,
            Lane::Friend => self.disk.saturating_sub(newcomers + players),
            Lane::Player => players,
            Lane::Newcomer => newcomers,
        }
    }

    /// Bytes for one person in a lane.
    #[must_use]
    pub fn feed(&self, lane: Lane) -> u64 {
        match lane {
            Lane::Own => u64::MAX,
            Lane::Newcomer => self.lane(lane) / self.one_newcomer.max(1),
            Lane::Friend | Lane::Player => self.lane(lane) / self.one_known.max(1),
        }
    }
}

/// Where one feed stands on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub feed: Key,
    pub seq: u64,
    pub id: Ref,
    /// The date of the last line.
    pub at: u64,
    pub lane: Lane,
    pub bytes: u64,
    /// When something last arrived.
    pub touched: u64,
    /// The first number that this key used for two different lines. Nothing from there on can be relied on.
    pub split: Option<u64>,
}

/// Why this computer writes nothing for now. Two copies of one key that both write contradict each other, and that
/// cannot be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsure {
    /// The key came back from its twelve words. It may have written lines that are not here yet.
    Restored,
    /// The files were copied or restored from a backup. The original may have written more.
    Copied,
    /// Lines of this key came in that were not written here.
    Behind,
}

impl Unsure {
    const fn name(self) -> &'static str {
        match self {
            Self::Restored => "restored",
            Self::Copied => "copied",
            Self::Behind => "behind",
        }
    }

    fn of(name: &str) -> Self {
        match name {
            "restored" => Self::Restored,
            "behind" => Self::Behind,
            _ => Self::Copied,
        }
    }

    /// One sentence for the owner.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Restored | Self::Copied => {
                "Waiting to hear from another computer what you wrote before, so that nothing contradicts it."
            }
            Self::Behind => {
                "Another copy of this computer's files is writing under the same name. Use only one of them, and \
                 confirm which."
            }
        }
    }
}

pub struct Store {
    path: PathBuf,
    me: Me,
    limits: Limits,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
    watch: Mutex<read::Watch>,
    waiting: Mutex<take::Waiting>,
    spare: Mutex<Spare>,
}

/// Lines that are kept beside the disk, see [`Store::seek`].
#[derive(Default)]
struct Spare {
    /// What each game looks for, and how many bytes of it are here.
    sought: BTreeMap<Ref, (BTreeSet<Ref>, usize)>,
    lines: BTreeMap<Ref, Arc<Entry>>,
    bytes: usize,
    /// How many lines ever came.
    count: u64,
}

impl Spare {
    /// Work out again what is here, and let go of what nobody looks for.
    fn count_again(&mut self) {
        let Self { sought, lines, .. } = self;
        lines.retain(|name, _| sought.values().any(|(names, _)| names.contains(name)));
        self.bytes = lines.values().map(|line| line.raw.len()).sum();
        for (names, bytes) in sought.values_mut() {
            let here = names.iter().filter_map(|name| lines.get(name));
            *bytes = here.map(|line| line.raw.len()).sum();
        }
    }
}

/// Bytes of such lines for one game, and for all together. Most lines have less than a kilobyte, so a game has room for
/// four thousand at least. No game can take the room of the others, as long as the owner follows fewer than eight that
/// need it.
const SPARE_OF_ONE: usize = 4 << 20;
const MOST_SPARE: usize = 8 * SPARE_OF_ONE;

/// This computer's identity and store, made without a question on the first start.
pub fn open_home(home: &Path) -> Result<Store> {
    open_home_with(home, Limits::default())
}

pub fn open_home_with(home: &Path, limits: Limits) -> Result<Store> {
    identity::private_folder(home)?;
    let _alone = lock(&home.join("lock"))?;
    identity::restore_prepared(home)?;
    let path = home.join(FILE);
    let new = !identity::has_key(home);
    prepare(&path, new)?;
    if new {
        let db = connect(&path, false)?;
        // Said before a key was made, so a crash in between asks nobody anything.
        if get(&db, "unused")?.is_none() {
            return bad(
                "The key of this computer is missing. Type in your twelve words to bring it back.",
            );
        }
        identity::make(home)?;
    }
    Store::open(path, identity::load(home)?, limits)
}

/// Two programs that start at the same moment must not both make a key.
fn lock(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .map_err(|error| identity::os(&error, path))?;
    file.lock().map_err(|error| identity::os(&error, path))?;
    Ok(file)
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere has rolled its transaction back, so what the lock protects is whole.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Store {
    fn open(path: PathBuf, me: Me, limits: Limits) -> Result<Self> {
        let store = Self {
            writer: Mutex::new(connect(&path, true)?),
            readers: Mutex::new(Vec::new()),
            watch: Mutex::new(read::Watch::new(connect(&path, false)?)),
            waiting: Mutex::default(),
            spare: Mutex::default(),
            path,
            me,
            limits,
        };
        store.settle_in()?;
        Ok(store)
    }

    #[must_use]
    pub fn me(&self) -> &Me {
        &self.me
    }

    /// The home of this computer.
    #[must_use]
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(&self.path)
    }

    #[must_use]
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Lines that something the owner follows rests on and that are not on the disk. A sync asks others for them by
    /// name. They are kept in memory beside everything else, with a limit of their own, so nobody can make a game
    /// unreadable by filling the space of its people, and nobody can fill the disk this way. Whatever is not named any
    /// more goes.
    pub fn seek(&self, lines: BTreeMap<Ref, BTreeSet<Ref>>) {
        let mut spare = held(&self.spare);
        spare.sought = lines
            .into_iter()
            .map(|(game, names)| (game, (names, 0)))
            .collect();
        spare.count_again();
    }

    /// Up to `most` lines that are sought and not here, in a random order.
    pub(crate) fn sought(&self, most: usize) -> Result<Vec<Ref>> {
        let missing: Vec<Ref> = {
            let spare = held(&self.spare);
            let open = |name: &&Ref| !spare.lines.contains_key(*name);
            let sought = spare.sought.values().flat_map(|(names, _)| names);
            let missing: BTreeSet<Ref> = sought.filter(open).copied().collect();
            missing.into_iter().collect()
        };
        let mut found = Vec::new();
        for name in missing {
            if !self.has_line(&name)? {
                found.push(name);
            }
        }
        for at in 0..found.len().min(most) {
            let random = u64::from_be_bytes(identity::random()?);
            let left = (found.len() - at) as u64;
            found.swap(at, at + (random % left) as usize);
        }
        found.truncate(most);
        Ok(found)
    }

    /// Keep a valid line if a game looks for it and has room. True if it is new.
    pub fn spare(&self, line: Entry) -> bool {
        let mut spare = held(&self.spare);
        let (name, size) = (line.id, line.raw.len());
        if spare.lines.contains_key(&name) || spare.bytes + size > MOST_SPARE {
            return false;
        }
        let mut found = false;
        for (names, bytes) in spare.sought.values_mut() {
            if names.contains(&name) && *bytes + size <= SPARE_OF_ONE {
                *bytes += size;
                found = true;
            }
        }
        if found {
            spare.bytes += size;
            spare.count += 1;
            spare.lines.insert(name, Arc::new(line));
        }
        found
    }

    /// The lines that were sought and found.
    #[must_use]
    pub fn spares(&self) -> BTreeMap<Ref, Arc<Entry>> {
        held(&self.spare).lines.clone()
    }

    /// How many ever were.
    #[must_use]
    pub fn spare_count(&self) -> u64 {
        held(&self.spare).count
    }

    /// A line by its name, wherever it is kept.
    pub fn line(&self, name: &Ref) -> Result<Option<Arc<Entry>>> {
        if let Some(line) = held(&self.spare).lines.get(name) {
            return Ok(Some(line.clone()));
        }
        self.entry(name)
    }

    /// Everything `work` does, or nothing. It is on the disk when this returns.
    fn write<T>(&self, work: impl FnOnce(&Connection) -> Db<T>) -> Result<T> {
        let mut db = held(&self.writer);
        let change = || -> Db<T> {
            let all = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            step();
            let out = work(&all)?;
            step();
            all.commit()?;
            step();
            Ok(out)
        };
        Ok(change()?)
    }

    /// Everything read in `work` is from one moment.
    fn read<T>(&self, work: impl FnOnce(&Connection) -> Db<T>) -> Result<T> {
        let kept = held(&self.readers).pop();
        let mut db = match kept {
            Some(db) => db,
            None => connect(&self.path, false)?,
        };
        let look = |db: &mut Connection| -> Db<T> { work(&*db.transaction()?) };
        let out = look(&mut db)?;
        let mut readers = held(&self.readers);
        if readers.len() < READERS {
            readers.push(db);
        }
        Ok(out)
    }

    // --- whose store this is, and whether it may write ---------------------------------------------------------------

    /// Notice a restored key or a copied folder. Either may be behind what the same key wrote before.
    fn settle_in(&self) -> Result<()> {
        let info = fs::metadata(&self.path).map_err(|error| identity::os(&error, &self.path))?;
        // The number of a disk may change when the computer starts again. That of a file on it does not.
        let place = info.ino().to_string();
        self.write(|db| {
            let (me, was, unused) = (self.me.id, get(db, "me")?, get(db, "unused")?);
            if was.as_deref() != Some(&*me.to_string()) {
                set(db, "me", &me.to_string())?;
                if let Some(before) = was {
                    // The person who was here before stays a friend of the one who is back.
                    let before = Key::parse(&before)?;
                    known::remember(db, before, "contact")?;
                    self.relane(db, before)?;
                }
                self.relane(db, me)?;
                if unused.is_none() {
                    set(db, "unsure", Unsure::Restored.name())?;
                }
                unset(db, "unused")?;
            } else if get(db, "place")?.as_deref() != Some(&*place) {
                set(db, "unsure", Unsure::Copied.name())?;
            }
            set(db, "place", &place)
        })
    }

    /// Why writing is blocked. A sync lifts it once a peer has shown how far this feed goes, and the owner can do so
    /// with [`Store::confirm`].
    pub fn unsure(&self) -> Result<Option<Unsure>> {
        self.read(|db| Ok(get(db, "unsure")?.map(|name| Unsure::of(&name))))
    }

    /// The owner says that this key wrote nothing that is not here, or a peer showed that.
    pub fn confirm(&self) -> Result<()> {
        self.write(|db| unset(db, "unsure"))
    }

    // --- our own lines ------------------------------------------------------------------------------------------------

    /// Sign and keep one line with the bytes it names and the secrets it commits to, each with its kind and name. All
    /// of it or nothing.
    ///
    /// When this returns, everything is on the disk. Nothing leaves the computer before that.
    pub fn append(
        &self,
        kind: &str,
        body: Json,
        now: u64,
        blobs: &[Vec<u8>],
        private: &[(&str, &str, Vec<u8>)],
    ) -> Result<Arc<Entry>> {
        if blobs.iter().any(|data| !fits(data)) {
            return bad("a file is empty or too large");
        }
        self.write(|db| {
            let feed = self.may_write(db, now)?;
            let new = self.next(feed.as_ref(), kind, body, now)?;
            for (kind, name, value) in private {
                keep_private(db, kind, name, value)?;
                step();
            }
            for data in blobs {
                self.keep_own(db, data, now)?;
                step();
            }
            self.add_own(db, feed.as_ref(), new, now)
        })
    }

    /// Our own feed so far, or why nothing may be added to it.
    fn may_write(&self, db: &Connection, now: u64) -> Db<Option<Feed>> {
        if let Some(name) = get(db, "unsure")? {
            return Err(Error::new(NOT_SURE, Unsure::of(&name).text()).into());
        }
        let feed = feed(db, self.me.id)?;
        let last = feed.as_ref().map(|feed| &feed.head);
        if last.is_some_and(|head| head.split.is_some()) {
            return say(
                "This key has told two different stories, so nobody can follow it any further.",
            );
        }
        if last.is_some_and(|head| now + CLOCK_SLIP < head.at) {
            return say("The clock of this computer is behind the last thing you wrote. Set it right first.");
        }
        Ok(feed)
    }

    /// The line that comes next in our own feed.
    fn next(&self, feed: Option<&Feed>, kind: &str, body: Json, now: u64) -> Result<Entry> {
        let last = feed.map(|feed| &feed.head);
        let draft = Draft {
            keys: self.me.keys,
            seq: last.map_or(0, |head| head.seq + 1),
            prev: last.map(|head| head.id),
            at: last.map_or(now, |head| now.max(head.at)),
            kind,
            body,
        };
        entry::write(draft, |message| self.me.sign(message))
    }

    fn add_own(
        &self,
        db: &Connection,
        feed: Option<&Feed>,
        new: Entry,
        now: u64,
    ) -> Db<Arc<Entry>> {
        let row = match feed {
            Some(feed) => feed.row,
            None => new_feed(db, &new, Lane::Own, now)?,
        };
        let size = add_line(db, row, &new, true)?;
        step();
        grow(db, row, &new, size, now)?;
        step();
        for name in names(&new.body) {
            if !blobs::pin(db, &name, "own")? {
                return say("a line of our own must come with the bytes it names");
            }
        }
        Ok(Arc::new(new))
    }

    /// Sign everything we said so far with the second key too, in a line of its own. None when the last line did that
    /// already, or when another line of ours came in between: then the next call covers both.
    ///
    /// The signature takes a good part of a second. Everybody else can use the store meanwhile.
    ///
    /// It vouches for every line before it, so there is none while [`Store::unsure`] has a reason.
    pub fn bind(&self, now: u64) -> Result<Option<Arc<Entry>>> {
        let Some(feed) = self.read(|db| self.may_write(db, now))? else {
            return Ok(None);
        };
        let last = feed.head;
        if self
            .entry(&last.id)?
            .is_none_or(|line| line.kind == bind::KIND)
        {
            return Ok(None);
        }
        let sign = |message: &[u8]| self.me.bind(message);
        let body = bind::body(last.feed, last.seq, last.id, sign);
        self.write(|db| {
            let feed = self.may_write(db, now)?;
            if feed.as_ref().is_none_or(|feed| feed.head.id != last.id) {
                return Ok(None);
            }
            let new = self.next(feed.as_ref(), bind::KIND, body, now)?;
            self.add_own(db, feed.as_ref(), new, now).map(Some)
        })
    }

    // --- secrets and settings -----------------------------------------------------------------------------------------

    /// On the disk when this returns. A secret is never overwritten by a different one.
    pub fn keep_private(&self, kind: &str, name: &str, value: &[u8]) -> Result<()> {
        self.write(|db| keep_private(db, kind, name, value))
    }

    pub fn private(&self, kind: &str, name: &str) -> Result<Option<Vec<u8>>> {
        self.read(|db| private(db, kind, name))
    }

    /// All secrets of a kind by name, in the order of their names.
    pub fn privates(&self, kind: &str) -> Result<Vec<(String, Vec<u8>)>> {
        let sql = "SELECT name, value FROM private WHERE kind = ? ORDER BY name";
        self.read(|db| {
            let mut find = db.prepare_cached(sql)?;
            let rows = find.query_map([kind], |row| Ok((row.get(0)?, row.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// True for the one caller who removed it.
    pub fn drop_private(&self, kind: &str, name: &str) -> Result<bool> {
        self.write(|db| {
            let sql = "DELETE FROM private WHERE kind = ? AND name = ?";
            Ok(db.execute(sql, [kind, name])? == 1)
        })
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>> {
        self.read(|db| get(db, &format!("app/{name}")))
    }

    /// The names of all settings that begin like this, without that beginning.
    pub fn settings(&self, begin: &str) -> Result<Vec<String>> {
        let begin = format!("app/{begin}");
        self.read(|db| {
            let sql = "SELECT substr(name, length(?1) + 1) FROM settings WHERE substr(name, 1, length(?1)) = ?1";
            let mut find = db.prepare_cached(sql)?;
            let names = find.query_map([begin], |row| row.get(0))?;
            Ok(names.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn set_setting(&self, name: &str, value: Option<&str>) -> Result<()> {
        let name = format!("app/{name}");
        self.write(|db| match value {
            Some(value) => set(db, &name, value),
            None => unset(db, &name),
        })
    }
}

fn fits(data: &[u8]) -> bool {
    (1..=MAX_BLOB).contains(&data.len())
}

/// The blobs a line promises: a name under `answer`, `page`, `blob`, `copies` or `file`, or a list of them under
/// `blobs`.
#[must_use]
pub fn names(body: &Json) -> BTreeSet<Ref> {
    let mut found = BTreeSet::new();
    let mut stack = vec![body];
    while let Some(node) = stack.pop() {
        match node {
            Json::Object(map) => {
                for (name, value) in map {
                    match (name.as_str(), value) {
                        ("answer" | "page" | "blob" | "copies" | "file", Json::Str(_)) => {
                            found.extend(reference(value));
                        }
                        ("blobs", Json::Array(items)) => {
                            found.extend(items.iter().flat_map(reference));
                        }
                        _ => stack.push(value),
                    }
                }
            }
            Json::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    found
}

// --- steps inside a transaction --------------------------------------------------------------------------------------

/// A feed and the number of its row. A split one has bytes in lines beside its first chain, and a name for all lines
/// from the split on.
#[derive(Debug, Clone)]
struct Feed {
    row: i64,
    head: Head,
    apart: u64,
    mark: Option<Ref>,
}

const FEED: &str =
    "SELECT id, key, seq, ref, at, lane, bytes, touched, split, apart, mark FROM feeds";

fn feed_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Feed> {
    Ok(Feed {
        row: row.get(0)?,
        head: Head {
            feed: Key(row.get(1)?),
            seq: row.get(2)?,
            id: Ref(row.get(3)?),
            at: row.get(4)?,
            lane: Lane::of(row.get(5)?),
            bytes: row.get(6)?,
            touched: row.get(7)?,
            split: row.get(8)?,
        },
        apart: row.get(9)?,
        mark: row.get::<_, Option<_>>(10)?.map(Ref),
    })
}

fn feed(db: &Connection, key: Key) -> Db<Option<Feed>> {
    let mut find = db.prepare_cached(&format!("{FEED} WHERE key = ?"))?;
    Ok(find.query_row([key.0], feed_of).optional()?)
}

/// An empty feed for a key that is new here. Its first line has to follow at once.
fn new_feed(db: &Connection, first: &Entry, lane: Lane, now: u64) -> Db<i64> {
    let sql =
        "INSERT INTO feeds(key, lane, seq, ref, at, bytes, touched) VALUES(?, ?, ?, ?, ?, 0, ?)";
    let id = first.id.0;
    let row = params![first.feed.0, lane as i64, first.seq, id, first.at, now];
    db.prepare_cached(sql)?.execute(row)?;
    let feed = db.last_insert_rowid();
    db.prepare_cached("DELETE FROM gone WHERE key = ?")?
        .execute([first.feed.0])?;
    Ok(feed)
}

/// Returns the bytes that the line takes up here.
fn add_line(db: &Connection, feed: i64, new: &Entry, main: bool) -> Db<u64> {
    let sql = "INSERT INTO entries(feed, seq, main, ref, kind, game, job, whom, raw) \
               VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?)";
    let about = |what| about(new, what).map(|name| name.0);
    let whom = new.body.get("key").filter(|_| new.kind == "vouch");
    db.prepare_cached(sql)?.execute(params![
        feed,
        new.seq,
        main.then_some(1),
        new.id.0,
        new.kind,
        about("game"),
        about("order"),
        whom.and_then(|whom| key(whom).ok()).map(|whom| whom.0),
        new.raw
    ])?;
    let blobs = names(&new.body);
    let task = new.body.get("task").and_then(|task| task.get("family"));
    let keep = new.kind == "order" && task.and_then(Json::as_str) == Some("keep");
    for name in &blobs {
        // What somebody asks others to keep comes only after a yes. The owner of this computer has asked for their own.
        let sql = "INSERT OR IGNORE INTO names SELECT ?1, ?2, CASE \
                   WHEN EXISTS(SELECT 1 FROM blobs WHERE ref = ?1) THEN 1 \
                   WHEN ?3 AND (SELECT lane FROM feeds WHERE id = ?2) != 0 THEN 2 ELSE 0 END";
        db.prepare_cached(sql)?
            .execute(params![name.0, feed, keep])?;
    }
    Ok(cost(new, blobs.len()))
}

fn cost(new: &Entry, blobs: usize) -> u64 {
    new.raw.len() as u64 + OVERHEAD + PER_NAME * blobs as u64
}

/// `last` is the new end of the main chain.
fn grow(db: &Connection, feed: i64, last: &Entry, size: u64, now: u64) -> Db<()> {
    let sql =
        "UPDATE feeds SET seq = ?, ref = ?, at = ?, bytes = bytes + ?, touched = ? WHERE id = ?";
    db.prepare_cached(sql)?
        .execute(params![last.seq, last.id.0, last.at, size, now, feed])?;
    Ok(())
}

/// The game or order a line belongs to. The line that opens one belongs to itself.
fn about(new: &Entry, what: &str) -> Option<Ref> {
    if new.kind == what {
        return Some(new.id);
    }
    new.body.get(what).and_then(|name| reference(name).ok())
}

fn get(db: &Connection, name: &str) -> Db<Option<String>> {
    let mut find = db.prepare_cached("SELECT value FROM settings WHERE name = ?")?;
    Ok(find.query_row([name], |row| row.get(0)).optional()?)
}

fn set(db: &Connection, name: &str, value: &str) -> Db<()> {
    db.prepare_cached("INSERT OR REPLACE INTO settings VALUES(?, ?)")?
        .execute([name, value])?;
    Ok(())
}

fn unset(db: &Connection, name: &str) -> Db<()> {
    db.prepare_cached("DELETE FROM settings WHERE name = ?")?
        .execute([name])?;
    Ok(())
}

fn private(db: &Connection, kind: &str, name: &str) -> Db<Option<Vec<u8>>> {
    let mut find = db.prepare_cached("SELECT value FROM private WHERE kind = ? AND name = ?")?;
    Ok(find.query_row([kind, name], |row| row.get(0)).optional()?)
}

fn keep_private(db: &Connection, kind: &str, name: &str, value: &[u8]) -> Db<()> {
    match private(db, kind, name)? {
        Some(old) if old != value => {
            return say("there is already a different secret under this name")
        }
        Some(_) => return Ok(()),
        None => {}
    }
    db.prepare_cached("INSERT INTO private VALUES(?, ?, ?)")?
        .execute(params![kind, name, value])?;
    Ok(())
}
