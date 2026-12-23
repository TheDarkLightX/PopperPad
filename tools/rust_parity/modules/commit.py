"""Commit plans, records and bundles.

A record or a bundle is longer than what is wrong with it. So these calls plan one from a few fields, and then change
it at some places: ``[path, value]`` sets a value there, and ``[path]`` removes it.
"""

from __future__ import annotations

import random
from collections.abc import Iterator
from itertools import pairwise
from typing import Any

from session import request

from popperpad.core import commit
from popperpad.core.codec import canonical_json_bytes
from popperpad.core.commit import BlobWrite, CommitBundle, ObjectWrite, OutboxEffect, ReceiptDraft
from popperpad.core.result import Reject
from popperpad.core.values import freeze_json, thaw_json


def _shown(result: Any) -> Any:
    if isinstance(result, Reject):
        return {"reject": result.code, "details": thaw_json(result.details)}
    if isinstance(result, commit.ValidatedCommitRecord):
        return {
            "expected_head": result.expected_head,
            "receipt_version": result.receipt_version,
            "record_hash": result.record_hash,
            "record": thaw_json(result.record),
        }
    return {
        "expected_head": result.expected_head,
        "commit_root": result.commit_root,
        "record_hash": result.record_hash,
        "objects": [[item.ref, item.schema, item.payload.hex()] for item in result.objects],
        "blobs": [[item.ref, item.media_type, item.payload.hex()] for item in result.blobs],
        "outbox": [[item.effect_id, item.kind, thaw_json(item.payload)] for item in result.outbox],
        "receipt": thaw_json(result.receipt.as_json()),
        "record": thaw_json(result.record),
    }


def _changed(value: Any, changes: list[list[Any]]) -> Any:
    for (*places, last), *new in changes:
        inner = value
        for place in places:
            inner = inner[place]
        if not new:
            del inner[last]
        elif isinstance(inner, list) and last == len(inner):
            inner.append(new[0])
        else:
            inner[last] = new[0]
    return value


def shown_bundle(fields: dict[str, Any], changes: list[list[Any]]) -> dict[str, Any]:
    return _changed(_shown(commit.plan_commit(**request(fields))), changes)


def planned_record(fields: dict[str, Any], changes: list[list[Any]] | None = None) -> dict[str, Any]:
    return _changed(shown_bundle(fields, [])["record"], changes or [])


def changed_bundle(fields: dict[str, Any], changes: list[list[Any]]) -> CommitBundle:
    shown = shown_bundle(fields, changes)
    return CommitBundle(
        expected_head=shown["expected_head"],
        commit_root=shown["commit_root"],
        record_hash=shown["record_hash"],
        objects=tuple(ObjectWrite(ref, schema, bytes.fromhex(data)) for ref, schema, data in shown["objects"]),
        blobs=tuple(BlobWrite(ref, media_type, bytes.fromhex(data)) for ref, media_type, data in shown["blobs"]),
        outbox=tuple(OutboxEffect(effect_id, kind, freeze_json(payload)) for effect_id, kind, payload in shown["outbox"]),
        receipt=ReceiptDraft(**shown["receipt"]),
        record=freeze_json(shown["record"]),
    )


def _plan_built(place: str, shape: list[Any]) -> Any:
    """Plan one object or one effect with a value that JSON text could not hold."""
    name, size = shape
    value: Any = 10 ** (size - 1) if name == "digits" else 0
    if name == "depth":
        for _ in range(size):
            value = [value]
    body = {"schema": "s", "x": value}
    planned = commit.plan_commit(
        expected_head="",
        created_at="t",
        objects=(body,) if place == "object" else (),
        outbox=(("notify", body),) if place == "effect" else (),
    )
    return _shown(planned) if isinstance(planned, Reject) else planned.record_hash


def _validate_record(record: Any, legacy: bool) -> Any:
    return _shown(commit.validate_commit_record(record, allow_legacy_receipt=legacy))


