"""A log and an acknowledgement journal on disk, changed step by step through the reference's own classes.

A step is ``[name, argument, ...]`` with the name of a method of ``Session``. One session keeps one log object, so
what that object remembers between appends is part of what the steps can see.
"""

from __future__ import annotations

import hashlib
import tempfile
from functools import cache
from pathlib import Path
from typing import Any

from popperpad.core.commit import CommitBundle, plan_commit
from popperpad.log import AppendOnlyLog
from popperpad.outbox import Outbox


@cache
def _folder() -> tempfile.TemporaryDirectory[str]:
    return tempfile.TemporaryDirectory(prefix="popperpad-parity-")


def log_on_disk(data: bytes) -> AppendOnlyLog:
    log = AppendOnlyLog(path=Path(_folder().name) / "log.jsonl")
    log.path.write_bytes(data)
    return log


def outbox_on_disk(log: Any, journal: bytes) -> Outbox:
    path = Path(_folder().name) / "acks.jsonl"
    path.write_bytes(journal)
    return Outbox(log=log, journal_path=path)


def request(fields: dict[str, Any]) -> dict[str, Any]:
    """Keyword arguments of the planners from JSON. Payload bytes travel as hexadecimal text."""
    pairs = {
        name: tuple((bytes.fromhex(data), kind) for data, kind in fields[name])
        for name in ("blobs", "prevalidated")
        if name in fields
    }
    if "prevalidated" in pairs:
        pairs["objects"] = pairs.pop("prevalidated")
    lists = {
        name: tuple(map(tuple, fields[name])) if name == "outbox" else tuple(fields[name])
        for name in ("objects", "outbox")
        if name in fields
    }
    return {**{name: value for name, value in fields.items() if name != "prevalidated"}, **lists, **pairs}


def failure(error: Exception) -> list[str]:
    return [type(error).__name__, str(error)]


class Session:
    def __init__(self) -> None:
        self.log = log_on_disk(b"")
        self.outbox = outbox_on_disk(self.log, b"")
        self.planned: CommitBundle | None = None

    def _path(self, name: str) -> Path:
        return self.log.path if name == "log" else self.outbox.journal.path

    def _written(self, name: str) -> str:
        return hashlib.sha256(self._path(name).read_bytes()).hexdigest()

    def _appended(self, record_hash: str) -> list[Any]:
        known = self.log._verified
        return [record_hash, self._written("log"), len(known.data), known.count, known.head]

    def append(self, core: dict[str, Any]) -> list[Any]:
        return self._appended(self.log.append(core).record_hash)

    def commit(self, fields: dict[str, Any]) -> list[Any]:
        """Plan at the current head, then publish."""
        planned = plan_commit(expected_head=self.log.head(), **request(fields))
        assert isinstance(planned, CommitBundle)
        self.planned = planned
        return self.publish(planned.expected_head)

    def publish(self, expected_head: str | None = None) -> list[Any]:
        """Publish the last planned commit, which may be there already."""
        if self.planned is None:
            return []
        head = self.planned.expected_head if expected_head is None else expected_head
        return self._appended(self.log.append_prepared(self.planned, expected_head=head).record_hash)

    def acknowledge(self, index: int, handler_id: str, delivered_at: str, receipt: dict[str, Any]) -> list[Any]:
        """Acknowledge one of the committed effects, which may be acknowledged already."""
        effects = self.outbox.committed_effects()
        if index >= len(effects):
            return []
        acknowledged = self.outbox.journal.append_idempotent(
            effect=effects[index], handler_id=handler_id, delivered_at=delivered_at, delivery_receipt=receipt
        )
        return [acknowledged.ack_hash, self._written("journal")]

    def replace(self, name: str, old: str, new: str) -> str:
        """Change the first place in a file that holds ``old``, behind the back of the log and the journal."""
        path = self._path(name)
        path.write_bytes(path.read_bytes().replace(old.encode(), new.encode(), 1))
        return self._written(name)

    def add_bytes(self, name: str, data: str) -> str:
        path = self._path(name)
        path.write_bytes(path.read_bytes() + bytes.fromhex(data))
        return self._written(name)

    def swap_lines(self, name: str) -> str:
        """Put the lines of a file in the opposite order."""
        path = self._path(name)
        with path.open("rb") as file:
            lines = file.readlines()
        path.write_bytes(b"".join(reversed(lines)))
        return self._written(name)

    def reopen(self) -> None:
        """Go on with a new log object, which remembers nothing."""
        self.log = AppendOnlyLog(path=self.log.path)
        self.outbox.log = self.log

    def head(self) -> str:
        return self.log.head()

    def verify(self) -> None:
        self.log.verify()

    def journal_head(self) -> str:
        return self.outbox.journal.head()

    def pending(self) -> list[Any]:
        return [effect.effect_id for effect in self.outbox.pending().effects]


def run(steps: list[list[Any]]) -> list[dict[str, Any]]:
    session, answers = Session(), []
    for name, *arguments in steps:
        try:
            answers.append({"value": getattr(session, name)(*arguments)})
        except Exception as error:
            answers.append({"error": failure(error)})
    return answers
