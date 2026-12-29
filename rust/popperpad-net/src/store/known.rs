//! Who is known here, who has to leave when the disk is full, and which addresses to try.

use super::{blobs, Db, Lane, Store};
use crate::address::Address;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::value::bad;
use popperpad_core::Result;
use rusqlite::{params, Connection};

/// Seconds by which `Peer::seen` may be behind.
const SEEN: u64 = 600;

/// An address where another computer may answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub address: Address,
    /// `hand`: the owner typed it. `invite`: from a link that the owner opened. `heard`: somebody else said so, and
    /// it may not lead into a private network.
    pub how: String,
    pub added: u64,
    pub tried: u64,
    /// When it last answered, to within ten minutes.
    pub seen: u64,
    /// Failures since then.
    pub fails: u64,
}

impl Peer {
    /// Whether the owner vouches for the address, so that it may lead into a private network.
    #[must_use]
    pub fn chosen(&self) -> bool {
        self.how != "heard"
    }
}

fn lane_for(why: &str) -> Result<Lane> {
    match why {
        "contact" | "host" => Ok(Lane::Friend),
        "player" | "holder" => Ok(Lane::Player),
        // They take no room from anybody whom the owner has to do with.
        "guest" => Ok(Lane::Newcomer),
        _ => bad("unknown reason to know somebody"),
    }
}

pub(super) fn remember(db: &Connection, key: Key, why: &str) -> Db<()> {
    db.prepare_cached("INSERT OR IGNORE INTO known VALUES(?, ?)")?
        .execute(params![key.0, why])?;
    Ok(())
}

impl Store {
    /// Move people out of the strangers' lane.
    ///
    /// - `contact`: a person the owner knows.
    /// - `host`: the host or a witness of a game we take part in.
    /// - `player`: somebody whom a host or witness has seen in a game. Asking to join costs nothing, so a crowd that
    ///   only asked should stay out. Also somebody I swap with.
    /// - `holder`: somebody through whose hands promises went that matter to me, for as long as they do.
    /// - `guest`: somebody in a game that the owner only looked at. They stay among the strangers, but leave last, and
    ///   their files are fetched, for as long as the game is followed.
    pub fn know(&self, keys: &[Key], why: &str, now: u64) -> Result<()> {
        lane_for(why)?;
        self.write(|db| {
            for key in keys {
                remember(db, *key, why)?;
                self.relane(db, *key)?;
            }
            self.make_room(db, now)
        })
    }

    pub fn forget(&self, keys: &[Key], why: &str, now: u64) -> Result<()> {
        lane_for(why)?;
        self.write(|db| {
            for key in keys {
                db.execute(
                    "DELETE FROM known WHERE key = ? AND why = ?",
                    params![key.0, why],
                )?;
                self.relane(db, *key)?;
            }
            self.make_room(db, now)
        })
    }

