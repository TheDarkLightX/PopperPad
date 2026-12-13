"""Isolated experiment. Evidence decisions have no network or ledger authority."""

from __future__ import annotations

from popperpad.core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import MAX_FRAME, decode, digest, reference, uint
from popperpad.core.peer_reader import (
    MAX_RECORD,
    READER_POLICY,
    WORD,
    check_bundle,
    envelope,
    read_problem,
    result_for,
)
from popperpad.core.rank import _keys

from . import init_terms

RETRIEVAL = "popperpad/model/retrieval/1"


def review(candidate: bytes) -> str:
    """Anonymous, fee-free review of the exact bytes shared by the peer CLI.

    A decisive rejection requires a well-formed square witness with a
    demonstrably wrong sum. Failure to verify alone carries no such meaning.
    """
    try:
        doc = decode(candidate, limit=4 * MAX_RECORD)
        fields = ("manifest", "science", "answer")
        _keys(doc, set(fields), "review")
        manifest, claim, raw = (canonical_json_bytes(doc[name]) for name in fields)
        root = canonical_hash("bundle-manifest/v1", doc["manifest"])
        try:
            check_bundle(manifest, claim, raw, expected=root)
        except ValueError:
            if max(len(manifest), len(raw)) > MAX_RECORD:
                return "unknown"
            problem = read_problem(claim)
            if problem.operation != "two-squares":
                return "unknown"
            answer = doc["answer"]
            pair = answer["output"]["witness"]
            if type(pair) is not list or len(pair) != 2:
                return "unknown"
            a, b = (uint(v, WORD) for v in pair)
            if a > b or raw != canonical_json_bytes(result_for(problem, pair)):
                return "unknown"
            name, at = (doc["manifest"][k] for k in ("bundle_id", "created_at"))
            if not all(type(v) is str and v for v in (name, at)):
                return "unknown"
            rebuilt = envelope(problem.claim, digest(answer), name, at)
            if manifest != canonical_json_bytes(rebuilt) or a*a + b*b == problem.target:
                return "unknown"
            return "checked-rejection"
    except (ValueError, KeyError, TypeError):
        return "unknown"
    return "valid"


def check_task(task: dict, *, allow_init: bool = False) -> None:
    """The offer pins a specific service, target and verification policy."""
    if type(task) is not dict:
        raise ValueError("missing task")
    kind = task.get("kind")
    if kind == "check":
        _keys(task, {"kind", "artifact", "checker", "pay_rejections"}, "review")
        reference(task["artifact"])
        if type(task["pay_rejections"]) is not bool or task["checker"] != READER_POLICY:
            raise ValueError("unknown review policy")
    elif allow_init and kind in init_terms.KINDS:
        init_terms.check_task(task)
    elif kind == "compute":
        _keys(task, {"kind", "claim", "checker"}, "computation")
        reference(task["claim"])
        if task["checker"] != READER_POLICY:
            raise ValueError("unknown compute policy")
    elif kind == "storage":
        _keys(task, {"kind", "object", "checker", "period", "challenge", "bytes"}, "retrieval")
        reference(task["object"])
        reference(task["challenge"])
        uint(task["period"], minimum=1)
        uint(task["bytes"], MAX_FRAME, 1)
        if task["checker"] != RETRIEVAL:
            raise ValueError("unknown storage policy")
    else:
        raise ValueError("unsupported service")


def report(task: dict, evidence: bytes, tick: int, *, local: init_terms.Observation | None = None) -> dict:
    """Derive the decisive report from bytes, never from the seller's assertion."""
    uint(tick)
    if type(task) is dict and task.get("kind") in init_terms.KINDS:
        return init_terms.report(task, evidence, local)
    if local is not None:
        raise ValueError("unexpected local replay")
    check_task(task)
    if type(evidence) is not bytes or not 0 < len(evidence) <= MAX_FRAME:
        raise ValueError("missing or oversized evidence")
    artifact = sha256_bytes(evidence)
    if task["kind"] == "storage":
        if (tick != task["period"] or len(evidence) != task["bytes"]
                or artifact != task["object"]):
            raise ValueError("retrieval mismatch")
        return {"verdict": "retrieved", "artifact": artifact, "period": tick, "challenge": task["challenge"]}

    verdict = review(evidence)
    if task["kind"] == "check":
        if (artifact != task["artifact"] or verdict == "unknown"
                or (verdict == "checked-rejection" and not task["pay_rejections"])):
            raise ValueError("review does not qualify")
    elif verdict != "valid" or decode(evidence)["answer"]["manifest"] != task["claim"]:
        raise ValueError("missing exact output for the requested claim")
    return {"verdict": verdict, "artifact": artifact}
