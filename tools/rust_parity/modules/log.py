"""The hash-chained log: which lines it has, what they must hold, and what an append may add."""

from __future__ import annotations

import json
import random
from collections.abc import Callable, Iterator
from itertools import pairwise
from typing import Any

import session

from modules.commit import (
    A_REF,
    HEADER,
    ONE_EACH,
    TEXT,
    changed_bundle,
    legacy_record,
    planned_record,
    random_bundle_change,
    random_fields,
    random_json,
    shown_bundle,
)
from modules.outbox import damaged_text, is_exempt, random_session
from popperpad.canonical import canonical_json_bytes, stable_sha256
from popperpad.log import AppendOnlyLog
from popperpad.refs import is_ref


def _until_error(records: Callable[[AppendOnlyLog], Iterator[Any]]) -> Callable[[str], dict[str, Any]]:
    """The records before the first problem, and the problem."""

    def read(text: str) -> dict[str, Any]:
        found: list[Any] = []
        try:
            for record in records(session.log_on_disk(text.encode())):
                found.append(record)
        except Exception as error:
            return {"records": found, "error": session.failure(error)}
        return {"records": found, "error": None}

    return read


def _joined(parts: list[list[Any]]) -> bytes:
    """``[[hexadecimal text, times], ...]``, so that long logs stay short here."""
    return b"".join(bytes.fromhex(data) * times for data, times in parts)


CALLS = {
    "raw_records": _until_error(AppendOnlyLog.iter_raw_records),
    "records": _until_error(AppendOnlyLog.iter_records),
    "verify": lambda text: session.log_on_disk(text.encode()).verify(),
    "stats": lambda text: session.log_on_disk(text.encode()).stats(),
    "head": lambda parts: session.log_on_disk(_joined(parts)).head(),
    "append_to": lambda parts, core: session.log_on_disk(_joined(parts)).append(core).record_hash,
    "append_prepared": lambda parts, fields, changes, head: (
        session.log_on_disk(_joined(parts)).append_prepared(changed_bundle(fields, changes), expected_head=head).record_hash
    ),
    "session": session.run,
}


NOTE = {"schema": "popperpad/log_record/v1", "op": "note", "created_at": "t"}
# All that ``str.strip`` removes. JSON itself allows only the first four around a value.
SPACES = "\t\n\r \x0b\x0c\x1c\x1d\x1e\x1f\x85\xa0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000"


def _sealed(core: dict[str, Any], previous: str) -> dict[str, Any]:
    """A record of the first format with its own hash."""
    record = {**core, "prev_record_hash": previous}
    return {**record, "record_hash": stable_sha256(record)}


def _text(*records: Any) -> str:
    return "".join(json.dumps(record, ensure_ascii=False) + "\n" for record in records)


def _in_parts(*parts: str | bytes | tuple[str, int]) -> list[list[Any]]:
    pairs = [part if isinstance(part, tuple) else (part, 1) for part in parts]
    return [[(data if isinstance(data, bytes) else data.encode()).hex(), times] for data, times in pairs]


def _text_cases() -> Iterator[list[Any]]:
    """What counts as a line, and what a line may hold."""
    for text in (
        "",
        "\n",
        "1",
        "1\n2",
        "1\r2\r\n3\n\r4",
        "\n\r\n 1\n",
        "1\n\n{\n2",
        " 1",
        "\ufeff1",
        '{"a":\r1}',
        '{"a": x}',
        "\u200b1",
        '["\u0085\u2028\u2029\x7f"]\n2',
        '"\x0b"',
    ):
        yield ["log.raw_records", text]
    yield ["log.raw_records", "".join(f"{space}[]{space}\n" for space in SPACES)]
    for text in ("1\n", "null\n", "[]\n", '"x"', "1.5", "true", "{}\n[]\n", "{\n", '{"schema":[]}', '{"a":1}\nx'):
        for call in ("records", "stats", "verify"):
            yield [f"log.{call}", text]
    for value in (None, True, 1, 1.5, "x", A_REF, ["it's"], {"a": None}):
        yield ["log.stats", _text({"record_hash": A_REF}, {"record_hash": value})]


