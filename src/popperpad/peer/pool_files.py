"""Bounded public files. No received names, executables or output paths."""
from __future__ import annotations

import os
import re
import stat
import tempfile
from dataclasses import dataclass
from pathlib import Path

from ..core import peer_board as rules
from ..core.codec import canonical_json_bytes as encode
from ..core.codec import sha256_bytes
from ..core.peer_codec import MAX_FRAME, decode, principal_id, reference, uint
from ..core.peer_exchange import MAX_ACTIVE
from ..core.peer_plan import MAX_DEVICES
from ..core.peer_reader import MAX_RECORD
from .client import runtime_id
from .publication import read_file

# Bound directory work even if a synced directory contains junk. One page,
# 512 requests and room for 64 views with 64 returns, plus service records.
MAX_ENTRIES = 1 + MAX_ACTIVE + MAX_DEVICES * (MAX_DEVICES + 9)
OFFER_NAME = re.compile(r"offer-([0-9a-f]{64})\.json")


def location(home: Path, folder: Path) -> Path:
    """The operator controls these directory paths and their ancestors."""
    local = home.resolve()
    board = folder.resolve()
    if folder.is_symlink() or board.is_relative_to(local) or local.is_relative_to(board):
        raise ValueError("use a separate public directory outside the private home")
    return board


def publish(path: Path, data: bytes) -> None:
    """Atomic no-replace with exact re-export. Never overwrite someone else's file."""
    if not 0 < len(data) <= MAX_FRAME:
        raise ValueError("oversized public record")
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".posting-", delete=False) as tmp:
        staging = Path(tmp.name)
        try:
            tmp.write(data)
            tmp.flush()
            os.fsync(tmp.fileno())
            try:
                os.link(staging, path, follow_symlinks=False)
            except FileExistsError:
                pass
            if read_file(path, len(data)) != data:
                raise ValueError("public record conflicts with existing bytes")
        finally:
            staging.unlink(missing_ok=True)


def create_page(folder: Path, jobs: list[tuple[int, Path]], slots: int) -> dict:
    uint(len(jobs), MAX_ACTIVE, 1)
    records = []
    for value, source in jobs:
        raw = read_file(source, MAX_RECORD)
        records.append((sha256_bytes(raw), value, raw))
    records.sort()
    raw = encode({"domain": rules.PAGE, "needs": [[job, n] for job, n, _ in records], "slots": slots})
    page = rules.page(raw, sha256_bytes(raw), tuple(r for _, _, r in records), runtime_id())
    folder.mkdir(mode=0o700)
    for job, _, question in records:
        publish(folder / f"request-{job[7:]}.json", question)
    publish(folder / "pool.json", raw)
    return {"pool": page.pool, "requests": len(page.needs), "slots": slots}


@dataclass(frozen=True)
class Board:
    path: Path
    page: rules.Page

    @classmethod
    def read(cls, path: Path, expected: str) -> Board:
        if not stat.S_ISDIR(path.lstat().st_mode):
            raise ValueError("expected a public pool directory")
        raw = read_file(path / "pool.json", MAX_FRAME)
        entries = rules.requirements(raw, expected)
        questions = tuple(read_file(path / f"request-{job[7:]}.json", MAX_RECORD) for job, _ in entries)
        return cls(path, rules.page(raw, expected, questions, runtime_id()))

    def offer_path(self, peer: str) -> Path:
        return self.path / f"offer-{principal_id(peer)}.json"

    def grant_path(self, provider: str) -> Path:
        return self.path / f"grant-{principal_id(provider)}.json"

    def result_path(self, view: str, peer: str) -> Path:
        return self.path / f"result-{reference(view)[7:]}-{principal_id(peer)}.json"

    def view_path(self, view: str) -> Path:
        return self.path / f"view-{reference(view)[7:]}.json"

    def ticket_path(self, ticket: str) -> Path:
        return self.path / f"redeem-{reference(ticket)[7:]}.json"

    def delivery_path(self, ticket: str) -> Path:
        return self.path / f"delivery-{reference(ticket)[7:]}.json"

    def names(self, pattern: re.Pattern, maximum: int) -> list[str]:
        keys = []
        with os.scandir(self.path) as entries:
            for index, entry in enumerate(entries, 1):
                if index > MAX_ENTRIES:
                    raise ValueError("pool directory too large")
                match = pattern.fullmatch(entry.name)
                if match:
                    uint(len(keys) + 1, maximum)
                    keys.append(match[1])
        return sorted(keys)

    def current(self) -> bytes:
        offers = []
        for k in self.names(OFFER_NAME, MAX_DEVICES):
            record = decode(read_file(self.offer_path(k), MAX_RECORD))
            if record.get("peer") != k:
                raise ValueError("different offer key")
            offers.append(record)
        return encode({"domain": rules.VIEW, "pool": self.page.pool, "offers": offers})

    def observe(self, expected: str | None = None, *, save: bool = False) -> rules.View:
        if expected is None:
            raw = self.current()
        else:
            try:
                raw = read_file(self.view_path(expected), MAX_FRAME)
            except FileNotFoundError:
                raw = self.current()
        view = rules.observe(self.page, raw, expected)
        if save:
            publish(self.view_path(view.ref), raw)
        return view

    def collect(self, view: rules.View, evidence=None) -> rules.Tally:
        """A sealed grant names its exact subset. Later arrivals do not invalidate it."""
        replies = []
        if evidence is None:
            entries = ((peer, None) for peer, _ in view.pick.assignments)
        else:
            entries = iter(evidence)
        for peer, expected in entries:
            try:
                raw = read_file(self.result_path(view.ref, peer), MAX_FRAME)
            except FileNotFoundError:
                if expected is None:
                    continue
                raise
            if decode(raw).get("peer") != peer or (expected and sha256_bytes(raw) != expected):
                raise ValueError("different result file")
            replies.append(raw)
        return rules.tally(self.page, view, tuple(replies))

    def grant(self, provider: str, expected: str | None = None) -> rules.Grant:
        raw = read_file(self.grant_path(provider), MAX_FRAME)
        if expected is not None and sha256_bytes(raw) != reference(expected):
            raise ValueError("different public grant")
        ref, evidence = rules.grant_inputs(raw, self.page.pool, provider)
        view = self.observe(ref)
        tally = self.collect(view, evidence)
        return rules.grant(raw, provider, view, tally)
