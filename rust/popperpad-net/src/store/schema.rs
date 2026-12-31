//! The tables of the store, and the two ways into them.

use crate::identity::{create, step};
use popperpad_core::{Error, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

pub(super) const VERSION: i64 = 1;

/// What the tables and indexes add to the bytes of one line on the disk.
pub(super) const OVERHEAD: u64 = 300;
/// The same for one file that a line names: a row and an index row with a 32-byte hash.
pub(super) const PER_NAME: u64 = 100;

/// - `feeds.split` is the first number that a key used for two different lines, `feeds.mark` names the set of all
///   lines from there on, `feeds.apart` is the size of those beside the main one.
/// - `names.held` is 1 if the file is here, 0 if it is not, 2 if somebody asks others to keep it, so that only a relay
///   takes it unasked, and 3 if it was kept here and is not any more.
/// - `entries.main` is 1 for the one chain that is followed, and null for lines that contradict it. `game` and `job`
///   are the game and the order a line belongs to, `whom` is the person a `vouch` speaks for.
/// - `names` are the blobs that lines name, `wanted` the ones asked for without a line.
/// - `blobs.pin` is `own`, `kept` for one that somebody here asked for, or `named` when a feed pays for it.
/// - `lanes` holds the sums of `feeds.bytes`, which the triggers keep.
const SCHEMA: &str = "
CREATE TABLE settings(name TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE private(kind TEXT, name TEXT, value BLOB NOT NULL, PRIMARY KEY(kind, name)) STRICT, WITHOUT ROWID;
CREATE TABLE known(key BLOB, why TEXT, PRIMARY KEY(key, why)) STRICT, WITHOUT ROWID;

CREATE TABLE lanes(lane INTEGER PRIMARY KEY, bytes INTEGER NOT NULL) STRICT;
INSERT INTO lanes VALUES (0, 0), (1, 0), (2, 0), (3, 0);
CREATE TABLE feeds(id INTEGER PRIMARY KEY, key BLOB NOT NULL UNIQUE, lane INTEGER NOT NULL, seq INTEGER NOT NULL,
    ref BLOB NOT NULL, at INTEGER NOT NULL, bytes INTEGER NOT NULL, touched INTEGER NOT NULL,
    split INTEGER, mark BLOB, apart INTEGER NOT NULL DEFAULT 0) STRICT;
CREATE INDEX feeds_lane ON feeds(lane, touched);
CREATE TRIGGER feeds_added AFTER INSERT ON feeds BEGIN
    UPDATE lanes SET bytes = bytes + new.bytes WHERE lane = new.lane;
END;
CREATE TRIGGER feeds_changed AFTER UPDATE OF lane, bytes ON feeds BEGIN
    UPDATE lanes SET bytes = bytes - old.bytes WHERE lane = old.lane;
    UPDATE lanes SET bytes = bytes + new.bytes WHERE lane = new.lane;
END;
CREATE TRIGGER feeds_removed AFTER DELETE ON feeds BEGIN
    UPDATE lanes SET bytes = bytes - old.bytes WHERE lane = old.lane;
END;

CREATE TABLE entries(id INTEGER PRIMARY KEY AUTOINCREMENT, feed INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL, main INTEGER, ref BLOB NOT NULL UNIQUE, kind TEXT NOT NULL, game BLOB, job BLOB,
    whom BLOB, raw BLOB NOT NULL, UNIQUE(feed, seq, main)) STRICT;
CREATE INDEX entries_kind ON entries(kind, id);
CREATE INDEX entries_game ON entries(game, id) WHERE game IS NOT NULL;
CREATE INDEX entries_job ON entries(job, id) WHERE job IS NOT NULL;
CREATE INDEX entries_vouch ON entries(feed, whom) WHERE whom IS NOT NULL;
CREATE INDEX entries_whom ON entries(whom, id) WHERE whom IS NOT NULL;
CREATE INDEX entries_settle ON entries(feed) WHERE kind = 'settle';
CREATE INDEX entries_profile ON entries(feed, seq) WHERE kind = 'profile';
CREATE TABLE forks(feed INTEGER PRIMARY KEY REFERENCES feeds(id) ON DELETE CASCADE, a INTEGER NOT NULL,
    b INTEGER NOT NULL, at INTEGER NOT NULL) STRICT;

CREATE TABLE blobs(ref BLOB PRIMARY KEY, size INTEGER NOT NULL, pin TEXT NOT NULL, feed INTEGER REFERENCES feeds(id),
    at INTEGER NOT NULL, data BLOB NOT NULL) STRICT;
CREATE INDEX blobs_feed ON blobs(feed) WHERE feed IS NOT NULL;
CREATE TABLE names(ref BLOB, feed INTEGER REFERENCES feeds(id) ON DELETE CASCADE, held INTEGER NOT NULL,
    PRIMARY KEY(ref, feed)) STRICT, WITHOUT ROWID;
CREATE INDEX names_feed ON names(feed, held);
CREATE TABLE wanted(ref BLOB PRIMARY KEY, most INTEGER NOT NULL) STRICT, WITHOUT ROWID;

CREATE TABLE gone(key BLOB PRIMARY KEY, seq INTEGER NOT NULL, at INTEGER NOT NULL) STRICT, WITHOUT ROWID;
CREATE INDEX gone_at ON gone(at);
CREATE TABLE peers(address TEXT PRIMARY KEY, how TEXT NOT NULL, added INTEGER NOT NULL,
    tried INTEGER NOT NULL DEFAULT 0, seen INTEGER NOT NULL DEFAULT 0, fails INTEGER NOT NULL DEFAULT 0)
    STRICT, WITHOUT ROWID;
";

/// Lines about swaps. An index finds them only if a question says it in the same words.
pub(super) const SWAPS: &str =
    "kind IN ('order', 'deliver', 'challenge', 'give', 'trust', 'circle', 'thanks')";

/// Either the database failed, or something was refused in words of our own.
#[derive(Debug)]
pub(super) enum Fail {
    Sql(rusqlite::Error),
    Said(Error),
}

pub(super) type Db<T> = std::result::Result<T, Fail>;

impl From<rusqlite::Error> for Fail {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl From<Error> for Fail {
    fn from(error: Error) -> Self {
        Self::Said(error)
    }
}

impl From<Fail> for Error {
    fn from(fail: Fail) -> Self {
        match fail {
            Fail::Sql(error) => {
                Self::new("OSError", format!("the store of this computer: {error}"))
            }
            Fail::Said(error) => error,
        }
    }
}

pub(super) fn say<T>(why: &str) -> Db<T> {
    Err(Fail::Said(Error::value(why)))
}

/// Opens the file, which has to exist. A reader cannot change anything through its connection.
pub(super) fn connect(path: &Path, writer: bool) -> Db<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    // Only another process of the same person can hold the file. Its longest transaction is one batch of lines, far
    // below ten seconds.
    db.busy_timeout(Duration::from_secs(10))?;
    db.set_prepared_statement_cache_capacity(64);
    // Synced on every commit: a line that a power cut takes back after it was published becomes a contradiction.
    db.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
    db.execute_batch(if writer {
        // 8 MiB hold the inner pages of the indexes for a million lines.
        "PRAGMA cache_size = -8192;"
    } else {
        // There are several readers, and the system keeps the file in memory for all of them.
        "PRAGMA cache_size = -2048; PRAGMA query_only = ON;"
    })?;
    Ok(db)
}

/// Makes the file or finishes one whose making was cut short. `unused` says that no key has written yet, which a
/// second look can only know if it is said before there is a key.
pub(super) fn prepare(path: &Path, unused: bool) -> Result<()> {
    if !crate::identity::exists(path) {
        create(path, b"")?;
    }
    crate::identity::private_file(path)?;
    Ok(lay(path, unused)?)
}

fn lay(path: &Path, unused: bool) -> Db<()> {
    let mut db = connect(path, true)?;
    match version(&db)? {
        0 => {}
        VERSION => return Ok(()),
        _ => return say("this data was written by a newer version of PopperPad"),
    }
    step();
    db.pragma_update(None, "journal_mode", "WAL")?;
    step();
    let all = db.transaction()?;
    all.execute_batch(SCHEMA)?;
    all.execute_batch(&format!(
        "CREATE INDEX entries_swap ON entries(feed, seq) WHERE {SWAPS};"
    ))?;
    if unused {
        super::set(&all, "unused", "1")?;
    }
    all.pragma_update(None, "user_version", VERSION)?;
    step();
    all.commit()?;
    step();
    Ok(())
}

fn version(db: &Connection) -> Db<i64> {
    Ok(db.pragma_query_value(None, "user_version", |row| row.get(0))?)
}
