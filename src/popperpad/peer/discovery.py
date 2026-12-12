"""Consent-based one-hop introductions. Directory data never licenses execution."""
from __future__ import annotations

import sqlite3
from contextlib import closing
from pathlib import Path

from ..core.codec import canonical_json_bytes
from ..core.peer_codec import decode, principal_id, signed, topic, uint
from .transport import Address

ANNOUNCEMENT = "popperpad/peer-introduction/1"
MAX_ROUTES = 16
MAX_LIFETIME = 900


def inspect(record: dict, entry: str, name: str, now: int) -> Address:
    holder = signed(record, ANNOUNCEMENT, {"entry", "topic", "link", "seq", "issued", "expires"}, "holder")
    addr = Address.parse(record["link"])
    if (holder != addr.key or entry != record["entry"] or holder == entry
            or topic(record["topic"]) != name):
        raise ValueError("different introduction")
    uint(record["seq"], minimum=1)
    start, stop = uint(record["issued"]), uint(record["expires"])
    if not start <= uint(now) < stop <= start + MAX_LIFETIME:
        raise ValueError("stale introduction")
    return addr


class Directory:
    """A fixed contact budget with one durable sequence slot per opted-in route."""
    def __init__(self, home: Path, issuer: str, routes: tuple[tuple[str, str], ...]):
        self.issuer = issuer
        self.routes = frozenset((topic(name), principal_id(key)) for name, key in routes)
        if len(self.routes) > MAX_ROUTES:
            raise ValueError("too many introductions")
        self.path = home / "directory.db"
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("""CREATE TABLE IF NOT EXISTS routes (
                name TEXT, holder TEXT, seq INTEGER, announcement BLOB,
                PRIMARY KEY(name,holder))""")

    def publish(self, record: dict, now: int) -> None:
        if type(record) is not dict:
            raise ValueError("invalid announcement")
        name = topic(record.get("topic"))
        addr = inspect(record, self.issuer, name, now)
        if (name, addr.key) not in self.routes:
            raise ValueError("route not authorized")
        raw = canonical_json_bytes(record)
        seq = record["seq"]
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("BEGIN IMMEDIATE")
            prior = db.execute("SELECT seq,announcement FROM routes WHERE name=? AND holder=?",
                               (name, addr.key)).fetchone()
            if prior and prior[0] >= seq:
                if prior[0] == seq and prior[1] == raw:
                    return
                if prior[0] == seq:
                    db.execute("UPDATE routes SET announcement=NULL WHERE name=? AND holder=?",
                               (name, addr.key))
                    db.commit()
                raise ValueError("superseded or conflicting introduction")
            db.execute("INSERT OR REPLACE INTO routes VALUES (?,?,?,?)", (name, addr.key, seq, raw))

    def find(self, name: str, now: int) -> list[dict]:
        topic(name)
        peers = sorted(key for label, key in self.routes if label == name)
        if not peers:
            return []
        with closing(sqlite3.connect(self.path)) as db:
            # Iterate the current bounded allowlist, never all historical contacts.
            results = []
            for key in peers:
                row = db.execute("SELECT seq,announcement FROM routes WHERE name=? AND holder=?",
                                 (name, key)).fetchone()
                if row is None or row[1] is None:
                    continue
                try:
                    record = decode(row[1], limit=2048)
                    addr = inspect(record, self.issuer, name, now)
                    if addr.key == key and row[0] == record["seq"]:
                        results.append(record)
                except (KeyError, TypeError, ValueError):
                    continue  # A stale route must not suppress a different valid one.
            return results
