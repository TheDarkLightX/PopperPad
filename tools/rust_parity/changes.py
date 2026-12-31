"""Changes to a valid JSON value: every single one, and every pair, which shows the order of two checks."""

from __future__ import annotations

from collections.abc import Iterator, Sequence
from itertools import combinations
from typing import Any

MISSING = object()
Change = tuple[str, Any]  # a path such as "expect.files_exist.0", and the new value or MISSING


def changed(value: Any, path: str, new: Any) -> Any:
    """A copy of nested JSON with a new value at the path."""
    name, inside, rest = path.partition(".")
    copy = value.copy()
    key = int(name) if isinstance(copy, list) else name
    if inside:
        copy[key] = changed(copy[key], rest, new)
    elif new is MISSING:
        copy.pop(key)
    else:
        copy[key] = new
    return copy


def singles(value: Any, changes: Sequence[Change]) -> Iterator[Any]:
    for path, new in changes:
        yield changed(value, path, new)


def pairs(value: Any, changes: Sequence[Change]) -> Iterator[Any]:
    for (first, one), (second, two) in combinations(changes, 2):
        if not (second + ".").startswith(first + ".") and not (first + ".").startswith(second + "."):
            yield changed(changed(value, first, one), second, two)
