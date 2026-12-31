//! Files and pages, each named by its hash. Somebody's lines name it, or we asked for it, or it is ours.

use super::{fits, Db, Lane, Store, MAX_BLOB};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::bad;
use popperpad_core::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::sync::Arc;

impl Store {
    pub fn blob(&self, name: &Ref) -> Result<Option<Arc<[u8]>>> {
        self.read(|db| {
            let mut find = db.prepare_cached("SELECT data FROM blobs WHERE ref = ?")?;
            let data = |row: &rusqlite::Row<'_>| Ok(row.get_ref(0)?.as_blob()?.into());
            Ok(find.query_row([name.0], data).optional()?)
        })
    }

    pub fn has_blob(&self, name: &Ref) -> Result<bool> {
        self.read(|db| has(db, name))
    }

    /// Keep bytes of our own choice until [`Store::release`], for example a piece of a file.
    pub fn hold(&self, data: &[u8], now: u64) -> Result<Ref> {
        if !fits(data) {
            return bad("a file is empty or too large");
        }
        let name = Ref::of(data);
        self.write(|db| {
            if !pin(db, &name, "kept")? {
                put(db, &name, data, "kept", None, now)?;
            }
            Ok(name)
        })
    }

    /// Ask for files, each with the most bytes it may have. They stay until [`Store::release`]. A sync fetches them.
    pub fn want(&self, files: &[(Ref, usize)]) -> Result<()> {
        self.write(|db| {
            for (name, most) in files {
                if !pin(db, name, "kept")? {
                    let sql = "INSERT OR REPLACE INTO wanted VALUES(?, ?)";
                    db.prepare_cached(sql)?
                        .execute(params![name.0, (*most).min(MAX_BLOB)])?;
                }
            }
            Ok(())
        })
    }

    /// Files that were held or wanted. One that somebody's lines name stays, at their cost.
    pub fn release(&self, files: &[Ref]) -> Result<()> {
        self.write(|db| {
            for name in files {
                db.execute("DELETE FROM wanted WHERE ref = ?", [name.0])?;
                let sql = "SELECT 1 FROM blobs WHERE ref = ? AND pin = 'kept'";
                if db.prepare_cached(sql)?.exists([name.0])? {
                    pass_on(db, name)?;
                }
            }
            Ok(())
        })
    }

    /// Files that were kept for somebody and are not any more. They go, and do not come back because a line names them.
    pub fn let_go(&self, files: &[Ref]) -> Result<()> {
        self.write(|db| {
            for name in files {
                db.execute("DELETE FROM wanted WHERE ref = ?", [name.0])?;
                let sql = "DELETE FROM blobs WHERE ref = ? AND pin = 'kept'";
                if db.prepare_cached(sql)?.execute([name.0])? == 1 {
                    let sql = "UPDATE names SET held = 3 WHERE ref = ?";
                    db.prepare_cached(sql)?.execute([name.0])?;
                }
            }
            Ok(())
        })
    }

    /// Bytes from outside. True once they are here, and false when nothing here asks for them or there is no room.
    pub fn put_blob(&self, name: &Ref, data: &[u8], now: u64) -> Result<bool> {
        Ok(self.put_blobs(&[(*name, data)], now)? == 1)
    }

    /// Many files in one step. Returns how many of them are here now.
    pub fn put_blobs(&self, files: &[(Ref, &[u8])], now: u64) -> Result<usize> {
        let wrong = |(name, data): &(Ref, &[u8])| !fits(data) || Ref::of(data) != *name;
        if files.iter().any(wrong) {
            return bad("these bytes are not what was asked for");
        }
        if files.is_empty() {
            return Ok(0);
        }
        self.write(|db| {
            let mut kept = 0;
            for (name, data) in files {
                kept += usize::from(self.take_blob(db, name, data, now)?);
            }
            Ok(kept)
        })
    }

    fn take_blob(&self, db: &Connection, name: &Ref, data: &[u8], now: u64) -> Db<bool> {
        if has(db, name)? {
            return Ok(true);
        }
        let mut find = db.prepare_cached("SELECT most FROM wanted WHERE ref = ?")?;
        let most: Option<usize> = find.query_row([name.0], |row| row.get(0)).optional()?;
        if let Some(most) = most {
            if data.len() > most {
                return Ok(false);
            }
            put(db, name, data, "kept", None, now)?;
            db.prepare_cached("DELETE FROM wanted WHERE ref = ?")?
                .execute([name.0])?;
            return Ok(true);
        }
        match self.payer(db, name, data.len() as u64)? {
            None => return Ok(false),
            Some((_, Lane::Own)) => put(db, name, data, "own", None, now)?,
            Some((feed, _)) => put(db, name, data, "named", Some(feed), now)?,
        }
        self.make_room(db, now)?;
        has(db, name)
    }

