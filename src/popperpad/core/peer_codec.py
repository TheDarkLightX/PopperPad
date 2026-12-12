"""Bounded canonical records shared by the peer reader, issuer and worker."""
from __future__ import annotations

import json
import re
from typing import Any

from .codec import canonical_json_bytes, sha256_bytes
from .rank import _authenticated, _keys, _reference

MAX_FRAME = 65536
MAX_INT = (1 << 53) - 1
KEY = re.compile("[0-9a-f]{64}")
TOPIC = re.compile("[a-z0-9][a-z0-9._-]{0,63}")


def uint(value: Any, maximum: int = MAX_INT, minimum: int = 0) -> int:
    if type(value) is not int or not minimum <= value <= maximum:
        raise ValueError("integer outside permitted range")
    return value


def principal_id(value: Any) -> str:
    if type(value) is not str or not KEY.fullmatch(value):
        raise ValueError("invalid peer public key")
    return value


def reference(value: Any) -> str:
    if not _reference(value):
        raise ValueError("invalid peer reference")
    return value


def topic(value: Any) -> str:
    if type(value) is not str or not TOPIC.fullmatch(value):
        raise ValueError("invalid topic")
    return value


def digest(obj: Any) -> str:
    return sha256_bytes(canonical_json_bytes(obj))


def _integer(text: str) -> int:
    if len(text) > 16:
        raise ValueError("integer too long")
    return uint(int(text))


def _invalid(_: str) -> None:
    raise ValueError("unsupported numeric form")


def decode(raw: bytes, *, limit: int = MAX_FRAME) -> dict[str, Any]:
    """Only the exact integer JSON encoding is admitted, including its terminal LF."""
    if type(raw) is not bytes or not 0 < len(raw) <= limit:
        raise ValueError("frame size")
    try:
        obj = json.loads(raw.decode("utf-8"), parse_int=_integer,
                         parse_float=_invalid, parse_constant=_invalid)
        if type(obj) is not dict:
            raise ValueError("expected one record")
        stack = [(obj, 0)]
        count = 0
        while stack:
            node, depth = stack.pop()
            count += 1
            if depth > 16 or count > 2048:
                raise ValueError("peer record exceeds structural limits")
            if isinstance(node, (dict, list)):
                children = node.values() if isinstance(node, dict) else node
                stack.extend((child, depth + 1) for child in children)
        if canonical_json_bytes(obj) != raw:
            raise ValueError("noncanonical peer record")
        return obj
    except (UnicodeError, RecursionError, TypeError) as exc:
        raise ValueError("invalid peer record") from exc


def signed(record: Any, domain: str, fields: set[str], signer: str, pin: str | None = None) -> str:
    _keys(record, fields | {signer, "signature", "domain"}, domain)
    key = principal_id(record[signer])
    if record["domain"] != domain or (pin is not None and key != pin):
        raise ValueError("wrong signer or domain")
    _authenticated(domain, record, signer)
    return key
