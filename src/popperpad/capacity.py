"""Owner-provisioned capacity and billing reservations with durable request IDs."""
from __future__ import annotations

import os
import sqlite3
from contextlib import contextmanager
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Protocol

from .core.codec import canonical_hash
from .science import _reference, natural

CAPACITY_REQUEST = "popperpad/capacity-request/1"
CAPACITY_POLICY = "popperpad/capacity-policy/1"


@dataclass(frozen=True)
class CapacityLine:
    scope: str
    image: str
    reservations: int
    spend: int

    def __post_init__(self):
        if not self.scope or not _reference(self.image) or not natural(self.reservations) or not natural(self.spend):
            raise ValueError("invalid lead capacity line")


@dataclass(frozen=True)
class CapacityRequest:
    scope: str
    image: str
    reservation: str
    ceiling: int

    def __post_init__(self):
        if not self.scope or not _reference(self.image) or not self.reservation or not natural(self.ceiling):
            raise ValueError("invalid provider reservation")


@dataclass(frozen=True)
class Provisioned:
    allocation: str
    spent: int

    def __post_init__(self):
        if not self.allocation or not natural(self.spent):
            raise ValueError("invalid provider billing receipt")


class Provider(Protocol):
    def lookup(self, request_id: str) -> Provisioned | None: ...

    def provision(self, request_id: str, request: CapacityRequest) -> Provisioned:
        """Idempotently provision at the declared ceiling and journal the charge."""
        ...


class CapacityBroker:
    """Reconcile preapproved elastic capacity. Self-hosted work uses no broker."""

    def __init__(self, database: Path, approvals: tuple[CapacityLine, ...]):
        self._database = Path(database).resolve()
        self._approvals = {(line.scope, line.image): line for line in approvals}
        if len(self._approvals) != len(approvals):
            raise ValueError("overlapping capacity lines")
        policy = canonical_hash(CAPACITY_POLICY, [asdict(self._approvals[key]) for key in sorted(self._approvals)])
        # Journal disclosure is scoped to its operator. A concurrent opener
        # shares the same file and verifies the same approval commitment.
        fd = os.open(self._database, os.O_CREAT | os.O_WRONLY, 0o600)
        os.close(fd)
        with self._transaction() as db:
            db.execute("CREATE TABLE IF NOT EXISTS policy (commitment TEXT PRIMARY KEY)")
            db.execute("""CREATE TABLE IF NOT EXISTS reservation (
                identity TEXT PRIMARY KEY, scope TEXT NOT NULL, image TEXT NOT NULL, name TEXT NOT NULL,
                ceiling TEXT NOT NULL, allocation TEXT, spent TEXT, UNIQUE (scope, image, name)
            )""")
            pinned = db.execute("SELECT commitment FROM policy").fetchone()
            if pinned is not None and pinned != (policy,):
                raise ValueError("capacity approvals differ from the billing journal")
            db.execute("INSERT OR IGNORE INTO policy VALUES (?)", (policy,))

    @contextmanager
    def _transaction(self):
        # Lock contention is retriable. A wait never creates spending authority.
        db = sqlite3.connect(self._database, timeout=0)
        try:
            db.execute("PRAGMA synchronous = EXTRA")
            db.execute("BEGIN IMMEDIATE")
            yield db
            db.commit()
        finally:
            db.close()

    def reconcile(self, request: CapacityRequest, provider: Provider) -> Provisioned:
        key = (request.scope, request.image)
        line = self._approvals.get(key)
        if line is None:
            raise PermissionError("scope and image require lead capacity approval")
        identity = canonical_hash(CAPACITY_REQUEST, asdict(request))
        with self._transaction() as db:
            old = db.execute("SELECT identity, allocation, spent FROM reservation "
                             "WHERE scope=? AND image=? AND name=?", (*key, request.reservation)).fetchone()
            if old is not None:
                if old[0] != identity:
                    raise ValueError("capacity reservation reused with different terms")
                if old[1] is not None:
                    return Provisioned(old[1], int(old[2]))
            else:
                ceilings = db.execute("SELECT ceiling FROM reservation WHERE scope=? AND image=?", key).fetchall()
                if len(ceilings) >= line.reservations or sum(int(row[0]) for row in ceilings) + request.ceiling > line.spend:
                    raise ValueError("capacity or spend budget exhausted")
                db.execute("INSERT INTO reservation VALUES (?,?,?,?,?,NULL,NULL)",
                           (identity, *key, request.reservation, str(request.ceiling)))
        observed = provider.lookup(identity)
        if observed is None:
            observed = provider.provision(identity, request)
        if not isinstance(observed, Provisioned) or observed.spent > request.ceiling:
            raise ValueError("provider receipt exceeds the approved billing terms")
        with self._transaction() as db:
            stored = db.execute("SELECT allocation, spent FROM reservation WHERE identity=?", (identity,)).fetchone()
            if stored[0] is not None and stored != (observed.allocation, str(observed.spent)):
                raise ValueError("provider changed its durable billing receipt")
            db.execute("UPDATE reservation SET allocation=?, spent=? WHERE identity=?",
                       (observed.allocation, str(observed.spent), identity))
        return observed

    def billing(self) -> tuple[Provisioned, ...]:
        with self._transaction() as db:
            rows = db.execute("SELECT allocation, spent FROM reservation WHERE spent IS NOT NULL ORDER BY identity")
            return tuple(Provisioned(allocation, int(spent)) for allocation, spent in rows)