def _validate_size(digits: int) -> Any:
    """A record that gives its first object a size with this many digits."""
    return _validate_record(
        planned_record({**HEADER, "objects": ONE_EACH["objects"]}, [[["objects", 0, "bytes"], 10 ** (digits - 1)]]), False
    )


CALLS = {
    "scope": commit.logical_authority_scope,
    "plan": lambda fields: _shown(commit.plan_commit(**request(fields))),
    "plan_prevalidated": lambda fields: _shown(commit.plan_prevalidated_commit(**request(fields))),
    "plan_built": _plan_built,
    "validate_record": _validate_record,
    "validate_size": _validate_size,
    "validate_changed_record": lambda fields, changes, legacy: _validate_record(planned_record(fields, changes), legacy),
    "validate_changed_bundle": lambda fields, changes: _shown(commit.validate_commit_bundle(changed_bundle(fields, changes))),
    "logical_records": lambda fields, changes: [thaw_json(row) for row in changed_bundle(fields, changes).logical_records()],
}

A_REF = "sha256:" + "a" * 64
B_REF = "sha256:" + "b" * 64
HEADER = {"expected_head": "", "created_at": "t"}
ONE_EACH = {**HEADER, "objects": [{"schema": "s", "x": 1}], "blobs": [["00", "m"]], "outbox": [["k", {"v": 1}]]}
POLICIES = (
    "x",
    "",
    "popperpad-import-policy",
    "popperpad-import-policy/",
    "popperpad-import-policy/v1",
    "popperpad-import-policy/v2/trusted-receipt",
    "popperpad-import-policy/v2/trusted-receipt/",
    "popperpad-import-policy/v2/trusted-receipt/a",
)
# Fields that cannot be planned, in the order in which the planner looks at them.
UNPLANNABLE = (
    ("expected_head", "x"),
    ("created_at", ""),
    ("evidence_root", "x"),
    ("policy_version", ""),
    ("core_version", ""),
    ("objects", [1]),
    ("blobs", [["00", ""]]),
    ("outbox", [["", {}]]),
)
TEXT = 'é"\\\n\x1f\x7f\u2028\U0001f600'
OBJECTS: tuple[list[Any], ...] = (
    [],
    [None],
    [1],
    ["x"],
    [[]],
    [1.5],
    [{}],
    [{"schema": ""}],
    [{"schema": 1}],
    [{"schema": None}],
    [{"schema": "s"}],
    [{"schema": "s", "weight": 0.5}],
    [{"weight": 0.5}],
    [{"schema": "s", "a": [{"b": 0.5}]}],
    [{"schema": "s", "n": 0}],
    [{"schema": "s", "n": 2**64}, {"schema": "s", "n": -(2**200)}],
    [{"schema": "s"}, {"schema": "s"}],
    [{"schema": "s"}, {"schema": "s"}, {"schema": ""}],
    [{"schema": TEXT, TEXT: [None, True, False, TEXT], "\ue000": 1, "\U0001f600": 2, "": {}}],
)
BLOBS = (
    [["", "m"]],
    [["ff008058", "application/octet-stream"]],
    [["00", TEXT]],
    [["00", "m"], ["00", "n"]],
    [["00", "m"], ["00", ""]],
    [["01", "m"], ["00", "m"]],
    [[canonical_json_bytes({"schema": "s"}).hex(), "m"]],
)
OUTBOXES = (
    [["", {}]],
    [["k", 1]],
    [["k", []]],
    [["k", None]],
    [["k", {"weight": 0.5}]],
    [["k", [0.5]]],
    [["k", {}], ["", {}]],
    [["k", {"v": 1}], ["k", {"v": 1}]],
    [["k", {"v": 2}]],
    [[TEXT, {TEXT: [TEXT, -(2**200), {}]}]],
)


