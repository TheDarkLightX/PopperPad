"""Foreground, outbound-only worker. The network cannot opt in a machine."""
from __future__ import annotations

import sqlite3
import time
from contextlib import closing
from dataclasses import asdict
from pathlib import Path

from ..core.codec import canonical_json_bytes, sha256_bytes
from ..core.peer_codec import decode, reference, uint
from ..core.peer_control import Gate
from ..core.peer_exchange import Caps, Selection, can_work
from ..core.peer_reader import check_answer
from ..science import principal
from .client import Client
from .execution import execute
from .health import clear
from .identity import exclusive, load_key, private

POLL = 0.25
HEARTBEAT = 2.0


class Controls:
    """Atomic disable/pause latches and a one-use, local launch journal."""

    def __init__(self, home: Path):
        private(home, directory=True)
        self.path = home / "worker.db"
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("CREATE TABLE IF NOT EXISTS control (id INTEGER PRIMARY KEY, state TEXT, serial INTEGER)")
            db.execute("INSERT OR IGNORE INTO control VALUES (1,'disabled',0)")
            db.execute("""CREATE TABLE IF NOT EXISTS attempts (
                id TEXT PRIMARY KEY, job TEXT, grant BLOB, status TEXT, checked INTEGER)""")
            db.execute("CREATE TABLE IF NOT EXISTS meters (attempt TEXT PRIMARY KEY, usage BLOB)")

    def set(self, action: str) -> None:
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("BEGIN IMMEDIATE")
            prior, serial = db.execute("SELECT state,serial FROM control").fetchone()
            if action == "disable":
                state, serial = "disabled", serial + 1
            elif action == "cancel":
                state, serial = prior, serial + 1
            elif action == "pause" and prior != "disabled":
                state = "paused"
            elif (action == "resume" and prior == "paused") or (action == "enable" and prior == "disabled"):
                state = "enabled"
            else:
                raise ValueError("incompatible worker control")
            db.execute("UPDATE control SET state=?,serial=? WHERE id=1", (state, serial))

    def read(self) -> tuple[str, int]:
        with closing(sqlite3.connect(self.path)) as db:
            return db.execute("SELECT state,serial FROM control WHERE id=1").fetchone()

    def reserve(self, attempt: str, job: str, raw: bytes, serial: int) -> None:
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("BEGIN IMMEDIATE")
            if db.execute("SELECT state,serial FROM control").fetchone() != ("enabled", serial):
                raise ValueError("worker no longer enabled")
            db.execute("INSERT INTO attempts VALUES (?,?,?,'reserved',0)", (attempt, job, raw))

    def mark(self, attempt: str, status: str, checked: int):
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("UPDATE attempts SET status=?,checked=? WHERE id=?", (status, checked, attempt))

    def record(self, attempt: str, usage: dict):
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("INSERT OR REPLACE INTO meters VALUES (?,?)", (attempt, canonical_json_bytes(usage)))

    def status(self) -> dict:
        with closing(sqlite3.connect(self.path)) as db:
            db.row_factory = sqlite3.Row
            row = db.execute("SELECT id,job,status,checked FROM attempts ORDER BY rowid DESC LIMIT 1").fetchone()
            last = dict(row) if row else None
            if last:
                usage = db.execute("SELECT usage FROM meters WHERE attempt=?", (last["id"],)).fetchone()
                if usage:
                    last["usage"] = decode(usage[0])
            return {"state": self.read()[0], "last": last}


def _pick(client: Client, controls: Controls, serial: int, selector: Selection, wait_seconds: int):
    end = time.monotonic() + uint(wait_seconds, 600)
    delay = 1
    while True:
        if controls.read() != ("enabled", serial):
            raise ValueError("worker no longer enabled")
        if wait_seconds and time.monotonic() >= end:
            raise ValueError("no eligible order")
        terms = client.match(selector)
        if controls.read() != ("enabled", serial):
            raise ValueError("worker no longer enabled")
        if wait_seconds and time.monotonic() >= end:
            raise ValueError("no eligible order")
        if terms is not None:
            return terms
        if time.monotonic() >= end:
            raise ValueError("no eligible order")
        time.sleep(min(delay, max(0.0, end - time.monotonic())))
        delay = min(8, delay * 2)


