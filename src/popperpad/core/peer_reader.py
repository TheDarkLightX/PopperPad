"""Credential-free checking of signed mathematical inputs and portable results.

The verifier is independent of the worker, network, journal, and exchange terms.
A rank result claims complete coverage. A squares result only claims a witness.
"""
from __future__ import annotations

from dataclasses import dataclass
from math import isqrt
from typing import Any

from .codec import canonical_hash, canonical_json_bytes
from .peer_codec import decode, digest, principal_id, reference, uint
from .rank import (
    MANIFEST_FORMAT,
    RANK_CHECKER,
    _authenticated,
    _keys,
    check_rank_spec,
    verify_rank,
)
from .values import DeeplyImmutable

SQUARES_CHECKER = "popperpad/two-squares-witness/1"
READER_POLICY = canonical_hash("peer-reader-policy/1", [RANK_CHECKER, SQUARES_CHECKER])
WORD = 1 << 32
MAX_RECORD = 4096


@dataclass(frozen=True, slots=True)
class Problem(DeeplyImmutable):
    claim: str
    scope: str
    author: str
    runtime: str
    start: int
    stop: int
    operation: str
    target: int
    modulus: int | None

    @property
    def size(self) -> int:
        return self.stop - self.start


def read_problem(raw: bytes) -> Problem:
    record = decode(raw, limit=MAX_RECORD)
    _keys(record, {"format", "scope", "author", "spec", "checker", "signature"}, "claim")
    if record["format"] != MANIFEST_FORMAT or not isinstance(record["scope"], str) or not record["scope"]:
        raise ValueError("invalid science scope")
    author = principal_id(record["author"])
    _authenticated(MANIFEST_FORMAT, record, "author")
    spec = record["spec"]
    if (type(spec) is not dict or type(spec.get("kind")) is not str
            or type(spec.get("question")) is not str or not spec["question"].strip()):
        raise ValueError("invalid question")
    ref = digest(record)
    if record["checker"] == SQUARES_CHECKER and spec["kind"] == "two-squares":
        _keys(spec, {"kind", "question", "runtime", "n"}, "squares specification")
        target = uint(spec["n"], minimum=1)
        return Problem(ref, record["scope"], author, reference(spec["runtime"]),
                       0, isqrt(target // 2) + 1, "two-squares", target, None)
    if record["checker"] != RANK_CHECKER or check_rank_spec(spec) != RANK_CHECKER:
        raise ValueError("unsupported science profile")
    lo, hi = spec["domain"]
    if not lo < hi <= WORD:
        raise ValueError("expected a nonempty unsigned word interval")
    predicate = spec["predicate"]
    target = predicate["target"] if predicate["op"] == "equals" else predicate["remainder"]
    return Problem(ref, record["scope"], author, spec["runtime"], lo, hi,
                   predicate["op"], target, predicate.get("modulus"))


def result_for(problem: Problem, witness: int | list[int] | None) -> dict[str, Any]:
    output = {"witness": witness}
    result = {"manifest": problem.claim, "runtime": problem.runtime, "output": output,
              "output_hash": digest(output)}
    if problem.operation != "two-squares":
        result.update(start=problem.start, stop=problem.stop, checked_stop=problem.stop)
    return result


def check_answer(problem: Problem, record: dict, result: dict) -> None:
    if problem.claim != digest(record):
        raise ValueError("different claim")
    if problem.operation == "two-squares":
        if type(result) is not dict or type(result.get("output")) is not dict:
            raise ValueError("invalid squares result")
        pair = result["output"].get("witness")
        if type(pair) is not list or len(pair) != 2:
            raise ValueError("two-squares requires a positive witness")
        a, b = (uint(x, WORD) for x in pair)
        if a > b or a*a + b*b != problem.target or digest(result) != digest(result_for(problem, pair)):
            raise ValueError("invalid squares witness")
    else:
        verify_rank(problem.claim, record, result)
        if result["start"] != problem.start or result["checked_stop"] != problem.stop:
            raise ValueError("incomplete rank coverage")


def envelope(claim: str, result: str, bundle_id: str, created_at: str) -> dict[str, Any]:
    """The bundle protocol binds sorted typed lists separately from the envelope."""
    lists = {"entry_refs": [claim], "object_refs": [claim], "blob_refs": [result],
             "previous_bundle_refs": []}
    return {"schema": "popperpad/bundle/manifest/v1", "bundle_id": bundle_id,
            "created_at": created_at, "producer": {"name": "PopperPad", "version": "0.1.0"},
            "signatures": [], "storage_hints": [], "anchor_hints": [], **lists,
            "root_hash": canonical_hash("bundle-content/v1", lists)}


@dataclass(frozen=True, slots=True)
class Citation(DeeplyImmutable):
    bundle: str
    content: str
    claim: str
    result: str
    policy: str = READER_POLICY


def check_bundle(manifest: bytes, science: bytes, answer: bytes, *, expected: str) -> Citation:
    """Check the requested envelope, its payloads and the actual mathematical claim."""
    doc = decode(manifest, limit=MAX_RECORD)
    root = canonical_hash("bundle-manifest/v1", doc)
    if root != reference(expected):
        raise ValueError("unrequested bundle")
    problem = read_problem(science)
    result = decode(answer, limit=MAX_RECORD)
    ref = digest(result)
    stamp = doc.get("created_at")
    identity = doc.get("bundle_id")
    if not isinstance(stamp, str) or not stamp or not isinstance(identity, str) or not identity:
        raise ValueError("invalid bundle metadata")
    if manifest != canonical_json_bytes(envelope(problem.claim, ref, identity, stamp)):
        raise ValueError("bundle content mismatch")
    check_answer(problem, decode(science), result)
    return Citation(root, doc["root_hash"], problem.claim, ref)
