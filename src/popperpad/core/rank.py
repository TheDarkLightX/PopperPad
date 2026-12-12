"""Closed natural-rank specification and mathematical verifier, without CAS or process access."""
from __future__ import annotations

import json
from typing import Any

from ..refs import REF_RE
from .codec import canonical_json_bytes, sha256_bytes
from .verifier import verify_ed25519_signature

MANIFEST_FORMAT = "popperpad/science-manifest/1"
RANK_CHECKER = "popperpad/natural-rank-replay/1"
RANK_KINDS = frozenset({"compute", "counterexample"})


def natural(value: Any) -> bool:
    return type(value) is int and value >= 0


def _reference(value: Any) -> bool:
    return isinstance(value, str) and REF_RE.fullmatch(value) is not None


def _keys(value: Any, names: set[str], label: str) -> None:
    if not isinstance(value, dict) or value.keys() != names:
        raise ValueError(f"invalid {label} fields")


def _signed(domain: str, body: dict[str, Any]) -> bytes:
    return canonical_json_bytes({"domain": domain, "body": body})


def _authenticated(domain: str, record: dict[str, Any], key_field: str) -> None:
    body = dict(record)
    try:
        signature = bytes.fromhex(body.pop("signature"))
        key = bytes.fromhex(body[key_field])
        if signature.hex() != record["signature"] or key.hex() != body[key_field]:
            raise ValueError("non-canonical key or signature")
    except (TypeError, ValueError) as error:
        raise ValueError("invalid signature encoding") from error
    if not verify_ed25519_signature(public_key=key, signature=signature, message=_signed(domain, body)):
        raise ValueError("invalid signature")


def check_rank_spec(spec: dict[str, Any]) -> str:
    common = {"kind", "question"}
    if (spec.get("kind") not in RANK_KINDS or not isinstance(spec.get("question"), str)
            or not spec["question"].strip()):
        raise ValueError("invalid rank question")
    _keys(spec, common | {"domain", "combine", "predicate", "runtime"}, "rank specification")
    domain = spec["domain"]
    if (not isinstance(domain, list) or len(domain) != 2  # Half-open interval has two endpoints.
            or not all(map(natural, domain)) or domain[0] > domain[1]):
        raise ValueError("invalid half-open rank domain")
    if spec["combine"] != "ordered-cover" or not _reference(spec["runtime"]):
        raise ValueError("invalid combine rule or runtime")
    predicate = spec["predicate"]
    if not isinstance(predicate, dict) or "op" not in predicate:
        raise ValueError("invalid predicate")
    if predicate.get("op") == "equals":
        _keys(predicate, {"op", "target"}, "equality predicate")
        if not natural(predicate["target"]):
            raise ValueError("invalid equality target")
    elif predicate.get("op") == "mod-equals":
        _keys(predicate, {"op", "modulus", "remainder"}, "modular predicate")
        modulus, remainder = predicate["modulus"], predicate["remainder"]
        if not natural(modulus) or not natural(remainder) or remainder >= modulus:
            raise ValueError("invalid modular predicate")
    else:
        raise ValueError("unknown decidable predicate")
    return RANK_CHECKER


def verify_rank(ref: str, record: dict[str, Any], offer: Any) -> dict[str, Any]:
    """Check a prefix against a separately authenticated and validated record."""
    _keys(offer, {"manifest", "start", "stop", "checked_stop", "runtime", "output", "output_hash"}, "offer")
    if offer["manifest"] != ref or record["checker"] != RANK_CHECKER:
        raise ValueError("exact rank manifest mismatch")
    spec = record["spec"]
    if offer["runtime"] != spec["runtime"]:
        raise ValueError("runtime mismatch")
    start, stop, checked_stop = (offer[field] for field in ("start", "stop", "checked_stop"))
    lo, hi = spec["domain"]
    if not all(map(natural, (start, stop, checked_stop))) or not lo <= start < checked_stop <= stop <= hi:
        raise ValueError("invalid checked interval")
    output = offer["output"]
    _keys(output, {"witness"}, "rank output")
    if output["witness"] is not None and not natural(output["witness"]):
        raise ValueError("invalid rank witness")
    if sha256_bytes(canonical_json_bytes(output)) != offer["output_hash"]:
        raise ValueError("output hash mismatch")
    predicate = spec["predicate"]
    if predicate["op"] == "equals":
        target = predicate["target"]
        first = target if start <= target < checked_stop else None
    else:
        # Smallest rank in this congruence class. All further solutions differ by the positive modulus.
        modulus, residue = predicate["modulus"], predicate["remainder"]
        candidate = start + (residue - start) % modulus
        first = candidate if candidate < checked_stop else None
    if output["witness"] != first:
        raise ValueError("rank replay disagrees with the claimed result")
    return json.loads(canonical_json_bytes(offer))
