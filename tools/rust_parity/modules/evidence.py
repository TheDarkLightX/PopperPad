"""The verdict over a hypothesis's recipes, and the objects that record one run of a recipe."""

from __future__ import annotations

import random
from collections.abc import Iterator
from itertools import product
from typing import Any

from changes import Change, changed, pairs, singles
from plain import plain
from popperpad.core import check
from popperpad.core import evidence as reference
from popperpad.core.values import freeze_json


def _output(fields: dict[str, Any]) -> reference.CapturedOutput:
    return reference.CapturedOutput(**fields)


def _plan(fields: dict[str, Any]) -> Any:
    execution = reference.CheckExecution(**{
        **fields,
        "intent": check.RunIntent(fields["intent"]),
        "status": reference.ExecutionStatus(fields["status"]),
        "outputs": tuple(_output(output) for output in fields["outputs"]),
        "toolchain": freeze_json(fields["toolchain"]),
        "argv": tuple(fields["argv"]),
    })
    return plain(reference.plan_check_objects(execution))


CALLS = {
    "recipe_applies": lambda verdict, intent: check.recipe_applies(verdict, check.RunIntent(intent)),
    "decide_check_summary": lambda intent, categories: check.decide_check_summary(
        check.CheckSummary(check.RunIntent(intent), tuple(categories))
    ).value,
    "captured_output": lambda fields: plain(_output(fields).as_json()),
    "object_ref": lambda value: reference.object_ref(value),
    "plan_check_objects": _plan,
}

INTENTS = ("prove", "refute")
STATUSES = ("PASS", "FAIL", "SKIP", "TIMEOUT", "ERROR")
CATEGORIES = ("pass", "fail", "inconclusive")


def _ref(digit: str) -> str:
    return "sha256:" + digit * 64


NOT_REFS = ("", "x", _ref("a")[:-1], _ref("a") + "0", _ref("A"), _ref("a") + "\n", "sha512:" + "a" * 64)
OUTPUT = {"name": "é", "ref": _ref("d"), "byte_size": 2**64 - 1, "truncated": True, "path": "d/w.txt", "media_type": "text/plain"}
SECOND = {"name": "n", "ref": _ref("e"), "byte_size": 0, "truncated": False, "path": "p", "media_type": "m"}
RUN = {
    "intent": "refute", "recipe_ref": _ref("a"), "hypothesis_ref": _ref("b"), "context_ref": _ref("c"), "created_at": "2026-01-01T00:00:00Z",
    "status": "PASS", "reason": "pass", "exit_code": 0, "stdout_ref": _ref("1"), "stderr_ref": _ref("2"), "outputs": [OUTPUT, SECOND],
    "toolchain": {"z": [1, {"y": None, "b": True}], "a": "\n"}, "duration_ms": 12, "argv": ["é", ""], "stdout_truncated": True,
    "stderr_truncated": False,
}
# One change for every error and rejection.
REFUSED: tuple[Change, ...] = (
    ("toolchain.z.0", 1.5), ("toolchain.a", float("inf")), ("recipe_ref", ""), ("hypothesis_ref", ""), ("created_at", ""), ("reason", ""),
    ("outputs.0.name", ""), ("outputs.0.ref", ""), ("outputs.0.path", ""), ("outputs.1.media_type", ""), ("recipe_ref", "r"),
    ("hypothesis_ref", "h"), ("context_ref", ""), ("stdout_ref", "o"), ("stderr_ref", "e"), ("outputs.0.ref", "0"), ("outputs.1.ref", "1"),
)
OTHERS: tuple[Change, ...] = (
    *((field, value) for field in ("recipe_ref", "hypothesis_ref", "context_ref", "stdout_ref", "stderr_ref", "outputs.1.ref") for value in NOT_REFS),
    ("toolchain", {}), ("exit_code", None), ("exit_code", -9), ("exit_code", 2**32 - 1), ("duration_ms", 0), ("duration_ms", 2**64 - 1),
    ("argv", []), ("stdout_truncated", False), ("stderr_truncated", True), ("reason", "\"\\\u2028"), ("intent", "prove"),
)


def _nested(levels: int) -> Any:
    value: Any = None
    for _ in range(levels):
        value = [value]
    return value