def legacy_record(fields: dict[str, Any]) -> dict[str, Any]:
    """A record of the first receipt version, which only an old log holds. No planner makes one any more."""
    planned = commit.plan_commit(**request(fields))
    assert isinstance(planned, CommitBundle)
    *_, record = commit._derive_commit_record(
        receipt_version="popperpad/receipt/v1",
        expected_head=planned.expected_head,
        created_at=planned.record["created_at"],
        object_rows=planned.record["objects"],
        blob_rows=planned.record["blobs"],
        outbox_intents=tuple((effect.kind, effect.payload) for effect in planned.outbox),
        evidence_root=planned.receipt.evidence_root,
        policy_version=planned.receipt.policy_version,
        core_version=planned.receipt.core_version,
    )
    return thaw_json(record)


def _wrong_values(path: list[Any]) -> tuple[Any, ...]:
    """For each way in which readers tell values at this place apart, a value; and near misses of a right one."""
    name = path[-1]
    if name in ("ref", "effect_id", "replay_id") or str(name).endswith(("_hash", "_root")):
        return (None, 1.5, "", "x", A_REF, A_REF + "\n", A_REF.upper())
    if name == "version":
        return (None, 1.5, "", [1], {"a": 1}, "popperpad/receipt/v1")
    if name == "bytes":
        return (None, True, -1, 0, 2**70, 1.5, "1")
    if name in ("objects", "blobs", "outbox"):
        return (None, True, 1.5, "", {}, [], [1])
    if name in ("receipt", "payload", 0):
        return (None, 1, 1.5, "", [], {}, {"a": 1})
    return (None, 1, 1.5, "", "x", [])


def _paths(value: Any, path: list[Any]) -> Iterator[list[Any]]:
    """All places in a value, and in each object one more."""
    if path:
        yield path
    if isinstance(value, dict):
        for key in (*value, "extra"):
            yield from _paths(value.get(key), [*path, key])
    elif isinstance(value, list):
        for index, item in enumerate(value):
            yield from _paths(item, [*path, index])


# A change for each check of a record, in the order in which they are made. The first of two that fail answers.
CHECKS: tuple[list[Any], ...] = (
    [["outbox", 0, "payload", "v"], 0.5],
    [["extra"], 1],
    [["schema"], "x"],
    [["created_at"], ""],
    [["prev_record_hash"], "x"],
    [["commit_root"], "x"],
    [["record_hash"], "x"],
    [["objects", 0, "extra"], 1],
    [["objects", 0, "ref"], "x"],
    [["objects", 0, "schema"], ""],
    [["objects", 0, "bytes"], -1],
    [["blobs", 0, "extra"], 1],
    [["blobs", 0, "ref"], "x"],
    [["blobs", 0, "media_type"], ""],
    [["blobs", 0, "bytes"], -1],
    [["blobs", 1], {"ref": commit.sha256_bytes(b"\0"), "media_type": "m", "bytes": 1}],  # the same reference again
    [["outbox", 0, "extra"], 1],
    [["outbox", 0, "effect_id"], "x"],
    [["outbox", 0, "kind"], ""],
    [["outbox", 0, "payload"], []],
    [["receipt", "extra"], 1],
    [["receipt", "version"], "x"],
    [["receipt", "pre_state_root"], "x"],
    [["receipt", "evidence_root"], "x"],
    [["receipt", "command_hash"], "x"],
    [["receipt", "replay_id"], "x"],
    [["receipt", "next_state_root"], "x"],
    [["receipt", "effect_plan_hash"], "x"],
    [["receipt", "policy_version"], ""],
    [["receipt", "core_version"], ""],
    [["op"], "x"],
)