def _logical_cases() -> Iterator[list[Any]]:
    """Commits as the index and the doctor see them. Nobody has checked these records."""
    good: dict[str, Any] = {
        "schema": "popperpad/log_record/v2", "op": "commit_bundle", "created_at": "t", "record_hash": "h", "receipt": {"policy_version": "p"},
        "objects": [{"ref": "r", "schema": "s"}], "blobs": [{"ref": "r", "media_type": "m"}],
    }  # fmt: skip
    records: list[Any] = [good, NOTE]
    for name, values in (
        ("schema", (None, NOTE["schema"])),
        ("op", (None, "x")),
        ("created_at", (None, 1.5)),
        ("record_hash", (None, [])),
        ("receipt", (None, {}, [], {"policy_version": 1})),
        ("objects", (None, False, 0, 0.0, "", "xy", {}, {"a": 1}, [], [1, None, {}], True, 1, 1.5)),
        ("blobs", (None, "xy", {"a": 1}, [1, {}], True, 1, 1.5)),
    ):
        records += [{key: value for key, value in good.items() if key != name}, *({**good, name: value} for value in values)]
    for name, kind in (("objects", "schema"), ("blobs", "media_type")):
        records += [{**good, name: [{**good[name][0], key: value}]} for key in ("ref", kind) for value in (None, True, [1, "x"])]
    for policy in ("popperpad-import-policy/v1", "popperpad-import-policy/v2/trusted-receipt/a"):
        records.append({**good, "receipt": {"policy_version": policy}})
    for record in records:
        yield ["log.records", _text(record)]
    yield ["log.records", _text(NOTE, good, 1, good)]


def _verify_cases() -> Iterator[list[Any]]:
    first = _sealed({**NOTE, "text": "\u2028\x85", "weight": 0.5}, "")
    second = _sealed(NOTE, first["record_hash"])
    commit = planned_record({**ONE_EACH, "expected_head": first["record_hash"]})
    last = _sealed(NOTE, commit["record_hash"])
    old = legacy_record({**HEADER, "expected_head": first["record_hash"]})
    # A first record may leave out that there is none before it.
    bare = {**NOTE, "record_hash": stable_sha256(NOTE)}
    for records in (
        [first],
        [bare],
        [bare, bare],
        [first, second],
        [first, commit, last],
        [first, old],
        [second],
        [first, first],
        [second, first],
        [first, last],
        [commit],
    ):
        yield ["log.verify", _text(*records)]
    yield ["log.verify", "\r\n \n" + _text(first).replace("\n", "\r\n\n") + _text(second, second)]
    for name in ("schema", "record_hash", "prev_record_hash", "op", "extra"):
        for value in (..., None, 1, "", "x", [], {}, A_REF, A_REF + "\n", A_REF.upper()):
            damaged = {key: value for key, value in {**second, name: value}.items() if value is not ...}
            yield ["log.verify", _text(first, damaged)]
    # The checks of one record in their order: the first of two that fail answers.
    for changes in pairwise((("schema", "x"), ("record_hash", "x"), ("prev_record_hash", "x"), ("op", "x"))):
        yield ["log.verify", _text(first, {**second, **dict(changes)})]
    for name, value in (("created_at", "it's"), ("record_hash", A_REF), ("receipt", None), ("prev_record_hash", A_REF)):
        yield ["log.verify", _text(first, {**commit, name: value})]


