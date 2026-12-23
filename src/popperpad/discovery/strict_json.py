"""Strict JSON shared by the discovery adapters: exact decimals, no duplicate keys, no NaN."""
from __future__ import annotations

import hashlib
import json
from collections.abc import Callable, Mapping
from decimal import Decimal, InvalidOperation
from typing import Any


class _Refused(ValueError):
    pass


def sha256_ref(data: bytes) -> str:
    return "sha256:" + hashlib.sha256(data).hexdigest()


def _canonical_value(value: Any) -> Any:
    if isinstance(value, Decimal):
        return {"$decimal": format(value, "f")}
    if isinstance(value, Mapping):
        return {str(key): _canonical_value(child) for key, child in value.items()}
    if isinstance(value, (list, tuple)):
        return [_canonical_value(child) for child in value]
    return value


def canonical_bytes(value: Any) -> bytes:
    return json.dumps(
        _canonical_value(value),
        sort_keys=True,
        separators=(",", ":"),
        ensure_ascii=False,
        allow_nan=False,
    ).encode("utf-8")


def _unique_pairs(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for key, value in pairs:
        if key in out:
            raise _Refused(f"duplicate JSON key: {key}")
        out[key] = value
    return out


def _refuse_constant(value: str) -> None:
    raise _Refused(f"non-finite JSON number: {value}")


def parse_strict_json(raw: bytes, *, noun: str, malformed: Callable[[str], ValueError]) -> Any:
    """Parse untrusted bytes, raising ``malformed(detail)`` for anything outside strict JSON."""

    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise malformed(f"{noun} is not UTF-8") from exc
    try:
        return json.loads(
            text,
            object_pairs_hook=_unique_pairs,
            parse_float=Decimal,
            parse_constant=_refuse_constant,
        )
    except _Refused as exc:
        raise malformed(str(exc)) from None
    except (InvalidOperation, ValueError) as exc:
        raise malformed(f"{noun} is not strict JSON") from exc