    /// Everybody known for this reason, or for any.
    pub fn known(&self, why: Option<&str>) -> Result<Vec<Key>> {
        let sql = "SELECT DISTINCT key FROM known WHERE ?1 IS NULL OR why = ?1 ORDER BY key";
        self.read(|db| {
            let mut find = db.prepare_cached(sql)?;
            let keys = find.query_map([why], |row| Ok(Key(row.get(0)?)))?;
            Ok(keys.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub(super) fn lane(&self, db: &Connection, key: Key) -> Db<Lane> {
        if key == self.me.id {
            return Ok(Lane::Own);
        }
        let mut find = db.prepare_cached("SELECT why FROM known WHERE key = ?")?;
        let mut rows = find.query([key.0])?;
        let mut best = Lane::Newcomer;
        while let Some(row) = rows.next()? {
            best = best.min(lane_for(row.get_ref(0)?.as_str().unwrap_or_default())?);
        }
        Ok(best)
    }

    /// Put a feed into the lane it now belongs to.
    pub(super) fn relane(&self, db: &Connection, key: Key) -> Db<()> {
        let lane = self.lane(db, key)? as i64;
        db.prepare_cached("UPDATE feeds SET lane = ?1 WHERE key = ?2 AND lane <> ?1")?
            .execute(params![lane, key.0])?;
        Ok(())
    }

    /// Whether a lane can take more. Strangers make room for each other.
    pub(super) fn has_room(&self, db: &Connection, lane: Lane, more: u64) -> Db<bool> {
        Ok(match lane {
            Lane::Own | Lane::Newcomer => true,
            _ => used(db, lane)?.saturating_add(more) <= self.limits.lane(lane),
        })
    }

    /// Strangers leave when their lane is full, the longest silent first.
    pub(super) fn make_room(&self, db: &Connection, now: u64) -> Db<()> {
        let most = self.limits.lane(Lane::Newcomer);
        let mut find = db.prepare_cached(
            "SELECT id, key, seq FROM feeds WHERE lane = 3 \
             ORDER BY EXISTS(SELECT 1 FROM known WHERE known.key = feeds.key), touched, id LIMIT 1",
        )?;
        let mut anybody_left = false;
        while used(db, Lane::Newcomer)? > most {
            let (feed, key, seq): (i64, [u8; 32], u64) =
                find.query_row([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            drop_feed(db, feed)?;
            db.prepare_cached("INSERT OR REPLACE INTO gone VALUES(?, ?, ?)")?
                .execute(params![key, seq, now])?;
            anybody_left = true;
        }
        if anybody_left {
            let sql = "DELETE FROM gone WHERE key IN (SELECT key FROM gone ORDER BY at DESC LIMIT -1 OFFSET ?)";
            db.execute(sql, [self.limits.gone])?;
        }
        Ok(())
    }

    /// The last number of a stranger who had to leave. They may return with something newer.
    pub(crate) fn gone(&self, keys: &[Key]) -> Result<Vec<Option<u64>>> {
        self.read(|db| {
            let mut find = db.prepare_cached("SELECT max(seq) FROM gone WHERE key = ?")?;
            let mut last = |key: &Key| find.query_row([key.0], |row| row.get(0));
            Ok(keys
                .iter()
                .map(&mut last)
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    // --- addresses to try ---------------------------------------------------------------------------------------------

    /// See [`Peer::how`] for `hand`, `invite` and `heard`.
    pub fn add_peer(&self, address: &str, how: &str, now: u64) -> Result<()> {
        let address = address.parse::<Address>()?.to_string();
        if !["hand", "invite", "heard"].contains(&how) {
            return bad("unknown way to learn an address");
        }
        self.write(|db| {
            let sql = "INSERT INTO peers(address, how, added) VALUES(?1, ?2, ?3) ON CONFLICT(address) DO UPDATE \
                       SET how = ?2 WHERE how = 'heard' AND ?2 <> 'heard'";
            db.execute(sql, params![address, how, now])?;
            let sql = "DELETE FROM peers WHERE address IN (SELECT address FROM peers WHERE how = 'heard' \
                       ORDER BY seen DESC, added DESC LIMIT -1 OFFSET ?)";
            db.execute(sql, [self.limits.addresses])?;
            Ok(())
        })
    }

    pub fn drop_peer(&self, address: &str) -> Result<()> {
        let address = address.parse::<Address>()?.to_string();
        self.write(|db| {
            db.execute("DELETE FROM peers WHERE address = ?", [address])?;
            Ok(())
        })
    }

    pub fn peers(&self) -> Result<Vec<Peer>> {
        let sql = "SELECT address, how, added, tried, seen, fails FROM peers ORDER BY address";
        self.read(|db| {
            let mut find = db.prepare_cached(sql)?;
            let mut rows = find.query([])?;
            let mut found = Vec::new();
            while let Some(row) = rows.next()? {
                found.push(Peer {
                    address: row.get::<_, String>(0)?.parse()?,
                    how: row.get(1)?,
                    added: row.get(2)?,
                    tried: row.get(3)?,
                    seen: row.get(4)?,
                    fails: row.get(5)?,
                });
            }
            Ok(found)
        })
    }

    /// Note a success, or that many failures at once. A success after a success is not worth a write every time.
    pub(crate) fn peer_answered(&self, address: &Address, fails: u64, now: u64) -> Result<()> {
        if fails == 0 {
            let sql = "SELECT 1 FROM peers WHERE address = ? AND fails = 0 AND seen > ?";
            let recent = params![address.to_string(), now.saturating_sub(SEEN)];
            if self.read(|db| Ok(db.prepare_cached(sql)?.exists(recent)?))? {
                return Ok(());
            }
        }
        let sql = "UPDATE peers SET tried = ?1, seen = iif(?2 = 0, ?1, seen), fails = iif(?2 = 0, 0, fails + ?2) \
                   WHERE address = ?3";
        self.write(|db| {
            db.execute(sql, params![now, fails, address.to_string()])?;
            Ok(())
        })
    }
}

pub(super) fn used(db: &Connection, lane: Lane) -> Db<u64> {
    let mut find = db.prepare_cached("SELECT bytes FROM lanes WHERE lane = ?")?;
    Ok(find.query_row([lane as i64], |row| row.get(0))?)
}

pub(super) fn drop_feed(db: &Connection, feed: i64) -> Db<()> {
    let mut find = db.prepare_cached("SELECT ref FROM blobs WHERE feed = ?")?;
    let paid = find
        .query_map([feed], |row| Ok(Ref(row.get(0)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    db.prepare_cached("UPDATE blobs SET feed = NULL WHERE feed = ?")?
        .execute([feed])?;
    db.prepare_cached("DELETE FROM feeds WHERE id = ?")?
        .execute([feed])?;
    for name in &paid {
        blobs::pass_on(db, name)?;
    }
    Ok(())
}