def work(client: Client, home: Path, job: str | None, caps: Caps, *, mode: str, minimum: int,
         limit: int = 0, sensor=clear, selector: Selection | None = None, wait_seconds: int = 0) -> dict:
    """Consent to exactly one visible order. Never replace or downgrade a signed mode."""
    with exclusive(home, "worker"):
        key = load_key(home)
        who = principal(key)
        controls = Controls(home)
        state, serial = controls.read()
        if state != "enabled":
            raise ValueError("explicitly enable the worker first")
        available = client.remaining
        if available > caps.network_bytes:
            raise ValueError("use a client with the consented network budget")
        source = Path(__file__).with_name("_kernel.py").read_bytes()
        runtime = sha256_bytes(source)
        if selector is not None:
            if (job is not None or selector.worker != who or selector.mode != mode
                    or selector.minimum != minimum or selector.runtime != runtime or selector.steps != caps.steps):
                raise ValueError("selection differs from local terms")
            terms = _pick(client, controls, serial, selector, wait_seconds)
            job = terms.order.job
        else:
            if job is None or wait_seconds:
                raise ValueError("expected exactly one job")
            offer = client.order(job)
            terms = offer.terms
            if offer.phase not in ("open", "leased", "running"):
                raise ValueError("order is closed")
        can_work(terms, who=who, mode=mode, minimum=minimum, limit=limit,
                 caps=caps, runtime=runtime, now=client.clock())
        gate = Gate()
        for _ in range(2):
            state, current_serial = controls.read()
            gate = gate.poll(clear=sensor(), control=state, live=current_serial == serial)
            if not gate.clear_polls:
                raise ValueError("worker held by owner or local sensors")
            if not gate.permitted:
                time.sleep(POLL)
        if controls.read() != ("enabled", serial):
            raise ValueError("worker no longer enabled")
        claim = client.prepare(key, "claim", {"job": job, "mode": mode, "amount": terms.amount,
                                              "limit": uint(limit), "caps": asdict(caps)})
        saved = home / "requests"
        began = time.monotonic()
        deadline = began + caps.wall_seconds
        grant = client.submit(claim, save=saved)
        attempt = reference(grant["attempt"])
        expiry = uint(grant["expires"], terms.order.expires)
        if (grant["phase"] != "leased" or grant["worker"] != who
                or grant["consent"] != sha256_bytes(claim) or expiry <= client.clock()):
            raise ValueError("grant mismatch")
        ref = {"job": job, "attempt": attempt}
        checked = 0
        reserved = False
        last_poll = last_live = float("-inf")
        settling = False

        def progress(phase, count):
            nonlocal checked
            checked = count
            controls.mark(attempt, phase, count)

        def check_deadline():
            if time.monotonic() >= deadline or not terms.order.issued <= client.clock() < expiry:
                raise TimeoutError("worker deadline")

        def allowed():
            nonlocal last_poll, last_live, gate
            while True:
                check_deadline()
                if time.monotonic() - last_poll >= POLL:
                    state, generation = controls.read()
                    prior = gate.permitted
                    gate = gate.poll(clear=sensor(), control=state, live=generation == serial)
                    last_poll = time.monotonic()
                    if gate.stopped:
                        raise ValueError("worker stopped")
                    if prior and not gate.permitted:
                        progress("held", checked)
                        last_live = float("-inf")
                    if not prior and gate.permitted:
                        progress("computing", checked)
                if not gate.permitted:
                    time.sleep(POLL)
                    continue
                if time.monotonic() - last_live >= HEARTBEAT:
                    issued = time.monotonic()
                    if client.call("current", **ref).get("current") is not True:
                        raise ValueError("grant no longer current")
                    check_deadline()
                    last_live = time.monotonic()
                    if last_live - issued >= HEARTBEAT:
                        raise TimeoutError("stale liveness response")
                    # Refresh the local stop/hold latch after a blocking peer call.
                    last_poll = float("-inf")
                    continue
                check_deadline()
                return

        try:
            controls.reserve(attempt, job, claim, serial)
            reserved = True
            check_deadline()
            start = client.submit(client.prepare(key, "start", ref), save=saved)
            check_deadline()
            if (start["phase"] != "running" or start["attempt"] != attempt or start["worker"] != who
                    or start["consent"] != grant["consent"] or start["expires"] != expiry):
                raise ValueError("current grant mismatch")
            gate = Gate()
            answer, usage = execute(source, terms.problem, caps, home, deadline, allowed, progress)
            usage.update(application_bytes=available - client.remaining,
                         through_exit_us=int((time.monotonic() - began) * 1_000_000))
            controls.record(attempt, usage)
            check_answer(terms.problem, terms.order.body()["record"], answer)
            last_poll = last_live = float("-inf")
            allowed()
            command = client.prepare(key, "finish", {**ref, "answer": answer})
            settling = True
            receipt = client.submit(command, save=saved, publication=terms.order.raw)
            if (receipt["phase"] != "complete" or receipt["worker"] != who
                    or receipt["attempt"] != attempt or receipt["mode"] != terms.mode
                    or receipt["amount"] != terms.amount):
                raise ValueError("unexpected settlement")
            usage["application_bytes"] = available - client.remaining
            controls.record(attempt, usage)
            progress("complete", checked)
            return {**receipt, "usage": usage, "request": sha256_bytes(command)}
        except BaseException:
            if reserved:
                progress("unconfirmed" if settling else "stopped", checked)
            if not settling:
                try:
                    client.submit(client.prepare(key, "release", ref))
                except (OSError, ValueError):
                    pass  # The lease will expire even if the issuer cannot be reached.
            raise