    /// The most protected feed that names a file and has room for it.
    fn payer(&self, db: &Connection, name: &Ref, size: u64) -> Db<Option<(i64, Lane)>> {
        // A crowd that names the same file is not worth a longer look.
        let sql = "SELECT feeds.id, lane, bytes FROM names JOIN feeds ON feeds.id = names.feed WHERE names.ref = ? \
                   AND held != 3 ORDER BY lane, touched DESC LIMIT 100";
        let mut find = db.prepare_cached(sql)?;
        let mut rows = find.query([name.0])?;
        while let Some(row) = rows.next()? {
            let (feed, lane, used): (i64, _, u64) =
                (row.get(0)?, Lane::of(row.get(1)?), row.get(2)?);
            if used.saturating_add(size) <= self.limits.feed(lane)
                && self.has_room(db, lane, size)?
            {
                return Ok(Some((feed, lane)));
            }
        }
        Ok(None)
    }

    /// Up to `most` files that are wanted, or that people the owner has to do with name, and that are not here
    /// yet. In a random order, so that one nobody has does not block the rest.
    pub fn missing(&self, most: usize) -> Result<Vec<Ref>> {
        let sql = "SELECT ref FROM (SELECT ref FROM wanted UNION SELECT names.ref FROM feeds \
                   JOIN names ON names.feed = feeds.id AND held = 0 \
                   WHERE lane < ? OR EXISTS(SELECT 1 FROM known WHERE known.key = feeds.key)) \
                   ORDER BY random() LIMIT ?";
        self.read(|db| refs(db, sql, params![Lane::Newcomer as i64, most]))
    }

    /// The same for the given feeds, whoever they are, with what they ask others to keep.
    pub fn missing_of(&self, feeds: &[Key], most: usize) -> Result<Vec<Ref>> {
        let sql = "SELECT ref FROM names WHERE feed = (SELECT id FROM feeds WHERE key = ?) \
                   AND held IN (0, 2) ORDER BY random() LIMIT ?";
        self.read(|db| {
            let mut found = Vec::new();
            for key in feeds {
                found.extend(refs(db, sql, params![key.0, most - found.len()])?);
            }
            Ok(found)
        })
    }

    /// The files that we or people we know name, as far as they are here.
    pub(crate) fn known_blobs(&self) -> Result<Vec<Ref>> {
        let sql = "SELECT DISTINCT names.ref FROM feeds JOIN names ON names.feed = feeds.id AND held = 1 \
                   WHERE lane < ? ORDER BY names.ref";
        self.read(|db| refs(db, sql, [Lane::Newcomer as i64]))
    }

    /// Keep bytes that a line of our own names.
    pub(super) fn keep_own(&self, db: &Connection, data: &[u8], now: u64) -> Db<()> {
        let name = Ref::of(data);
        if !pin(db, &name, "own")? {
            put(db, &name, data, "own", None, now)?;
        }
        Ok(())
    }
}

fn refs(db: &Connection, sql: &str, values: impl rusqlite::Params) -> Db<Vec<Ref>> {
    let mut find = db.prepare_cached(sql)?;
    let rows = find.query_map(values, |row| Ok(Ref(row.get(0)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn has(db: &Connection, name: &Ref) -> Db<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM blobs WHERE ref = ?")?
        .exists([name.0])?)
}

/// `feed` is who pays for it with their space, if anybody.
fn put(db: &Connection, name: &Ref, data: &[u8], pin: &str, feed: Option<i64>, now: u64) -> Db<()> {
    let row = params![name.0, data.len(), pin, feed, now, data];
    db.prepare_cached("INSERT INTO blobs VALUES(?, ?, ?, ?, ?, ?)")?
        .execute(row)?;
    db.prepare_cached("UPDATE names SET held = 1 WHERE ref = ?")?
        .execute([name.0])?;
    db.prepare_cached("UPDATE feeds SET bytes = bytes + ? WHERE id = ?")?
        .execute(params![data.len(), feed])?;
    Ok(())
}

/// Keep a file that is here for a reason of our own, so that no feed pays for it any more. False if it is not here.
pub(super) fn pin(db: &Connection, name: &Ref, pin: &str) -> Db<bool> {
    let sql = "UPDATE feeds SET bytes = bytes - (SELECT size FROM blobs WHERE ref = ?1) \
               WHERE id = (SELECT feed FROM blobs WHERE ref = ?1)";
    db.prepare_cached(sql)?.execute([name.0])?;
    let sql = "UPDATE blobs SET pin = iif(pin = 'own', 'own', ?1), feed = NULL WHERE ref = ?2";
    Ok(db.prepare_cached(sql)?.execute(params![pin, name.0])? == 1)
}

/// A file that nobody pays for any more goes to another feed that names it, or goes away.
pub(super) fn pass_on(db: &Connection, name: &Ref) -> Db<()> {
    let sql = "SELECT feeds.id FROM names JOIN feeds ON feeds.id = names.feed WHERE names.ref = ? \
               ORDER BY lane, touched DESC LIMIT 1";
    let mut find = db.prepare_cached(sql)?;
    let other: Option<i64> = find.query_row([name.0], |row| row.get(0)).optional()?;
    if other.is_none() {
        db.execute("DELETE FROM blobs WHERE ref = ?", [name.0])?;
        return Ok(());
    }
    let sql = "UPDATE blobs SET pin = 'named', feed = ? WHERE ref = ?";
    db.execute(sql, params![other, name.0])?;
    let sql =
        "UPDATE feeds SET bytes = bytes + (SELECT size FROM blobs WHERE ref = ?) WHERE id = ?";
    db.execute(sql, params![name.0, other])?;
    Ok(())
}
