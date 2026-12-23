"""Checks one object after each of many changes, so that a recorded line holds the object once."""

from __future__ import annotations

import copy
import random
from collections.abc import Callable, Iterator, Mapping
from itertools import combinations
from typing import Any

Change = list[Any]
A_REF = "sha256:" + "0123456789abcdef" * 4


def changed(value: Any, changes: list[Change]) -> Any:
    """Each change is ``[path]``, which removes what is there, ``[path, new]``, or ``[path, part, times]`` for a long
    text or list. One past the end of a list appends."""
    value = copy.deepcopy(value)
    for path, *new in changes:
        if len(new) == 2:
            part, times = new
            new = [part * times]
        if not path:
            value = copy.deepcopy(new[0])
            continue
        *way, last = path
        parent = value
        for step in way:
            parent = parent[step]
        if isinstance(parent, dict) != isinstance(last, str):
            raise KeyError(last)
        if not new:
            del parent[last]
        elif isinstance(parent, list) and last == len(parent):
            parent.append(copy.deepcopy(new[0]))
        else:
            parent[last] = copy.deepcopy(new[0])
    return value


def problems(value: Any, damages: list[list[Change]], check: Callable[[Any], None]) -> list[list[str] | None]:
    """The first problem of the object after each list of changes, or ``None``."""
    found: list[list[str] | None] = []
    for changes in damages:
        try:
            check(changed(value, changes))
            found.append(None)
        except Exception as error:  # the class and the text are the answer
            found.append([type(error).__name__, str(error)])
    return found


def places(value: Any, path: tuple[Any, ...] = ()) -> Iterator[tuple[Any, ...]]:
    """The path of the value and of everything in it."""
    yield path
    children = value.items() if isinstance(value, Mapping) else enumerate(value) if isinstance(value, list) else ()
    for step, child in children:
        yield from places(child, (*path, step))


def at(value: Any, path: tuple[Any, ...]) -> Any:
    for step in path:
        value = value[step]
    return value


# Every kind of value that the checks tell apart somewhere.
KINDS: tuple[Any, ...] = (
    None, False, True, 0, 1, -1, 2**70, -(2**70), 0.0, -0.0, 0.5, 1.0, -0.5, float("nan"), float("inf"),
    "", " ", "word", " word\n", "word\n", "é", "x" * 64, "x" * 65,
    A_REF, A_REF + "\n", A_REF.upper(), A_REF[:-1], A_REF + "a",
    [], [None], [1], ["word"], [A_REF], [[]], [{}], {}, {"a": 1}, {"": "word"},
)
# Enough of them to tell every two different checks apart, wherever they stand.
TELLING_KINDS: tuple[Any, ...] = (
    None, True, 0, -1, 2**70, 0.0, float("nan"), "", " ", "word", " word\n", A_REF, "é", [], ["word"], [A_REF], [[]],
    [None], [{}], {}, {"a": 1}, {"": "word"},
)


def single_damages(value: Any, kinds: tuple[Any, ...] = TELLING_KINDS) -> list[list[Change]]:
    """Every value inside the object removed, or replaced by one of each kind."""
    inside = [list(path) for path in places(value) if path]
    return [[[path]] for path in inside] + [[[path, kind]] for path in inside for kind in kinds]


def telling_damages(value: Any, check: Callable[[Any], None], kinds: tuple[Any, ...] = KINDS) -> list[list[Change]]:
    """The first damage of each place for each different answer."""
    damages = single_damages(value, kinds)
    telling: dict[tuple[str, str], list[Change]] = {}
    for changes, problem in zip(damages, problems(value, damages, check), strict=True):
        telling.setdefault((str(changes[0][0]), str(problem)), changes)
    return list(telling.values())


