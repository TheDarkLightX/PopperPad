"""An append may skip log bytes the same instance has verified before, and nothing else."""

from __future__ import annotations

import io
import json
from itertools import product
from pathlib import Path
from typing import Any, Callable

import pytest

from popperpad.canonical import canonical_json_bytes, stable_sha256
from popperpad.log import AppendOnlyLog
from popperpad.pad import PopperPad
from popperpad.refs import ValidationError

NOTE = {"schema": "popperpad/log_record/v1", "op": "note", "created_at": "t"}


def _line(text: str, previous: str) -> tuple[bytes, str]:
    record = {**NOTE, "text": text, "prev_record_hash": previous}
    record_hash = stable_sha256(record)
    return canonical_json_bytes({**record, "record_hash": record_hash}), record_hash


A1, A1_HASH = _line("a", "")
A2, _ = _line("a", A1_HASH)
B1, _ = _line("b", "")
LINES = {
    "first": A1,
    "second": A2,
    "other first": B1,
    "changed first": A1.replace(b'"text":"a"', b'"text":"z"'),
    "first with crlf": A1[:-1] + b"\r\n",
    "blank": b"\n",
    "not json": b"{\n",
    "not an object": b"[]\n",
    "not utf-8": b"\xff\n",
}


def _outcome(call: Callable[[], object]) -> tuple[object, ...]:
    try:
        call()
    except Exception as exc:
        return type(exc), str(exc), exc.args
    return ()


class _Accepted(Exception):
    """Raised in place of the write that follows a successful check."""


class _LogInMemory:
    """Stands in for the log's path, so that thousands of logs can be checked without a disk."""

    def __init__(self, data: bytes) -> None:
        self.read_bytes = lambda: data

    def exists(self) -> bool:
        return True

    @property
    def name(self) -> str:
        raise _Accepted  # only the write asks for the name


def _check(log: AppendOnlyLog, data: bytes) -> tuple[object, ...]:
    """What the next append finds when the log holds ``data``."""

    log.path = _LogInMemory(data)  # type: ignore[assignment]
    found = _outcome(lambda: log._append_line_atomically_unlocked(NOTE))
    return () if found[0] is _Accepted else found


def _verify_everything(data: bytes) -> None:
    """The check without any memory: every line of the log, every time."""

    lines = [line.strip() for line in io.StringIO(data.decode("utf-8"), newline=None) if line.strip()]
    AppendOnlyLog._verify_records(_record(number, line) for number, line in enumerate(lines, start=1))


def _record(number: int, line: str) -> dict[str, Any]:
    try:
        record = json.loads(line)
    except ValueError as exc:
        raise ValidationError(f"log corruption: line {number} is not JSON: {exc}") from None
    if not isinstance(record, dict):
        raise ValidationError(f"log corruption: line {number} is not an object")
    return record


def _logs(lines: int) -> list[bytes]:
    return [b"".join(LINES[name] for name in names) for n in range(lines + 1) for names in product(LINES, repeat=n)]


def _log(tmp_path: Path, *cores: dict[str, Any]) -> AppendOnlyLog:
    log = AppendOnlyLog(path=tmp_path / "log.jsonl")
    log.init()
    for core in cores:
        log.append(core)
    return log


def test_every_small_log_after_every_verified_log_matches_a_full_check(tmp_path: Path) -> None:
    found = [(data, _outcome(lambda: _verify_everything(data))) for data in _logs(3)]
    verified = [data for data in _logs(2) if _outcome(lambda: _verify_everything(data)) == ()]
    assert len(verified) > 5
    for first in verified:
        for data, expected in found:
            log = AppendOnlyLog(path=tmp_path / "log.jsonl")
            assert _check(log, first) == ()
            assert _check(log, data) == expected, (first, data)


def test_a_lone_carriage_return_ends_a_line(tmp_path: Path) -> None:
    assert _check(_log(tmp_path), A1[:-1] + b"\r" + A2) == ()


def test_line_numbers_count_records_verified_two_checks_ago(tmp_path: Path) -> None:
    log = _log(tmp_path)
    assert _check(log, A1 + A2) == _check(log, A1 + A2) == ()
    kind, text, _ = _check(log, A1 + A2 + b'{"schema":"x"}\n')
    assert (kind, text) == (ValidationError, "log corruption: bad schema at line 3")