def _plan_cases() -> Iterator[list[Any]]:
    full = {**ONE_EACH, "expected_head": A_REF, "evidence_root": B_REF, "policy_version": "p", "core_version": "c"}
    for policy in (*POLICIES, None, 1):
        yield ["commit.scope", policy]
    for fields in (
        HEADER,
        ONE_EACH,
        full,
        {**full, "created_at": "u"},
        {**full, "evidence_root": A_REF},
        {**full, "outbox": [["k", {"v": 2}]]},
    ):
        yield ["commit.plan", fields]
    for name in ("expected_head", "evidence_root"):
        for value in (A_REF[:-1], A_REF + "0", A_REF + "\n", A_REF.upper(), "sha256:" + "g" * 64, " "):
            yield ["commit.plan", {**HEADER, name: value}]
    for name, value in UNPLANNABLE:
        yield ["commit.plan", {**HEADER, name: value}]
    for name, value in (*UNPLANNABLE[:5], ("prevalidated", [["00", ""]]), UNPLANNABLE[6]):
        yield ["commit.plan_prevalidated", {**HEADER, name: value}]
    for pair in pairwise(UNPLANNABLE):
        yield ["commit.plan", {**HEADER, **dict(pair)}]
    for objects in OBJECTS:
        yield ["commit.plan", {**HEADER, "objects": objects}]
    for blobs in BLOBS:
        yield ["commit.plan", {**HEADER, "objects": [{"schema": "s"}], "blobs": blobs}]
        yield ["commit.plan_prevalidated", {**HEADER, "blobs": blobs}]
        yield ["commit.plan_prevalidated", {**HEADER, "prevalidated": blobs}]
        yield ["commit.plan_prevalidated", {**HEADER, "prevalidated": [["00", "s"]], "blobs": blobs, "policy_version": "p"}]
    for outbox in OUTBOXES:
        yield ["commit.plan", {**HEADER, "outbox": outbox}]
    for place in ("object", "effect"):
        for shape in (*(["depth", depth] for depth in (100, *range(122, 132), 5_000)), ["digits", 4_300], ["digits", 4_301]):
            yield ["commit.plan_built", place, shape]
    for digits in (4_300, 4_301):
        yield ["commit.validate_size", digits]


def _record_cases() -> Iterator[list[Any]]:
    for value in (None, True, 1, 1.5, "x", [], [["schema", 1]], {}):
        yield ["commit.validate_record", value, False]
    for path in _paths(planned_record(ONE_EACH), []):
        yield ["commit.validate_changed_record", ONE_EACH, [[path]] if path[-1] != "extra" else [[path, None]], False]
        for value in _wrong_values(path) if path[-1] != "extra" else ():
            yield ["commit.validate_changed_record", ONE_EACH, [[path, value]], path[-1] == "version"]
    for first, second in pairwise(CHECKS[:-1]):
        yield ["commit.validate_changed_record", ONE_EACH, [second, first], False]
    for legacy in (False, True):
        for change in ([], [CHECKS[-1]], [[["receipt", "version"], "popperpad/receipt/v1"], CHECKS[22]]):
            yield ["commit.validate_changed_record", ONE_EACH, change, legacy]
        yield ["commit.validate_record", legacy_record(ONE_EACH), legacy]
    two = {
        **HEADER,
        "objects": [{"schema": "s"}, {"schema": "t"}],
        "blobs": [["", "m"], ["00", "m"]],
        "outbox": [["k", {}], ["k", {}]],
    }
    yield ["commit.validate_changed_record", two, [], False]
    for place, name in (("objects", "bytes"), ("blobs", "bytes"), ("outbox", "effect_id")):
        yield ["commit.validate_changed_record", two, [[[place, 1, name], "x"]], False]
        yield ["commit.validate_changed_record", two, [[[place, 1]]], False]
    yield [
        "commit.validate_changed_record",
        two,
        [[["blobs", 0, "ref"], commit.sha256_bytes(canonical_json_bytes({"schema": "s"}))]],
        False,
    ]
    changed = legacy_record({**HEADER, "outbox": [["k", {"v": 1}]]})
    changed["outbox"][0]["payload"]["v"] = 2
    yield ["commit.validate_record", changed, True]


