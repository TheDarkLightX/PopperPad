"""A local retry log. Only signed issuer responses count as confirmations."""
from __future__ import annotations

import sqlite3
from contextlib import closing
from pathlib import Path

from ..core.codec import canonical_json_bytes
from ..core.peer_codec import decode, reference, uint
from ..core.peer_exchange import Command, authenticate
from ..core.peer_receipt import ACK, check_ack
from .identity import private


class Requests:
    def __init__(self, directory: Path):
        private(directory.parent, directory=True)
        directory.mkdir(mode=0o700, exist_ok=True)
        private(directory, directory=True)
        self.path = directory / "requests.db"
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("""CREATE TABLE IF NOT EXISTS requests (
                id TEXT PRIMARY KEY, command BLOB NOT NULL, publication BLOB, proof BLOB, refused TEXT)""")

    def stage(self, cmd: Command, publication: bytes | None) -> None:
        if cmd.action == "account" or (publication is not None) != (cmd.action == "finish"):
            raise ValueError("wrong local request context")
        if publication is not None:
            order = authenticate(publication, cmd.issuer)
            if order.action != "post" or order.binding != cmd.job:
                raise ValueError("different saved order")
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("BEGIN IMMEDIATE")
            db.execute("INSERT OR IGNORE INTO requests VALUES (?, ?, ?, NULL, NULL)",
                       (cmd.binding, cmd.raw, publication))
            if db.execute("SELECT command, publication FROM requests WHERE id=?",
                          (cmd.binding,)).fetchone() != (cmd.raw, publication):
                raise ValueError("different saved command")
            db.execute("UPDATE requests SET refused=NULL WHERE id=?", (cmd.binding,))

    def refuse(self, cmd: Command, error: str) -> None:
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("UPDATE requests SET refused=? WHERE id=? AND proof IS NULL", (error, cmd.binding))

    def confirm(self, cmd: Command, publication: bytes | None, challenge: str, reply: dict) -> None:
        proof = canonical_json_bytes({"format": ACK, "command": decode(cmd.raw), "challenge": challenge,
                                     "publication": decode(publication) if publication else None, "reply": reply})
        checked = check_ack(proof, cmd.issuer, cmd.binding)
        with closing(sqlite3.connect(self.path)) as db, db:
            db.execute("BEGIN IMMEDIATE")
            row = db.execute("SELECT proof FROM requests WHERE id=?", (cmd.binding,)).fetchone()
            if row is None:
                raise ValueError("missing saved request")
            if row[0] is not None:
                if check_ack(row[0], cmd.issuer, cmd.binding) != checked:
                    raise ValueError("conflicting issuer acknowledgements")
                return
            db.execute("UPDATE requests SET proof=?, refused=NULL WHERE id=?", (proof, cmd.binding))

    def read(self, request_id: str) -> tuple[Command, bytes | None, bytes | None]:
        with closing(sqlite3.connect(self.path)) as db:
            row = db.execute("SELECT command,publication,proof FROM requests WHERE id=?",
                             (reference(request_id),)).fetchone()
        if row is None:
            raise ValueError("unknown saved request")
        command = authenticate(row[0], decode(row[0])["issuer"])
        if command.binding != request_id:
            raise ValueError("saved command digest mismatch")
        return command, row[1], row[2]

    def recent(self, limit: int) -> list[dict]:
        with closing(sqlite3.connect(self.path)) as db:
            rows = db.execute("""SELECT id,command,proof IS NOT NULL,refused
                                 FROM requests ORDER BY rowid DESC LIMIT ?""", (uint(limit, 100, 1),))
            results = []
            for ref, raw, stored, error in rows:
                cmd = authenticate(raw, decode(raw)["issuer"])
                if cmd.binding != ref:
                    raise ValueError("saved command digest mismatch")
                status = "recorded" if stored else ("refused" if error is not None else "unconfirmed")
                results.append({"request": ref, "action": cmd.action, "issuer": cmd.issuer,
                                "job": cmd.job, "status": status, "error": error})
            return results
