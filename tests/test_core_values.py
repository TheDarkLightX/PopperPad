"""Freezing, encoding and hashing walk a value once; the results and errors are fixed here."""

from __future__ import annotations

import json
from collections.abc import Iterator, Mapping
from pathlib import Path

import pytest

from popperpad.core.codec import canonical_json_bytes
from popperpad.core.commit import CommitBundle, plan_commit
from popperpad.core.result import Reject
from popperpad.core.values import (
    MAX_NESTING,
    ClosedStrEnum,
    FrozenDict,
    NestedTooDeeply,
    freeze_json,
    is_deeply_immutable,
    plain_json,
    thaw_json,
)
from popperpad.pad import PopperPad, ValidationError


class _RepeatedKey(Mapping[str, int]):
    """A mapping whose items name one key twice."""

    def items(self) -> tuple[tuple[str, int], ...]:  # type: ignore[override]
        return (("k", 1), ("j", 2), ("k", 3))

    def __getitem__(self, key: str) -> int:
        return 1

    def __iter__(self) -> Iterator[str]:
        return iter(("k", "j"))

    def __len__(self) -> int:
        return 2


class _Whole(int):
    pass


class _Fraction(ClosedStrEnum):
    """An alternative that claims a value which cannot be committed."""

    _symbols = (("HALF", "half"),)

    @property
    def value(self) -> str:
        return 0.5  # type: ignore[return-value]


VALUES = [
    None,
    True,
    -(10**30),
    "é\n",
    [],
    {},
    [1, [2, (3, {"b": [4], "a": None})]],
    {"z": {"y": {"x": [True, False]}}, "a": ({}, [])},
    FrozenDict({"b": (1, FrozenDict({"d": 2, "c": 3})), "a": 1}),
]


@pytest.mark.parametrize("value", VALUES)
def test_freeze_plain_and_encode_agree(value: object) -> None:
    frozen = freeze_json(value)
    assert plain_json(value) == thaw_json(frozen) == plain_json(frozen)
    expected = json.dumps(plain_json(value), sort_keys=True, separators=(",", ":"), ensure_ascii=False) + "\n"
    assert canonical_json_bytes(value) == canonical_json_bytes(frozen) == expected.encode("utf-8")


def test_frozen_objects_sort_their_keys_at_every_level() -> None:
    frozen = freeze_json({"b": {"d": 1, "c": 2}, "a": [{"f": 1, "e": 2}]})
    assert isinstance(frozen, FrozenDict)
    assert frozen.items_tuple() == (
        ("a", (FrozenDict({"e": 2, "f": 1}),)),
        ("b", FrozenDict({"c": 2, "d": 1})),
    )
    assert frozen == FrozenDict(frozen)


@pytest.mark.parametrize(
    ("value", "error", "text"),
    [
        ({"a": [0, {"b.c": [[1.5]]}]}, TypeError, "floating-point value at $.a[1].b.c[0][0]; encode exact"),
        ([[], {"x": float("nan")}], ValueError, "non-finite number at $[1].x"),
        ({"a": {"b": {3: 1}}}, TypeError, "non-string object key at $.a.b"),
        ([1, {"set": {1}}], TypeError, "unsupported JSON value at $[1].set: set"),
        (_RepeatedKey(), ValueError, "duplicate FrozenDict key: k"),
        ({"n": _RepeatedKey()}, ValueError, "duplicate FrozenDict key: k"),
        ([1.5, float("inf")], TypeError, "floating-point value at $[0]"),
        ([_Whole(3)], TypeError, "unsupported JSON value at $[0]: _Whole"),
        ({"a": _Fraction.HALF}, TypeError, "floating-point value at $.a"),
    ],
)
def test_the_first_bad_value_is_named_by_its_place(value: object, error: type[Exception], text: str) -> None:
    messages = set()
    for walk in (freeze_json, plain_json, canonical_json_bytes):
        with pytest.raises(error) as caught:
            walk(value)
        messages.add(str(caught.value))
    assert len(messages) == 1
    assert text in messages.pop()


def test_freeze_reports_places_under_the_callers_path() -> None:
    with pytest.raises(TypeError, match=r"unsupported JSON value at request\.body\[2\]: bytes"):
        freeze_json([0, 1, b""], path="request.body")


def _nested(levels: int, *, key: str | None) -> object:
    value: object = 1
    for _ in range(levels):
        value = [value] if key is None else {key: value}
    return value


def _with_stack_in_use(frames: int, call: object) -> object:
    return call() if frames == 0 else _with_stack_in_use(frames - 1, call)  # type: ignore[operator]


@pytest.mark.parametrize("key", [None, "k"])
@pytest.mark.parametrize("walk", [freeze_json, plain_json, canonical_json_bytes])
def test_nesting_is_limited_by_a_fixed_number_of_levels(walk: object, key: str | None) -> None:
    walk(_nested(MAX_NESTING, key=key))  # type: ignore[operator]
    assert MAX_NESTING == 128, "every implementation refuses the same values"
    for levels in (MAX_NESTING + 1, 400, 700):
        with pytest.raises(NestedTooDeeply, match="object is nested too deeply"):
            walk(_nested(levels, key=key))  # type: ignore[operator]


@pytest.mark.parametrize("frames", [0, 300])
@pytest.mark.parametrize("key", [None, "k"])
def test_every_accepted_depth_can_be_compared_copied_and_checked(key: str | None, frames: int) -> None:
    def use() -> None:
        value = _nested(MAX_NESTING, key=key)
        frozen = freeze_json(value)
        assert frozen == freeze_json(thaw_json(frozen))
        assert thaw_json(frozen) == value
        assert is_deeply_immutable(frozen)
        hash(frozen)
        repr(frozen)

    _with_stack_in_use(frames, use)


@pytest.mark.parametrize("frames", [0, 300])
@pytest.mark.parametrize("levels", [1, MAX_NESTING - 4, MAX_NESTING - 3, MAX_NESTING - 2, MAX_NESTING, 326, 700])
def test_a_commit_is_refused_or_can_be_read_back_at_every_depth(tmp_path: Path, levels: int, frames: int) -> None:
    value = _nested(levels - 1, key="k")
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()

    def plan(**parts: object) -> object:
        return _with_stack_in_use(
            frames, lambda: plan_commit(expected_head="", created_at="2026-01-01T00:00:00Z", **parts)  # type: ignore[arg-type]
        )

    # An outbox payload is stored three levels deep in the record, an object is stored on its own.
    for parts, deepest in (
        ({"objects": ({"schema": "popperpad/context/v1", "context_key": "c", "x": value},)}, MAX_NESTING),
        ({"outbox": (("note", {"x": value}),)}, MAX_NESTING - 3),
    ):
        before = pad.log.head()
        planned = plan(**parts)
        if levels <= deepest:
            assert isinstance(planned, CommitBundle)
            stored = pad.commit_values(**parts)  # type: ignore[arg-type]
            assert all(pad.get_object(ref)["x"] == value for ref in stored.object_refs)
        else:
            assert isinstance(planned, Reject)
            assert planned.code == "INVALID_OBJECT"
            assert planned.details["reason"] == "object is nested too deeply"
            with pytest.raises(ValidationError, match="object is nested too deeply"):
                pad.commit_values(**parts)  # type: ignore[arg-type]
            assert pad.log.head() == before
    assert pad.doctor(strict=False).ok
