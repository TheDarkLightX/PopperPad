"""Durable acceptors for a fixed, crash-fault authority quorum."""

from __future__ import annotations

import os
import sqlite3
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from uuid import uuid4

Ballot = tuple[int, str]


@dataclass(frozen=True)
class Promise:
    promised: Ballot
    accepted: Ballot | None
    value: bytes | None


class Unavailable(RuntimeError):
    """The authority could not establish a durable quorum. Retry with the same intent."""


def _ballot(counter: str | None, proposer: str | None) -> Ballot | None:
    return None if counter is None else (int(counter), proposer)


@dataclass(frozen=True)
class Site:
    """A full-copy SQLite site. Reopening requires its original disk incarnation."""

    path: Path
    scope: str
    name: str
    incarnation: str

    @classmethod
    def initialize(cls, path: Path, scope: str, name: str) -> Site:
        path = Path(path).resolve()
        site = cls(path, scope, name, uuid4().hex)
        path.parent.mkdir(parents=True, exist_ok=True)
        # Owner-only access: quorum logs carry private job data and full proof artifacts.
        fd = os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
        os.close(fd)
        with site._transaction() as db:
            db.execute("CREATE TABLE identity(scope TEXT, name TEXT, incarnation TEXT, config TEXT)")
            db.execute("INSERT INTO identity VALUES (?, ?, ?, NULL)", (scope, name, site.incarnation))
            # Text preserves the unbounded logical ballot and slot counters without SQLite integer overflow.
            db.execute("""CREATE TABLE slots(
                slot TEXT PRIMARY KEY, promise_counter TEXT NOT NULL, promise_proposer TEXT NOT NULL,
                accept_counter TEXT, accept_proposer TEXT, payload BLOB
            )""")
        return site

    @classmethod
    def open(cls, path: Path, scope: str, name: str) -> Site:
        path = Path(path).resolve()
        try:
            with _connect(path) as db:
                row = db.execute("SELECT scope, name, incarnation FROM identity").fetchone()
        except sqlite3.Error as error:
            raise Unavailable("authority site is unavailable") from error
        if row is None or row[:2] != (scope, name):
            raise Unavailable("authority site identity mismatch")
        return cls(path, scope, name, row[2])

    @contextmanager
    def _transaction(self):
        with _connect(self.path) as db:
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()

    def _bound(self, db: sqlite3.Connection, config: str) -> bool:
        row = db.execute("SELECT scope, name, incarnation, config FROM identity").fetchone()
        if row is None or row[:3] != (self.scope, self.name, self.incarnation):
            return False
        if row[3] is None:
            db.execute("UPDATE identity SET config = ?", (config,))
        return row[3] is None or row[3] == config

    def promise(self, config: str, slot: int, ballot: Ballot) -> Promise | None:
        with self._transaction() as db:
            if not self._bound(db, config):
                return None
            key = str(slot)
            row = db.execute("SELECT promise_counter, promise_proposer, accept_counter, accept_proposer, "
                             "payload FROM slots WHERE slot = ?", (key,)).fetchone()
            if row is None:
                db.execute("INSERT INTO slots VALUES (?, ?, ?, NULL, NULL, NULL)",
                           (key, str(ballot[0]), ballot[1]))
                return Promise(ballot, None, None)
            promised = _ballot(row[0], row[1])
            if ballot > promised:
                db.execute("UPDATE slots SET promise_counter = ?, promise_proposer = ? WHERE slot = ?",
                           (str(ballot[0]), ballot[1], key))
                promised = ballot
            return Promise(promised, _ballot(row[2], row[3]), row[4])

    def accept(self, config: str, slot: int, ballot: Ballot, payload: bytes) -> bool:
        with self._transaction() as db:
            if not self._bound(db, config):
                return False
            key = str(slot)
            row = db.execute("SELECT promise_counter, promise_proposer, accept_counter, accept_proposer, "
                             "payload FROM slots WHERE slot = ?", (key,)).fetchone()
            if row is None or _ballot(row[0], row[1]) != ballot:
                return False
            if _ballot(row[2], row[3]) == ballot and row[4] != payload:
                return False
            db.execute("UPDATE slots SET accept_counter = ?, accept_proposer = ?, payload = ? WHERE slot = ?",
                       (str(ballot[0]), ballot[1], payload, key))
            return True


@contextmanager
def _connect(path: Path):
    # Contention is a retriable missing vote. It grants no extra time-based authority.
    db = sqlite3.connect(path.as_uri() + "?mode=rw", timeout=0, uri=True)
    try:
        # EXTRA includes the DELETE-mode directory sync after removing the rollback journal.
        if db.execute("PRAGMA journal_mode = DELETE").fetchone() != ("delete",):
            raise sqlite3.OperationalError("authority site requires a rollback journal")
        db.execute("PRAGMA synchronous = EXTRA")
        yield db
    finally:
        db.close()
