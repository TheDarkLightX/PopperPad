"""Copies of JSON values with one place changed."""

from __future__ import annotations

from typing import Any

MISSING = object()


def changed(value: Any, path: tuple[Any, ...], new: Any) -> Any:
    """A copy of nested lists and objects with another value at one place, or without it if ``new`` is ``MISSING``."""
    if not path:
        return new
    copy = list(value) if isinstance(value, list) else dict(value)
    if new is MISSING and len(path) == 1:
        del copy[path[0]]
    else:
        copy[path[0]] = changed(copy[path[0]] if len(path) > 1 else None, path[1:], new)
    return copy