def test_changed_record_of_equal_length_blocks_the_next_append(tmp_path: Path) -> None:
    log = _log(tmp_path, NOTE, NOTE, NOTE)
    data = log.path.read_bytes()
    log.path.write_bytes(data.replace(b'"op":"note"', b'"op":"nope"', 1))
    assert log.path.stat().st_size == len(data)
    with pytest.raises(ValueError, match="record_hash mismatch at line 1"):
        log.append(NOTE)


def test_changed_record_is_found_when_another_writer_added_a_good_one(tmp_path: Path) -> None:
    log = _log(tmp_path, NOTE, NOTE)
    data = log.path.read_bytes().replace(b'"op":"note"', b'"op":"nope"', 1)
    log.path.write_bytes(data + _line("next", log.head())[0])
    with pytest.raises(ValueError, match="record_hash mismatch at line 1"):
        log.append(NOTE)


def test_errors_after_verified_bytes_name_the_place_in_the_whole_log(tmp_path: Path) -> None:
    log = _log(tmp_path, NOTE, NOTE)
    data = log.path.read_bytes()
    good = _line("good", log.head())[0]
    log.path.write_bytes(data + LINES["changed first"] + good)
    with pytest.raises(ValueError, match="prev_record_hash mismatch at line 3"):
        log.append(NOTE)
    log.path.write_bytes(data + b"\xff\n" + good)
    with pytest.raises(UnicodeDecodeError) as caught:
        log.append(NOTE)
    assert caught.value.start == len(data)
    assert caught.value.object == data + b"\xff\n" + good


def test_log_replaced_by_another_valid_log_is_accepted(tmp_path: Path) -> None:
    log = _log(tmp_path, NOTE, NOTE, NOTE)
    older = b"".join(log.path.read_bytes().splitlines(keepends=True)[:1])
    for replacement in (older, B1):
        log.path.write_bytes(replacement)
        log.append(NOTE)
        log.verify()
        assert log.stats()["event_count"] == 2


def test_verify_checks_every_record_even_after_an_append(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    log = _log(tmp_path, NOTE, NOTE)
    parsed: list[str] = []
    parse = json.loads
    with monkeypatch.context() as patch:
        patch.setattr("popperpad.log.json.loads", lambda line: parsed.append(line) or parse(line))
        log.verify()
    assert len(parsed) == 2
    log.path.write_bytes(log.path.read_bytes().replace(b'"op":"note"', b'"op":"nope"', 1))
    with pytest.raises(ValueError, match="record_hash mismatch at line 1"):
        log.verify()


def test_memory_belongs_to_the_bytes_and_not_to_the_path(tmp_path: Path) -> None:
    class BareLog(AppendOnlyLog):
        def __init__(self, path: Path) -> None:  # does not call the base class
            self.path = path
            self.lock_path = path.with_suffix(".lock")

    log = BareLog(tmp_path / "one.jsonl")
    log.append(NOTE)
    log.append(NOTE)
    log.path = tmp_path / "two.jsonl"
    log.path.write_bytes(LINES["changed first"])
    with pytest.raises(ValueError, match="record_hash mismatch at line 1"):
        log.append(NOTE)


def test_later_appends_check_only_records_added_since(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    checked: list[int] = []
    full = AppendOnlyLog._verify_records

    def counting(records: Any, **start: Any) -> tuple[int, str]:
        owned = list(records)
        checked.append(len(owned))
        return full(iter(owned), **start)

    monkeypatch.setattr(AppendOnlyLog, "_verify_records", staticmethod(counting))
    for number in range(5):
        pad.put_blob(b"%d" % number)
    PopperPad(root=pad.root).put_blob(b"another process")
    pad.put_blob(b"last")
    assert checked == [0, 1, 1, 1, 1, 5, 2]


@pytest.mark.parametrize("line, what", [
    (b"5\n", "is not an object"), (b"null\n", "is not an object"), (b'{"a":\n', "is not JSON"),
    (b"[" * 100_000 + b"\n", "is not JSON"),
])
def test_a_damaged_line_is_named_by_every_reader(tmp_path: Path, line: bytes, what: str) -> None:
    log = _log(tmp_path, NOTE)
    log.path.write_bytes(log.path.read_bytes() + b"\n" + line)
    for read in (log.verify, log.head, lambda: list(log.iter_records()), lambda: log.append(NOTE)):
        with pytest.raises(ValidationError, match=f"^log corruption: (line 2|the last line) {what}"):
            read()
