"""An object as the interactive browser shows it."""

from __future__ import annotations

import io
import random
from collections.abc import Iterator
from typing import Any

from modules.pad import OBJECTS
from popperpad import tui
from rich.console import Console


def shown_object(value: Any, width: int, is_colored: bool) -> str:
    out = io.StringIO()
    Console(file=out, width=width, height=25, force_terminal=is_colored, color_system="standard" if is_colored else None, no_color=False).print(tui._object_tree(value))
    return out.getvalue()


CALLS = {"object": shown_object}


def _deep(levels: int, value: Any = 1) -> Any:
    for _ in range(levels):
        value = {"a": value, "schema": "s"}
    return value


VALUES: tuple[Any, ...] = (
    None, True, 1, 1.5, "x", "", "a\nb\x07[red]", [1, 2], [], {}, {"schema": 5}, {"schema": None}, {"schema": {"a": 1}}, {"schema": "[b]x[/]\n\x1b[2J"}, {"b": 1, "a": 2, "é": 3, "B": 4, "": 5, " ": 6}, {"a": "x" * 60}, {"a": "x" * 61}, {"a": "x y " * 30},
    {"a": ["x y " * 30, "z" * 200]}, {"a": list(range(5))}, {"a": list(range(6))}, {"a": [None, False, 1.5, "é", [1, "a", {"b": None}], {"c": "d"}]}, {"a": []}, {"a": {}}, {"a": [{}, {}, {}, {}, {}, {}, {}]}, {"[b]": {"[/x]": "[i]"}}, {"a" * 100: 1, "b" * 100: {"c" * 100: [1]}},
    *(_deep(levels) for levels in range(1, 8)), *(_deep(levels, [_deep(levels)]) for levels in range(1, 5)), {"a": [_deep(3, [{"b": [{"c": [{"d": 1}]}]}])]}, {"a": "漢字" * 30}, {"漢字": ["漢字 " * 30]}, {"a": "e\u0301" * 70}, {"a": 2**70, "b": -0.0, "c": 1e300},
)  # fmt: skip


def cases() -> Iterator[list[Any]]:
    for value in (*VALUES, *OBJECTS):
        yield from (["tui.object", value, width, False] for width in (20, 80))
        yield ["tui.object", value, 43, True]
    yield from (["tui.object", _deep(4), width, True] for width in range(24))


def _value(rng: random.Random, depth: int) -> Any:
    if depth and rng.random() < 0.6:
        if rng.random() < 0.5:
            return [_value(rng, depth - 1) for _ in range(rng.randrange(8))]
        return {rng.choice(("a", "b c", "schema", "é", "漢", "x" * 20)): _value(rng, depth - 1) for _ in range(rng.randrange(5))}
    return rng.choice((None, True, 7, 2.5, "", "word", "two words", "'\"", "漢字 漢", "x" * rng.randrange(90), " ".join("y" * rng.randrange(1, 12) for _ in range(rng.randrange(1, 20))), "\u202e\x07"))


def random_call(rng: random.Random) -> list[Any]:
    return ["tui.object", _value(rng, rng.randrange(7)), rng.randrange(1, 90), rng.random() < 0.5]
