"""Searches on Kurate: what is asked, and what becomes of any answer.

The steps are those of ``modules.cli``.
"""

from __future__ import annotations

import json
import random
from collections.abc import Iterator
from typing import Any

from modules import cli
from modules.kurate import ROW

CALLS = {"run": cli.run}
OTHER = {**ROW, "paper_id": "p2", "title": "é \u202e", "ratings": {}}


def _search(*options: str) -> list[Any]:
    return cli._do("kurate-discover", *options)


def _answer(rows: Any, status: int = 200, spaces: int = 0, **more: Any) -> list[Any]:
    return ["page", [status, json.dumps({"rows": rows, **more}).encode().hex(), spaces]]


GOOD = _answer([ROW, OTHER])
LARGEST = 4_194_304
OPTIONS: tuple[tuple[str, ...], ...] = (
    ("--search", "a b&c=é", "--category", "math.AG", "--category", "cs.AI", "--date-range", "30d", "--sort-key", "novelty", "--sort-dir", "asc", "--limit", "2", "--offset", "3", "--timeout-seconds", "60"), ("--search", "  "), ("--search", "x" * 256), ("--search", "x" * 257),
    ("--search", "é" * 256), ("--category", ""), ("--category", "a b"), ("--category", "cs.AI", "--category", " cs.AI "), tuple(option for at in range(17) for option in ("--category", f"c{at}")), ("--date-range", ""), ("--date-range", "a b"), ("--sort-key", "x"), ("--sort-key", "published"),
    ("--sort-dir", "up"), ("--limit", "0"), ("--limit", "40"), ("--limit", "41"), ("--limit", "-1"), ("--limit", "9" * 30), ("--limit", "x"), ("--offset", "1000000"), ("--offset", "1000001"), ("--offset", "-1"), ("--timeout-seconds", "0"), ("--timeout-seconds", "1"),
    ("--timeout-seconds", "61"), ("--timeout-seconds", "-5"), ("--timeout-seconds", "9" * 30), ("--limit", "0", "--timeout-seconds", "0"), ("--limit", "1"),
)  # fmt: skip
ANSWERS: tuple[Any, ...] = (
    None, "junk\r\n", *([status, "78", 0] for status in (300, 301, 304, 400, 404, 500, 599)), [201, "7b7d", 0], [200, "", 0], [200, "ff", 0], [200, "5b5d", 0], [200, "7b22726f7773223a5b5d7d", LARGEST - 11], [200, "7b22726f7773223a5b5d7d", LARGEST - 10], [500, "78", LARGEST],
)  # fmt: skip


def cases() -> Iterator[list[Any]]:
    yield ["internet.run", [GOOD, _search(), ["asked"], ["records"], _search(), ["asked"], ["verify"], ["doctor", True]]]
    yield ["internet.run", [GOOD, *(step for options in OPTIONS for step in (_search(*options), ["asked"]))]]
    yield ["internet.run", [step for answer in ANSWERS for step in (["page", answer], _search(), ["asked"])]]
    yield ["internet.run", [_answer([]), _search(), _answer([ROW, ROW]), _search(), _answer([{**ROW, "title": 1}]), _search(), _answer([ROW], total=5), _search(), _answer([OTHER], spaces=100), _search(), ["records"]]]
    yield ["internet.run", [["write", "pad/cas", ""], GOOD, _search(), ["remove", "pad/cas"], ["write", "pad/log.jsonl", "7b"], _search(), ["asked"]]]


def random_call(rng: random.Random) -> list[Any]:
    def step() -> list[list[Any]]:
        rows = [rng.choice((ROW, OTHER, {**ROW, rng.choice((*ROW, "more")): rng.choice((None, 1, "x", [], ["a"], {"score": 1}))})) for _ in range(rng.randrange(4))]
        answer = rng.choice((_answer(rows), _answer(rows, rng.choice((200, 204, 500))), ["page", rng.choice(ANSWERS[:9])]))
        return [answer, _search(*(option for options in rng.sample(OPTIONS, k=rng.randrange(3)) for option in options)), ["asked"]]

    return ["internet.run", [one for _ in range(rng.randrange(1, 5)) for one in step()]]