def _bundle_cases() -> Iterator[list[Any]]:
    changes: list[list[Any]] = [
        [],
        [[["record", "op"], "x"], [["objects", 0, 2], "00"]],
        [[["expected_head"], A_REF], [["objects", 0, 2], "00"]],
    ]
    changes += [[[["expected_head"], value]] for value in ("x", A_REF)]
    changes += [[[[name], value]] for name in ("commit_root", "record_hash") for value in ("", "x", A_REF)]
    changes += [
        [[[name, 0, index], value]]
        for name in ("objects", "blobs")
        for index, value in ((0, "x"), (0, A_REF), (1, ""), (1, "x"), (2, "00ff"))
    ]
    changes += [
        [[["outbox", 0, index], value]]
        for index, value in ((0, "x"), (0, A_REF), (1, ""), (1, "x"), (2, {}), (2, {"v": True}), (2, {"v": 0.5}), (2, {"v": 2}))
    ]
    changes += [[[[name, 0]]] for name in ("objects", "blobs", "outbox")]
    changes += [[[["receipt", name], value]] for name in planned_record(HEADER)["receipt"] for value in ("", "x", None)]
    changes += [[[["record"], legacy_record(ONE_EACH)]]]
    changes += [[[["record", "created_at"]]], [[["record", "created_at"], 1]], [[["record", "receipt", "x"], 0.5]]]
    # Two that fail: the parts are made in this order.
    parts = [
        [["objects", 0, 0], "x"],
        [["blobs", 0, 0], "x"],
        [["outbox", 0, 0], "x"],
        [["receipt", "version"], ""],
        [["record", "x"], 0.5],
        [["commit_root"], "x"],
        [["record_hash"], "x"],
    ]
    changes += [list(pair) for pair in pairwise(parts)]
    for change in changes:
        yield ["commit.validate_changed_bundle", ONE_EACH, change]
    for policy in POLICIES[3:6] + POLICIES[7:]:
        yield ["commit.logical_records", {**ONE_EACH, "policy_version": policy}, []]
    yield ["commit.logical_records", {**HEADER, "outbox": [["k", {}]]}, [[["record", "created_at"]]]]
    for name in ("objects", "blobs"):
        yield ["commit.logical_records", {**HEADER, name: ONE_EACH[name]}, []]
        yield ["commit.logical_records", {**HEADER, name: ONE_EACH[name]}, [[["record", "created_at"]]]]
        yield ["commit.logical_records", {**HEADER, name: ONE_EACH[name]}, [[["record", "created_at"], [None, 1]]]]


def cases() -> Iterator[list[Any]]:
    yield from _plan_cases()
    yield from _record_cases()
    yield from _bundle_cases()


WORDS = ("s", "t", "", "x", "m", "schema", "v", TEXT, "\ue000", "\U0001f600", A_REF)


def random_json(rng: random.Random, depth: int = 0) -> Any:
    """Mostly values without floats, which is what a commit may hold."""
    kind = rng.random()
    if depth == 0 and kind < 0.01:  # near the deepest that is allowed
        value = random_json(rng, 1)
        for _ in range(rng.randrange(118, 130)):
            value = [value] if rng.random() < 0.5 else {"a": value}
        return value
    if depth < 3 and kind < 0.15:
        return [random_json(rng, depth + 1) for _ in range(rng.randrange(3))]
    if depth < 3 and kind < 0.35:
        return {rng.choice(WORDS): random_json(rng, depth + 1) for _ in range(rng.randrange(3))}
    if kind < 0.37:
        return rng.choice((0.5, 1.0, -0.0, 1e300))
    return rng.choice((None, True, False, 0, 1, 2, -1, 2**64, -(2**130), rng.randrange(10**6), *WORDS))


def _has_float(value: Any) -> bool:
    if isinstance(value, dict):
        return any(map(_has_float, value.values()))
    return any(map(_has_float, value)) if isinstance(value, list) else isinstance(value, float)


def _depth(value: Any) -> int:
    values = value.values() if isinstance(value, dict) else value if isinstance(value, list) else None
    return 0 if values is None else 1 + max(map(_depth, values), default=0)


def _random_body(rng: random.Random, valid: bool) -> dict[str, Any]:
    body = {rng.choice(WORDS): random_json(rng) for _ in range(rng.randrange(3))}
    return {} if valid and (_has_float(body) or _depth(body) > 125) else body


