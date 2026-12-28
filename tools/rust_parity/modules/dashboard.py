"""The dashboard on screens of any width, plain and with colors.

The steps are those of ``modules.cli``.
"""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from modules import cli
from modules.cli import OPEN, SIGNERS
from modules.market_book import START
from modules.pad import HYPOTHESES, RECIPES, H, R, _commit, file_of, ref_of

CALLS = {"run": cli.run}
SHOW = cli._do("dashboard")


def _on(**variables: str) -> list[list[Any]]:
    return [["screen", variables], SHOW]


def _record(schema: Any, ref: Any = None) -> list[Any]:
    record = {"schema": "popperpad/log_record/v1", "op": "add_object", "created_at": "t", "obj_ref": ref or ref_of(schema), "obj_schema": schema}
    return ["append", record]


# An issue that names the pad's folder, which is another one each time, would break its lines at other places.
SOUND = [["init"], _commit(*RECIPES, *HYPOTHESES), *([["put_blob", "00", "a/b"]] * 12)]
DAMAGE = [["write", file_of(ref), "7b7d"] for ref in (*H, *R)]
NAMED = {"schema": "popperpad/domain/v1", "domain_id": "d", "name": "n"}
# Names of schemas, as anybody can write them into a log and a store.
SCHEMAS = (
    "x", "", " ", "a b", "  a  b  ", "a" * 200, "aaa " * 60, "[red]x[/]", "[/x]", ":smile:", "\x1b[2J", "a\tb\nc\r\x1c\x85d", "é", "漢字 漢字漢字漢字漢字漢字漢字漢字漢字漢字 漢字", "a漢b字" * 12, "e\u0301" * 40, "\u0301" * 5, "\u202e\u200d\ufeff\u00ad",
    "\u2764\ufe0f\u2764\ufe0f " * 20, "\ufe0fa", "\u00a0a\u00a0", "https://example.org/a?b=c", "1 2.5 True None 'x'", "\U0001f600" * 30, "\ue000", "\u2028",
)  # fmt: skip
WIDTHS = (0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15, 17, 20, 24, 30, 37, 38, 39, 40, 41, 55, 59, 60, 61, 80, 200)


def _seen(schema: str) -> list[list[Any]]:
    """An object that nothing says anything about but its schema. The doctor counts it and names an issue."""
    value = {**NAMED, "schema": schema}
    return [["store", value], _record(schema, ref_of(value))]


def cases() -> Iterator[list[Any]]:
    yield ["dashboard.run", [SHOW, *(step for width in WIDTHS for step in _on(COLUMNS=str(width)))]]
    yield ["dashboard.run", [*SOUND, *(step for width in WIDTHS for step in _on(COLUMNS=str(width)))]]
    yield ["dashboard.run", [*START, *SIGNERS, OPEN, SHOW, ["add_bytes", "pad/log.jsonl", "7b"], SHOW]]
    yield ["dashboard.run", [*SOUND, *DAMAGE, *(step for width in WIDTHS for step in _on(COLUMNS=str(width), FORCE_COLOR="1"))]]
    looks = ({}, {"NO_COLOR": "1"}, {"NO_COLOR": ""}, {"TERM": "dumb"}, {"TERM": "Unknown", "COLUMNS": "30"}, {"TERM": "dumb", "COLUMNS": "30", "LINES": "9"}, {"TERM": "xterm-256color"}, {"COLORTERM": "truecolor"}, {"COLUMNS": "-5"}, {"COLUMNS": "x"}, {"COLUMNS": ""}, {"COLUMNS": "007"})
    forced = ({}, {"FORCE_COLOR": "1"}, {"FORCE_COLOR": ""}, {"FORCE_COLOR": "0"}, {"TTY_COMPATIBLE": "1"}, {"TTY_COMPATIBLE": "0", "FORCE_COLOR": "1"}, {"TTY_COMPATIBLE": "x"})
    yield ["dashboard.run", [["init"], *(step for look in looks for force in forced for step in _on(**look, **force))]]
    for schema in SCHEMAS:
        yield ["dashboard.run", [*_seen(schema), *(step for width in (20, 33, 80) for step in _on(COLUMNS=str(width), FORCE_COLOR="1")), *_on(COLUMNS="12")]]
    yield ["dashboard.run", [*(step for schema in SCHEMAS[:9] for step in _seen(schema)), *_on()]]


def random_call(rng: random.Random) -> list[Any]:
    parts = ("a", "bc", "defghi", " ", "  ", "-", "/", "漢", "字", "é", "e\u0301", "\u2764\ufe0f", "\x07", "[b]", "popperpad/", "x" * 30)
    schemas = ["".join(rng.choice(parts) for _ in range(rng.randrange(12))) for _ in range(rng.randrange(1, 4))]
    looks = [_on(COLUMNS=str(rng.randrange(70)), **rng.choice(({}, {"FORCE_COLOR": "1"}))) for _ in range(4)]
    return ["dashboard.run", [*(step for schema in schemas for step in _seen(schema)), *(step for look in looks for step in look)]]
