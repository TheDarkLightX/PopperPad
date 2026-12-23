from __future__ import annotations

import io
import json
import os
import tempfile
from contextlib import contextmanager
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterable, Iterator, Mapping

from .canonical import canonical_json_bytes, stable_sha256
from .core.commit import (
    CommitBundle,
    logical_authority_scope,
    validate_commit_bundle,
    validate_commit_record,
)
from .core.result import Reject
from .core.values import thaw_json
from .refs import REF_RE, ValidationError, require


_LOG_SCHEMA_V1 = "popperpad/log_record/v1"
_LOG_SCHEMA_V2 = "popperpad/log_record/v2"


def utc_now_iso() -> str:
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


@dataclass(frozen=True, slots=True)
class AppendResult:
    record_hash: str


@dataclass(frozen=True, slots=True)
class _VerifiedLog:
    """Log bytes that passed every check, and what the next record is checked against."""

    data: bytes
    count: int
    head: str


_NOTHING_VERIFIED = _VerifiedLog(data=b"", count=0, head="")


def _parsed_lines(lines: Iterable[str], *, count: int = 0) -> Iterator[Mapping[str, Any]]:
    """Parse the lines after the first ``count`` records. Blank lines are no records."""

    for line in lines:
        text = line.strip()
        if not text:
            continue
        count += 1
        yield _parsed_line(text, f"line {count}")


def _parsed_line(text: str, where: str) -> Mapping[str, Any]:
    try:
        record = json.loads(text)
    except (ValueError, RecursionError) as exc:
        raise ValidationError(f"log corruption: {where} is not JSON: {exc}") from exc
    require(isinstance(record, dict), f"log corruption: {where} is not an object")
    return record


def _strip_record_hash(record: Mapping[str, Any]) -> dict[str, Any]:
    out = dict(record)
    out.pop("record_hash", None)
    return out


def _read_last_nonempty_line(path: Path) -> str:
    if not path.exists():
        return ""
    try:
        size = path.stat().st_size
    except FileNotFoundError:
        return ""
    if size == 0:
        return ""

    with path.open("rb") as handle:
        handle.seek(0, os.SEEK_END)
        position = handle.tell()
        buffer = b""
        while position > 0:
            # Read twice as much each time, so a record of any length takes few reads.
            step = min(max(4096, len(buffer)), position)
            position -= step
            handle.seek(position)
            buffer = handle.read(step) + buffer
            # The newline that ends the last record does not show where that record starts.
            if b"\n" not in buffer.rstrip() and position != 0:
                continue
            lines = [line for line in buffer.splitlines() if line.strip()]
            if lines:
                return lines[-1].decode("utf-8")
    return ""


def _logical_commit_records(record: Mapping[str, Any]) -> Iterator[Mapping[str, Any]]:
    created_at = str(record.get("created_at", ""))
    commit_hash = str(record.get("record_hash", ""))
    receipt = record.get("receipt")
    policy_version = receipt.get("policy_version") if isinstance(receipt, Mapping) else None
    authority_scope = logical_authority_scope(policy_version)
    for item in record.get("objects", ()) or ():
        if not isinstance(item, Mapping):
            continue
        fields = {
            "schema": _LOG_SCHEMA_V1,
            "op": "add_object",
            "created_at": created_at,
            "obj_ref": str(item.get("ref", "")),
            "obj_schema": str(item.get("schema", "")),
            "commit_record_hash": commit_hash,
        }
        if authority_scope is not None:
            fields["authority_scope"] = authority_scope
        yield fields
    for item in record.get("blobs", ()) or ():
        if not isinstance(item, Mapping):
            continue
        yield {
            "schema": _LOG_SCHEMA_V1,
            "op": "add_blob",
            "created_at": created_at,
            "blob_ref": str(item.get("ref", "")),
            "media_type": str(item.get("media_type", "application/octet-stream")),
            "commit_record_hash": commit_hash,
        }