def _head_cases() -> Iterator[list[Any]]:
    """The head comes from the end of the file, which is read in blocks of 4096, 8192 and more bytes."""
    record = canonical_json_bytes({"record_hash": A_REF})
    for data in (
        b"",
        b"\n",
        b" \x0b\x0c\t\r\n",
        record,
        record[:-1],
        record + b" \r\n\n",
        b"x\n" + record,
        b"x\r" + record,
        record + b"x",
        record + b"\x1c\n",
        b"\xff\n" + record,
        b'{"a": "\xff"}\n',
    ):
        yield ["log.head", _in_parts(data)]
    for value in (None, 1, "", "x", [], A_REF + "\n"):
        yield ["log.head", _in_parts(json.dumps({"record_hash": value}))]
    for text in ("{}", "1", "[]", '"x"', "null"):
        yield ["log.head", _in_parts(text)]
    rest = len(b'{"a":""}\n')
    for size in (4_094, 4_095, 4_096, 4_097, 8_191, 8_192, 8_193, 16_384, 16_385, 50_000):
        # The line that is last has this size, or is followed by as many blank bytes.
        yield ["log.head", _in_parts("x\n", '{"a":"', ("y", size - rest), '"}\n')]
        yield ["log.head", _in_parts("x\n", record, (" ", size))]
        yield ["log.head", _in_parts(record, ("\n", size))]
    yield ["log.head", _in_parts((" ", 5_000))]


def _append_cases() -> Iterator[list[Any]]:
    first = _sealed(NOTE, "")
    log = _text(first)
    for core in (
        NOTE,
        {**NOTE, "text": TEXT, "weight": 0.5, "n": 2**70},
        {**NOTE, "prev_record_hash": "x"},
        {**NOTE, "record_hash": "x"},
        {**NOTE, "record_hash": None},
        {},
    ):
        yield ["log.append_to", [], core]
    wrong = (("schema", "x"), ("op", ""), ("created_at", ""), ("record_hash", "x"))
    for name in ("schema", "op", "created_at"):
        yield ["log.append_to", [], {key: value for key, value in NOTE.items() if key != name}]
        for value in (None, 1, "", [], "popperpad/log_record/v2"):
            yield ["log.append_to", [], {**NOTE, name: value}]
    for changes in pairwise(wrong):
        yield ["log.append_to", [], {**NOTE, **dict(changes)}]
    for data in (
        log, log[:-1], log + log[:-1], log + " \r\n", log + " \r", log + "\u00a0\n", "\u00a0" + log, log.replace('"t"', '"u"'), log.replace(": ", ":\r"), "x\n" + log, "1\n" + log, "{\n" + log, "\n\n" + log,
        log.encode() + b"\xff\n", b"\xff" + log.encode(), b"\n\xc3\n" + log.encode(), _text(first, _sealed({**NOTE, "text": "\u0085\u2028\u2029"}, first["record_hash"])),
    ):  # fmt: skip
        yield ["log.append_to", _in_parts(data), NOTE]
    yield ["log.append_to", _in_parts("x"), {**NOTE, "record_hash": "x"}]


def _publication_cases() -> Iterator[list[Any]]:
    first = _sealed(NOTE, "")
    log, head = _text(first), first["record_hash"]
    planned = {**ONE_EACH, "expected_head": head}
    refused = [["record_hash"], A_REF]
    # The bundle, the head it is bound to, the head of the log, and the log itself are checked in this order.
    for data, fields, changes, expected in (
        (log, planned, [], head),
        (log, planned, [refused], head),
        (log, planned, [refused], A_REF),
        (log, planned, [], A_REF),
        (b"\xff", planned, [], A_REF),
        (log + "{", planned, [], head),
        ("", planned, [], head),
        ("x\n", planned, [], head),
        (log[:-1], planned, [], head),
        (log[:-1], ONE_EACH, [], ""),
        ("x\n" + log, planned, [], head),
        (log.replace('"t"', '"u"'), planned, [], head),
        ("\n", ONE_EACH, [], ""),
        (" ", ONE_EACH, [], ""),
    ):
        yield ["log.append_prepared", _in_parts(data), fields, changes, expected]


