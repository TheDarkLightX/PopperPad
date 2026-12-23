"""The reference's values as JSON, with every field, so that no difference stays unseen."""

from __future__ import annotations

from dataclasses import fields, is_dataclass
from typing import Any

from popperpad.core.result import Reject
from popperpad.core.values import Amount, ClosedStrEnum, FrozenDict


def plain(value: Any) -> Any:
    if isinstance(value, Reject):
        return {"reject": value.code, "details": plain(value.details)}
    if isinstance(value, Amount):
        return value.atoms
    if isinstance(value, ClosedStrEnum):
        return value.value
    if isinstance(value, bytes):
        return value.hex()
    if isinstance(value, (dict, FrozenDict)):
        return {key: plain(child) for key, child in value.items()}
    if isinstance(value, (set, frozenset)):
        return sorted(value)
    if isinstance(value, (list, tuple)):
        return [plain(child) for child in value]
    if is_dataclass(value):
        return {field.name: plain(getattr(value, field.name)) for field in fields(value)}
    return value
