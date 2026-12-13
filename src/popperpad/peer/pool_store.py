"""Single-writer service commitments. Local immutable receipts precede publication."""
from __future__ import annotations

import sqlite3
from contextlib import closing, contextmanager
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from .._native import service_effect
from ..core import peer_board as rules
from ..core.codec import canonical_json_bytes, sha256_bytes
from ..core.peer_codec import decode, principal_id
from ..science import principal
from .identity import _new_key, _read_key, create, exclusive, private, sign

SCHEMA = """
CREATE TABLE identity (id INTEGER PRIMARY KEY CHECK(id=1), peer TEXT NOT NULL);
CREATE TABLE records (kind TEXT NOT NULL, binding TEXT NOT NULL, raw BLOB NOT NULL,
                      PRIMARY KEY(kind, binding));
CREATE TABLE served (ticket TEXT PRIMARY KEY, grant_id TEXT NOT NULL, holder TEXT NOT NULL,
                     request TEXT NOT NULL, price INTEGER NOT NULL CHECK(price>0),
                     UNIQUE(grant_id, holder, request));
"""


class Store:
    """One device's original private disk. No externally supplied state or keys."""

    def __init__(self, db: sqlite3.Connection, key: Ed25519PrivateKey):
        self.db = db
        self._key = key
        self.peer = principal(key)

    def _sign(self, body: dict) -> bytes:
        return canonical_json_bytes(sign(self._key, body["domain"], body))

    def _append(self, kind: str, binding: str, raw: bytes) -> None:
        self.db.execute("INSERT INTO records VALUES(?,?,?)", (kind, binding, raw))

    def get(self, kind: str, binding: str) -> bytes | None:
        row = self.db.execute("SELECT raw FROM records WHERE kind=? AND binding=?",
                              (kind, binding)).fetchone()
        return row[0] if row else None

    def save(self, kind: str, binding: str, data: bytes) -> bytes:
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            old = self.get(kind, binding)
            if old is None:
                self._append(kind, binding, data)
            elif old != data:
                raise ValueError(f"already committed a different {kind}")
        return data

    def start(self, kind: str, binding: str, job: str, retry: bool) -> None:
        if self.get(kind, binding) is not None and not retry:
            raise ValueError("previous attempt incomplete, inspect before explicit --retry")
        self.save(kind, binding, job.encode("ascii"))

    def offer(self, pool: str, steps: int, pledge: int) -> bytes:
        body = {"domain": rules.OFFER, "peer": self.peer, "pool": pool,
                "steps": steps, "pledge": pledge}
        data = self._sign(body)
        rules.offer(decode(data), pool)
        return self.save("offer", pool, data)

    def contribution(self, page: rules.Page, view: rules.View, job: str, parts: dict) -> bytes:
        raw = self._sign({"domain": rules.RESULT, "peer": self.peer, "view": view.ref,
                          "job": job, "parts": parts})
        rules.tally(page, view, (raw,))
        return self.save("result", page.pool, raw)

    def issue(self, view: rules.View, tally: rules.Tally, expected: str) -> bytes:
        body = rules.grant_body(view, tally, self.peer, expected)
        raw = self._sign(body)
        rules.grant(raw, self.peer, view, tally)
        return self.save("grant", view.pool, raw)

    def _ticket(self, award: rules.Grant, question: dict, price: int, runtime: str):
        raw = self._sign({"domain": rules.REQUEST, "holder": self.peer, "grant": award.ref,
                          "provider": award.provider, "question": question, "price": price})
        order = rules.ticket(raw, award, runtime)
        return order, raw

    def request(self, award: rules.Grant, question: dict, price: int, runtime: str):
        order, raw = self._ticket(award, question, price, runtime)
        return order, self.save("ticket", order.ref, raw)

    def authorize(self, binding: str, award: rules.Grant, question: dict, price: int, runtime: str):
        """The authorization and the exact signed command survive a failed export."""
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            order, raw = self._ticket(award, question, price, runtime)
            if self.get("authorization", binding) is not None:
                raise ValueError("already authorized this request")
            prior = self.get("ticket", order.ref)
            if prior is None:
                self._append("ticket", order.ref, raw)
            elif prior != raw:
                raise ValueError("different saved ticket")
            self._append("authorization", binding, raw)
        return order, raw

    def spent(self, order: rules.Ticket) -> int:
        row = self.db.execute("SELECT coalesce(sum(price),0) FROM served WHERE grant_id=? AND holder=?",
                              (order.grant, order.holder)).fetchone()
        return row[0]

    def check_charge(self, award: rules.Grant, order: rules.Ticket) -> int:
        original = self.get("grant", award.pool)
        if award.provider != self.peer or original is None or sha256_bytes(original) != award.ref:
            raise ValueError("requires original provider journal")
        return rules.debit(award, order, self.spent(order))

    def deliver(self, award: rules.Grant, order: rules.Ticket, parts: dict) -> bytes:
        """Commit charge and exact response together. No file or worker operation here."""
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            existing = self.get("delivery", order.ref)
            original = self.get("grant", award.pool)
            if existing is not None:
                rules.delivery(existing, order, award)
            else:
                rules.replay(parts, order.question)
            credit = award.credit(order.holder)
            code, next_spent = service_effect(
                credit, self.spent(order), order.price, repeated=existing is not None, verified=True,
                original=award.provider == self.peer and original is not None and sha256_bytes(original) == award.ref)
            if code == 0:
                raise ValueError("uncommitted or unaffordable service")
            if existing is not None:
                return existing
            remaining = credit - next_spent
            raw = self._sign({"domain": rules.DELIVERY, "provider": self.peer, "ticket": order.ref,
                              "parts": parts, "price": order.price, "remaining": remaining})
            rules.delivery(raw, order, award)
            self.db.execute("INSERT INTO served VALUES(?,?,?,?,?)",
                            (order.ref, award.ref, order.holder, order.request, order.price))
            self._append("delivery", order.ref, raw)
        return raw


@contextmanager
def opened(home: Path, *, join: bool = False):
    state = home / "pool"
    if join:
        home.mkdir(mode=0o700, parents=True, exist_ok=True)
    private(home, directory=True)
    fresh = False
    if join:
        try:
            state.mkdir(mode=0o700)
            fresh = True
        except FileExistsError:
            pass
    private(state, directory=True)
    with exclusive(state, "server"):
        path = state / "service.sqlite"
        key_path = state / "pool-key.pem"
        if fresh:
            key = _new_key(key_path)
            create(path, b"")
        private(path)
        with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=rw", uri=True)) as db:
            db.execute("PRAGMA synchronous=FULL")
            db.execute("PRAGMA fullfsync=ON")
            if fresh:
                with db:
                    db.executescript(SCHEMA)
                    db.execute("INSERT INTO identity VALUES(1, ?)", (principal(key),))
            row = db.execute("SELECT peer FROM identity WHERE id=1").fetchone()
            if not row:
                raise ValueError("missing pool identity")
            yield Store(db, _read_key(key_path, principal_id(row[0])))


def retained(home: Path, kind: str, binding: str) -> tuple[str, bytes]:
    """Read only the public identity and an existing signed record."""
    state = home / "pool"
    private(home, directory=True)
    private(state, directory=True)
    path = state / "service.sqlite"
    private(path)
    with closing(sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)) as db:
        row = db.execute("SELECT identity.peer, records.raw FROM identity, records "
                         "WHERE identity.id=1 AND records.kind=? AND records.binding=?",
                         (kind, binding)).fetchone()
        if row is None:
            raise ValueError("no retained authorization")
        return principal_id(row[0]), row[1]
