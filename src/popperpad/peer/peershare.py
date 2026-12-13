"""Permissionless exchange of bounded math requests and independent answers.

Opening, answering or checking a file does not initialize a peer, contact
a service, authorize a worker or make a claim on anyone's resources.
"""
from __future__ import annotations

from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from ..core.codec import canonical_hash, canonical_json_bytes
from ..core.peer_codec import decode, reference
from ..core.peer_reader import MAX_RECORD, Problem, read_problem, result_for
from .client import science
from .content import Bundle
from .identity import create
from .publication import MAX_PACKET, read_file, seal

REQUEST_SCOPE = "popperpad/peershare/1"


def ask(spec: dict, path: Path) -> dict:
    """Keep the request signature format. Retain no signing key."""
    raw = canonical_json_bytes(science(Ed25519PrivateKey.generate(), REQUEST_SCOPE, spec))
    report = describe(raw)
    create(path, raw)
    return report


def request(path: Path, expected: str) -> bytes:
    reference(expected)
    raw = read_file(path, MAX_RECORD)
    _requested(raw, expected)
    return raw


def _requested(raw: bytes, expected: str) -> Problem:
    problem = read_problem(raw)
    if problem.scope != REQUEST_SCOPE or problem.claim != reference(expected):
        raise ValueError("expected this exact Peershare request")
    return problem


def describe(raw: bytes) -> dict:
    problem = read_problem(raw)
    if problem.scope != REQUEST_SCOPE:
        raise ValueError("expected a Peershare request")
    spec = decode(raw)["spec"]
    return {"request": problem.claim, "steps": problem.size,
            "statement": {k: v for k, v in spec.items() if k != "question"},
            "question": spec["question"]}


def answer(raw: bytes, expected: str, witness: int | list[int] | None) -> Bundle:
    problem = _requested(raw, expected)
    return seal(decode(raw), result_for(problem, witness))


def response(path: Path, expected: str) -> Bundle:
    """Pin the question. Different checked witnesses may have different roots."""
    reference(expected)
    parts = decode(read_file(path, MAX_PACKET), limit=MAX_PACKET)
    _requested(canonical_json_bytes(parts["science"]), expected)
    root = canonical_hash("bundle-manifest/v1", parts["manifest"])
    return Bundle.checked(root, parts)


def against(path: Path, original: Path) -> Bundle:
    """Also require exact equality with independently retained request bytes.

    Keep all canonical decoding, signature, digest and mathematical checks.
    The equality here does not depend on collision resistance.
    """
    raw = read_file(original, MAX_RECORD)
    problem = read_problem(raw)
    checked = response(path, problem.claim)
    if checked.science != raw:
        raise ValueError("different original request bytes")
    return checked