def cases() -> Iterator[list[Any]]:
    for verdict, intent in product(("support", "refute", "", "Support"), INTENTS):
        yield ["evidence.recipe_applies", verdict, intent]
    for size in range(4):
        for categories in product(CATEGORIES, repeat=size):
            for intent in INTENTS:
                yield ["evidence.decide_check_summary", intent, list(categories)]
    for output in (OUTPUT, SECOND, *singles(OUTPUT, [(field, "") for field in ("name", "ref", "path", "media_type")])):
        yield ["evidence.captured_output", output]
    for value in ({}, {"b": [1, "é"], "a": None}, [], "x", 1.5, {"a": [0, 0.0]}):
        yield ["evidence.object_ref", value]
    for intent, status, outputs, context in product(INTENTS, STATUSES, ([], [OUTPUT], [SECOND, OUTPUT]), (None, _ref("c"))):
        yield ["evidence.plan_check_objects", {**RUN, "intent": intent, "status": status, "outputs": outputs, "context_ref": context}]
    for stdout, stderr in product(("", _ref("1")), repeat=2):
        yield ["evidence.plan_check_objects", {**RUN, "status": "FAIL", "outputs": [], "stdout_ref": stdout, "stderr_ref": stderr}]
    for levels in range(124, 131):
        yield ["evidence.plan_check_objects", {**RUN, "toolchain": {"a": _nested(levels - 1)}}]
        yield ["evidence.object_ref", _nested(levels)]
    for run in (*singles(RUN, (*REFUSED, *OTHERS)), *pairs(RUN, REFUSED)):
        yield ["evidence.plan_check_objects", run]


def _random_ref(rng: random.Random) -> str:
    return "sha256:" + "".join(rng.choices("0123456789abcdef", k=2)) * 32


def _random_json(rng: random.Random, depth: int = 0) -> Any:
    if depth == 0 and rng.random() < 0.01:  # near the deepest that is allowed
        value = _random_json(rng, 1)
        for _ in range(rng.randrange(120, 130)):
            value = {"a": value}
        return value
    if depth < 3 and rng.random() < 0.5:
        return {rng.choice("abcé~"): _random_json(rng, depth + 1) for _ in range(rng.randrange(4))}
    if depth < 3 and rng.random() < 0.3:
        return [_random_json(rng, depth + 1) for _ in range(rng.randrange(4))]
    return rng.choice((None, True, False, 0, 1, -(2**70), "", "é", "\x00\x7f", 1.5 if rng.random() < 0.05 else 5))


def _random_output(rng: random.Random) -> dict[str, Any]:
    return {
        "name": rng.choice(("a", "é", "a b")), "ref": _random_ref(rng), "byte_size": rng.randrange(2 ** rng.randrange(1, 65)),
        "truncated": rng.random() < 0.5, "path": rng.choice(("a", "b/c")), "media_type": rng.choice(("m", "text/plain")),
    }


def random_call(rng: random.Random) -> list[Any]:
    if rng.random() < 0.05:
        return ["evidence.decide_check_summary", rng.choice(INTENTS), rng.choices(CATEGORIES, k=rng.randrange(6))]
    if rng.random() < 0.05:
        return ["evidence.object_ref", _random_json(rng)]
    run = {
        "intent": rng.choice(INTENTS), "recipe_ref": _random_ref(rng), "hypothesis_ref": _random_ref(rng),
        "context_ref": rng.choice((None, _random_ref(rng))), "created_at": rng.choice(("t", "2026-01-01T00:00:00Z")),
        "status": rng.choice(("PASS", *STATUSES)), "reason": rng.choice(("pass", "exit_code 1 != 0", "é\n")),
        "exit_code": rng.choice((None, 0, 1, -9, rng.randrange(-(2**31), 2**32))), "stdout_ref": rng.choice(("", _random_ref(rng))),
        "stderr_ref": rng.choice(("", _random_ref(rng))), "outputs": [_random_output(rng) for _ in range(rng.randrange(4))],
        "toolchain": {rng.choice("abc"): _random_json(rng) for _ in range(rng.randrange(3))}, "duration_ms": rng.randrange(2 ** rng.randrange(1, 65)),
        "argv": rng.choices(("a", "", "é"), k=rng.randrange(4)), "stdout_truncated": rng.random() < 0.5, "stderr_truncated": rng.random() < 0.5,
    }
    for _ in range(rng.choice((0, 0, 1, 2))):
        if run["outputs"] and rng.random() < 0.4:
            field = f"outputs.{rng.randrange(len(run['outputs']))}.{rng.choice(('name', 'ref', 'path', 'media_type'))}"
        else:
            field = rng.choice(("recipe_ref", "hypothesis_ref", "context_ref", "created_at", "reason", "stdout_ref", "stderr_ref"))
        run = changed(run, field, rng.choice(("", *NOT_REFS)))
    return ["evidence.plan_check_objects", run]