def neighbours(
    value: Any, check: Callable[[Any], None], kinds: tuple[Any, ...] = TELLING_KINDS
) -> list[list[Change]]:
    """The object with problems at two places at once, of which the check that comes first is reported. The order of
    any two checks follows from these pairs, and no pair follows from the others."""
    damages = single_damages(value, kinds)
    causes: dict[tuple[tuple[Any, ...], str], Change] = {}
    for [change], problem in zip(damages, problems(value, damages, check), strict=True):
        if problem:
            causes.setdefault((tuple(change[0]), str(problem)), change)
    pairs = [
        (one, other)
        for one, other in combinations(causes, 2)
        if one[1] != other[1] and not _is_inside(one[0], other[0]) and not _is_inside(other[0], one[0])
    ]
    both = {(one, other): [causes[one], causes[other]] for one, other in pairs}
    later: dict[Any, dict[Any, list[Change]]] = {cause: {} for cause in causes}
    for (one, other), first in zip(pairs, problems(value, list(both.values()), check), strict=True):
        if str(first) == one[1]:
            later[one][other] = both[one, other]
        elif str(first) == other[1]:
            later[other][one] = both[one, other]
    return [
        changes
        for others in later.values()
        for other, changes in others.items()
        if not any(other in later[between] for between in others)
    ]


def _is_inside(path: tuple[Any, ...], other: tuple[Any, ...]) -> bool:
    return path[: len(other)] == other


def extremes(path: list[Any], **limits: int) -> list[list[Change]]:
    """Each number as large as it may be, and one larger."""
    return [[[[*path, name], number]] for name, limit in limits.items() for number in (limit, limit + 1)]


def long_texts(path: list[Any], **limits: int) -> list[list[Change]]:
    """Each text with as many characters as it may have, and with one more."""
    return [[[[*path, name], "é", length]] for name, limit in limits.items() for length in (limit, limit + 1)]


def long_lists(path: list[Any], items: int, length: int) -> list[list[Change]]:
    """As many texts as there may be and one more, and texts as long as they may be and one longer."""
    lists = [[[path, ["x"], count]] for count in (items, items + 1)]
    return lists + [[[path, ["x"]], [[*path, 1], "é", count]] for count in (length, length + 1)]


MARKS = ("", " ", "\n", "\t", "é", "x", "0", "/", "%", "\x1f", "\u2003")


class Damager:
    """Makes random variants of an object: some that keep it valid, and some with a random damage or two."""

    def __init__(self, value: Any, check: Callable[[Any], None]) -> None:
        self.value = value
        self.damages = single_damages(value, KINDS)
        found = problems(value, self.damages, check)
        self.harmless = [changes for changes, problem in zip(self.damages, found, strict=True) if problem is None]

    def __call__(self, rng: random.Random, damaged: float = 0.6) -> Any:
        value = self.value
        for _ in range(rng.randrange(4)):
            value = self._try(value, rng.choice(self.harmless)) if self.harmless else value
        while rng.random() < damaged:
            value = self._try(value, self._damage(rng, value))
            damaged /= 2
        return value

    @staticmethod
    def _try(value: Any, changes: list[Change]) -> Any:
        try:
            return changed(value, changes)
        except (AttributeError, IndexError, KeyError, TypeError):  # an earlier change removed the place
            return value

    def _damage(self, rng: random.Random, value: Any) -> list[Change]:
        kind = rng.random()
        if kind < 0.6:
            return rng.choice(self.damages)
        inside = [path for path in places(value) if path]
        if not inside:
            return []
        path = rng.choice(inside)
        if kind < 0.8:  # a value from elsewhere in the object
            return [[list(path), at(value, rng.choice(inside))]]
        old = at(value, path)
        if isinstance(old, dict):
            return [[[*path, rng.choice(("extra", "", "é", "schema"))], rng.choice(KINDS)]]
        if isinstance(old, list):
            return [[[*path, len(old)], rng.choice((*KINDS, *old))]]
        if isinstance(old, str):
            middle = rng.randrange(len(old) + 1)
            return [[list(path), old[:middle] + rng.choice(MARKS) + old[middle + rng.randrange(2) :]]]
        if type(old) is int:
            near = (old + 1, old - 1, -old, old * 1000, float(old), bool(old))
            return [[list(path), rng.choice((*near, 10_000, 10_001, 1_000_040, 1_000_041))]]
        return [[list(path), rng.choice(KINDS)]]