class AppendOnlyLog:
    """Hash-chained JSONL authority log with atomic compare-and-swap append.

    Version-1 records remain readable. Version-2 ``commit_bundle`` records are
    physical atomic records and are projected into legacy add-object/add-blob
    records for existing index and doctor consumers.
    """

    # What this instance last read from disk and verified before an append.
    _verified = _NOTHING_VERIFIED

    def __init__(self, *, path: Path):
        self.path = Path(path).resolve()
        self.lock_path = self.path.with_name(self.path.name + ".lock")

    def init(self) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        if not self.path.exists():
            self.path.touch(mode=0o600)
        self.lock_path.touch(mode=0o600, exist_ok=True)

    @contextmanager
    def _lock(self):
        try:
            import fcntl  # linux/mac
        except Exception:
            fcntl = None

        self.path.parent.mkdir(parents=True, exist_ok=True)
        descriptor = os.open(str(self.lock_path), os.O_RDWR | os.O_CREAT, 0o600)
        try:
            if fcntl is not None:
                fcntl.flock(descriptor, fcntl.LOCK_EX)
            yield
        finally:
            try:
                if fcntl is not None:
                    fcntl.flock(descriptor, fcntl.LOCK_UN)
            finally:
                os.close(descriptor)

    def _head_unlocked(self) -> str:
        line = _read_last_nonempty_line(self.path)
        if not line:
            return ""
        record_hash = _parsed_line(line, "the last line").get("record_hash", "")
        require(
            isinstance(record_hash, str) and bool(REF_RE.fullmatch(record_hash)),
            "log corruption: invalid record_hash",
        )
        return record_hash

    def head(self) -> str:
        return self._head_unlocked()

    def append(self, record_core: Mapping[str, Any]) -> AppendResult:
        """Append one legacy v1 record using atomic whole-file replacement."""

        record = dict(record_core)
        require(record.get("schema") == _LOG_SCHEMA_V1, f"log record schema must be {_LOG_SCHEMA_V1}")
        require(isinstance(record.get("op"), str) and record.get("op"), "log record op must be set")
        require(
            isinstance(record.get("created_at"), str) and record.get("created_at"),
            "log record created_at must be set",
        )

        with self._lock():
            previous = self._head_unlocked()
            record["prev_record_hash"] = previous
            record_hash = stable_sha256(record)
            full = {**record, "record_hash": record_hash}
            # A caller's own record_hash, or keys that are not text, can change the hash of the
            # stored record. Every later append would then refuse the whole log.
            read_back = json.loads(canonical_json_bytes(full))
            require(
                stable_sha256(_strip_record_hash(read_back)) == record_hash,
                "log record does not read back as written",
            )
            self._append_line_atomically_unlocked(full)
            return AppendResult(record_hash=record_hash)

    def append_prepared(self, planned: CommitBundle, *, expected_head: str) -> AppendResult:
        """Publish one semantically validated receipt-v2 bundle by compare-and-swap."""

        if type(planned) is not CommitBundle:
            raise TypeError("prepared publication requires a CommitBundle")
        validated = validate_commit_bundle(planned)
        if isinstance(validated, Reject):
            raise ValueError(f"{validated.code}: {thaw_json(validated.details)}")
        require(
            validated.expected_head == expected_head,
            "prepared record is bound to another head",
        )
        full = thaw_json(validated.record)
        require(isinstance(full, Mapping), "validated record must be an object")

        with self._lock():
            current_head = self._head_unlocked()
            require(current_head == expected_head, "commit conflict: authoritative log head changed")
            self._append_line_atomically_unlocked(full)
        return AppendResult(record_hash=validated.record_hash)

    def _append_line_atomically_unlocked(self, obj: Mapping[str, Any]) -> None:
        existing = self.path.read_bytes() if self.path.exists() else b""
        require(not existing or existing.endswith(b"\n"), "log corruption: final record is incomplete")

        # Only bytes read back and checked are remembered, never bytes this instance just wrote.
        # Compare the bytes themselves: an equal length and head do not show that an earlier
        # record is unchanged.
        known = self._verified
        if not existing.startswith(known.data):
            known = _NOTHING_VERIFIED
        # Decode all of it first, so that an encoding error names its position in the file.
        existing.decode("utf-8")
        tail = existing[len(known.data) :].decode("utf-8")
        # Same line rule as iter_raw_records. str.splitlines() would also break a record at a
        # U+0085, U+2028 or U+2029 inside its text, which canonical JSON leaves unescaped.
        records = _parsed_lines(io.StringIO(tail, newline=None), count=known.count)
        count, head = self._verify_records(records, count=known.count, previous=known.head)
        self._verified = _VerifiedLog(data=existing, count=count, head=head)

        next_bytes = existing + canonical_json_bytes(obj)

        descriptor, temporary_name = tempfile.mkstemp(
            prefix=self.path.name + ".",
            suffix=".tmp",
            dir=str(self.path.parent),
        )
        temporary_path = Path(temporary_name)
        try:
            os.fchmod(descriptor, 0o600)
            with os.fdopen(descriptor, "wb") as handle:
                handle.write(next_bytes)
                handle.flush()
                os.fsync(handle.fileno())
            os.replace(str(temporary_path), str(self.path))
            try:
                directory_descriptor = os.open(str(self.path.parent), os.O_DIRECTORY)
                try:
                    os.fsync(directory_descriptor)
                finally:
                    os.close(directory_descriptor)
            except (AttributeError, OSError):
                pass
        finally:
            try:
                if temporary_path.exists():
                    temporary_path.unlink()
            except OSError:
                pass

    def iter_raw_records(self) -> Iterator[Mapping[str, Any]]:
        if not self.path.exists():
            return
        with self.path.open("r", encoding="utf-8") as handle:
            yield from _parsed_lines(handle)

    def iter_records(self) -> Iterator[Mapping[str, Any]]:
        """Iterate the legacy logical projection consumed by indexes and doctor."""

        for record in self.iter_raw_records():
            if record.get("schema") == _LOG_SCHEMA_V2 and record.get("op") == "commit_bundle":
                yield from _logical_commit_records(record)
            else:
                yield record

    def verify(self) -> None:
        self._verify_records(self.iter_raw_records())

    @staticmethod
    def _verify_records(
        records: Iterator[Mapping[str, Any]], *, count: int = 0, previous: str = ""
    ) -> tuple[int, str]:
        """Verify records that follow ``count`` verified ones ending in hash ``previous``.

        Returns the count and hash after them, so a log checked in parts gives the same
        result, and the same line numbers in errors, as a log checked at once.
        """

        index = count
        for index, record in enumerate(records, start=count + 1):
            schema = record.get("schema")
            require(schema in {_LOG_SCHEMA_V1, _LOG_SCHEMA_V2}, f"log corruption: bad schema at line {index}")
            record_hash = record.get("record_hash")
            require(
                isinstance(record_hash, str) and bool(REF_RE.fullmatch(record_hash)),
                f"log corruption: bad record_hash at line {index}",
            )
            require(
                str(record.get("prev_record_hash", "")) == previous,
                f"log corruption: prev_record_hash mismatch at line {index}",
            )
            if schema == _LOG_SCHEMA_V1:
                expected = stable_sha256(_strip_record_hash(record))
                require(
                    expected == record_hash,
                    f"log corruption: record_hash mismatch at line {index}",
                )
            else:
                validated = validate_commit_record(record, allow_legacy_receipt=True)
                if isinstance(validated, Reject):
                    raise ValidationError(
                        f"log corruption: record_hash mismatch ({validated.code}) at line {index}: "
                        f"{thaw_json(validated.details)}"
                    )
                require(
                    validated.record_hash == record_hash,
                    f"log corruption: record_hash mismatch at line {index}",
                )
            previous = record_hash
        return index, previous

    def stats(self) -> dict[str, Any]:
        count = 0
        head = ""
        for record in self.iter_raw_records():
            count += 1
            head = str(record.get("record_hash", ""))
        return {"event_count": count, "head": head}