def random_fields(rng: random.Random, *, valid: bool = False) -> dict[str, Any]:
    """Fields of a commit. If they must be valid, no two payloads are the same."""
    fields: dict[str, Any] = {"expected_head": rng.choice(("", A_REF)), "created_at": rng.choice(("t", "u", TEXT))}
    if rng.random() < 0.7:
        numbers = [index if valid else rng.randrange(8) for index in range(rng.randrange(4))]
        fields["objects"] = [
            {**_random_body(rng, valid), "schema": rng.choice(("s", "t", TEXT)), "n": number} for number in numbers
        ]
    if rng.random() < 0.6:
        numbers = [index if valid else rng.randrange(8) for index in range(rng.randrange(4))]
        fields["blobs"] = [[bytes([number, 255]).hex(), rng.choice(("m", TEXT))] for number in numbers]
    if rng.random() < 0.6:
        fields["outbox"] = [[rng.choice(("k", "l", TEXT)), _random_body(rng, valid)] for _ in range(rng.randrange(4))]
    for name, values in (
        ("evidence_root", ("", A_REF, B_REF)),
        ("policy_version", ("p", *POLICIES[3:])),
        ("core_version", ("c", TEXT)),
    ):
        if rng.random() < 0.3:
            fields[name] = rng.choice(values)
    return fields


def _random_change(rng: random.Random, value: Any) -> list[Any]:
    path = rng.choice(list(_paths(value, [])))
    if path[-1] != "extra" and rng.random() < 0.15:
        return [path]
    return [path, rng.choice(_wrong_values(path)) if rng.random() < 0.7 else random_json(rng)]


def random_bundle_change(rng: random.Random, shown: dict[str, Any]) -> list[Any]:
    """A change that keeps the type of each part, because Rust has no bundle with parts of another type."""
    if rng.random() < 0.3:
        path, *new = _random_change(rng, shown["record"])
        return [["record", *path], *new]
    if rng.random() < 0.3:
        return [["receipt", rng.choice(list(shown["receipt"]))], rng.choice((None, 1, "", "x", B_REF))]
    name = rng.choice(("expected_head", "commit_root", "record_hash", "objects", "blobs", "outbox"))
    if not isinstance(shown[name], list):
        return [[name], rng.choice(("", "x", A_REF, B_REF + "\n"))]
    if not shown[name] or rng.random() < 0.2:
        return [[name], shown[name][1:]]
    place = rng.randrange(3)
    third = _random_body(rng, False) if name == "outbox" else rng.choice(("", "00", "00ff"))
    return [[name, rng.randrange(len(shown[name])), place], rng.choice(("", "x", A_REF, TEXT)) if place < 2 else third]


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.35:
        fields = random_fields(rng)
        if rng.random() < 0.3:
            name, wrong = rng.choice(UNPLANNABLE)
            fields[name] = wrong
        if kind < 0.25:
            return ["commit.plan", fields]
        payloads = [
            [rng.randbytes(rng.randrange(3)).hex(), rng.choice(("s", "s", "s", TEXT, ""))] for _ in range(rng.randrange(3))
        ]
        fields = {name: value for name, value in fields.items() if name not in ("objects", "outbox")}
        return ["commit.plan_prevalidated", {**fields, "prevalidated": payloads}]
    fields = random_fields(rng, valid=True)
    is_changed = rng.random() < 0.5
    if kind < 0.45:
        record = legacy_record(fields)
        return ["commit.validate_record", _changed(record, [_random_change(rng, record)] * is_changed), rng.random() < 0.8]
    if kind < 0.5:
        # In their order, because the change of a payload to a list removes the places in it.
        first, second = sorted(rng.sample(range(len(CHECKS)), 2))
        return ["commit.validate_changed_record", ONE_EACH, [CHECKS[first], CHECKS[second]], False]
    if kind < 0.75:
        changes = [_random_change(rng, planned_record(fields))] * is_changed
        return ["commit.validate_changed_record", fields, changes, rng.random() < 0.5]
    changes = [random_bundle_change(rng, shown_bundle(fields, []))] * is_changed
    return [rng.choice(("commit.validate_changed_bundle", "commit.logical_records")), fields, changes]
