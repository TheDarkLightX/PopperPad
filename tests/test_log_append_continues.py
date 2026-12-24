"""Whatever the log accepts, it must be able to continue from."""

from __future__ import annotations

from pathlib import Path

import pytest

from popperpad.log import AppendOnlyLog
from popperpad.pad import PopperPad
from popperpad.refs import ValidationError


CORE = {"schema": "popperpad/log_record/v1", "op": "note", "created_at": "2026-01-01T00:00:00Z"}


def _log(tmp_path: Path) -> AppendOnlyLog:
    log = AppendOnlyLog(path=tmp_path / "log.jsonl")
    log.init()
    return log


def test_pad_accepts_writes_after_a_commit_with_many_blobs(tmp_path: Path) -> None:
    pad = PopperPad(root=tmp_path)
    pad.init()
    pad.commit_values(blobs=tuple((b"%d" % index, "text/plain") for index in range(200)))
    pad.put_blob(b"next")
    assert pad.doctor().ok


@pytest.mark.parametrize("earlier_records", [0, 1])
@pytest.mark.parametrize("line_bytes", [4095, 4096, 4097, 4098, 8192, 12288, 12289, 50_000])
def test_head_reads_a_last_record_of_any_length(tmp_path: Path, earlier_records: int, line_bytes: int) -> None:
    log = _log(tmp_path)
    for _ in range(earlier_records):
        log.append(CORE)
    before = log.path.stat().st_size
    log.append({**CORE, "text": ""})
    overhead = log.path.stat().st_size - before
    log.path.write_bytes(log.path.read_bytes()[:before])

    last = log.append({**CORE, "text": "x" * (line_bytes - overhead)})
    assert log.path.stat().st_size - before == line_bytes
    assert log.head() == last.record_hash
    log.path.write_bytes(log.path.read_bytes() + b"\n \n" * 3000)
    assert log.head() == last.record_hash


@pytest.mark.parametrize(
    "extra",
    [
        {"record_hash": "x"},
        {"record_hash": None},
        {"counts": {1: "a", 2: "b", 10: "c"}},
    ],
)
def test_append_refuses_a_record_it_could_not_verify_later(tmp_path: Path, extra: dict[str, object]) -> None:
    log = _log(tmp_path)
    log.append(CORE)
    before = log.path.read_bytes()
    with pytest.raises(ValidationError, match="log record does not read back as written"):
        log.append({**CORE, **extra})
    assert log.path.read_bytes() == before
    log.append(CORE)
    log.verify()


@pytest.mark.parametrize("extra", [{"counts": {1: "a", 2: "b"}}, {"items": (1, 2)}, {"value": 1.1}, {"key": {None: 1}}])
def test_append_still_accepts_records_that_read_back_as_written(tmp_path: Path, extra: dict[str, object]) -> None:
    log = _log(tmp_path)
    log.append({**CORE, **extra})
    log.append(CORE)
    log.verify()