def _session_cases() -> Iterator[list[Any]]:
    """An append checks only the bytes after those that an earlier one has checked, if these are still there."""
    note, commit, questions = (
        ["append", NOTE],
        ["commit", {"created_at": "t", "objects": ONE_EACH["objects"]}],
        [["head"], ["verify"]],
    )
    other = ["replace", "log", '"t"', '"u"']
    back = ["replace", "log", '"u"', '"t"']
    for steps in (
        [note, note, commit, note, ["reopen"], note, note],
        [note, note, note, other, note, back, note, note],
        [note, commit, note, other, commit, ["reopen"], commit, back, commit],
        [note, note, note, ["swap_lines", "log"], note, ["swap_lines", "log"], note],
        [note, note, ["replace", "log", "\n", "\n\n"], note, note, ["replace", "log", "\n", "\r\n"], note],
        [note, note, ["replace", "log", "\n", ""], note],
        [["publish"], commit, ["publish"], ["publish", A_REF], note, ["publish"]],
        [commit, ["replace", "log", '"s"', '"x"'], note, commit, ["publish"]],
        [note, note, ["replace", "log", "", "\n"], note, ["replace", "log", "", "x\n"], note],
        [note, note, ["add_bytes", "log", b"\xff\n".hex()], note],
        [note, note, ["add_bytes", "log", (b"\xff\n" + _text({"record_hash": A_REF}).encode()).hex()], note, ["reopen"], note],
    ):
        yield ["log.session", [call for step in steps for call in (step, *questions)]]


def cases() -> Iterator[list[Any]]:
    yield from _text_cases()
    yield from _logical_cases()
    yield from _verify_cases()
    yield from _head_cases()
    yield from _append_cases()
    yield from _publication_cases()
    yield from _session_cases()


def _random_records(rng: random.Random) -> list[Any]:
    """A sound log, sometimes with a record that is damaged but has its right hash."""
    records: list[Any] = []
    for _ in range(rng.randrange(4)):
        head = records[-1]["record_hash"] if records else ""
        kind = rng.random()
        if kind < 0.5:
            records.append(_sealed({**NOTE, **({"text": random_json(rng)} if rng.random() < 0.5 else {})}, head))
        else:
            fields = {**random_fields(rng, valid=True), "expected_head": head}
            records.append(planned_record(fields) if kind < 0.9 else legacy_record(fields))
    if records and rng.random() < 0.2:
        record = rng.choice(records)
        record[rng.choice(list(record))] = random_json(rng)
    return records


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.1:
        return ["log.session", random_session(rng)]
    records = _random_records(rng)
    is_ascii, end = rng.random() < 0.5, rng.choice(("\n", "\n", "\r\n", "\n \n"))
    text = "".join(json.dumps(record, ensure_ascii=is_ascii) + end for record in records)
    if rng.random() < 0.4:
        text = damaged_text(rng, text)
    if is_exempt(text):
        return random_call(rng)
    if kind < 0.7:
        return [f"log.{rng.choice(('raw_records', 'records', 'verify', 'verify', 'stats'))}", text]
    data = bytearray(text.encode())
    if data and rng.random() < 0.05:
        data[rng.randrange(len(data))] = 0xFF
    parts = (
        _in_parts(bytes(data), (rng.choice(("\n", " ", "\n \n")), rng.choice((0, 0, 1, 4_096, 9_000))))
        if rng.random() < 0.2
        else _in_parts(bytes(data))
    )
    if kind < 0.8:
        return ["log.head", parts]
    if kind < 0.9:
        head = records[-1].get("record_hash") if records else ""
        fields = {**random_fields(rng, valid=True), "expected_head": head if is_ref(head) and rng.random() < 0.9 else ""}
        changes = [random_bundle_change(rng, shown_bundle(fields, []))] if rng.random() < 0.2 else []
        return ["log.append_prepared", parts, fields, changes, fields["expected_head"] if rng.random() < 0.95 else A_REF]
    core = {**NOTE, "text": random_json(rng)}
    if rng.random() < 0.15:
        core[rng.choice((*NOTE, "record_hash"))] = random_json(rng)
    return ["log.append_to", parts, core]
