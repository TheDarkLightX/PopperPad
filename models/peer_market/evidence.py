"""Isolated experiment. Evidence decisions have no network or ledger authority."""

from __future__ import annotations

from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import MAX_FRAME, decode, reference, uint
from popperpad.core.peer_reader import MAX_RECORD, READER_POLICY, WORD, check_answer, read_problem, result_for
from popperpad.core.rank import _keys

RETRIEVAL = "popperpad/model/retrieval/1"


def review(candidate: bytes) -> str:
    """An anonymous, fee-free review of a signed claim and proposed answer.

    A decisive rejection requires a well-formed square witness with a
    demonstrably wrong sum. Failure to verify alone carries no such meaning.
    """
    try:
        doc = decode(candidate, limit=3 * MAX_RECORD)
        _keys(doc, {"science", "answer"}, "review")
        problem = read_problem(canonical_json_bytes(doc["science"]))
        answer = doc["answer"]
        raw = canonical_json_bytes(answer)
        if len(raw) > MAX_RECORD:
            return "unknown"
        if problem.operation == "two-squares":
            pair = answer["output"]["witness"]
            if type(pair) is not list or len(pair) != 2:
                return "unknown"
            a, b = (uint(v, WORD) for v in pair)
            if a > b or raw != canonical_json_bytes(result_for(problem, pair)):
                return "unknown"
            if a*a + b*b != problem.target:
                return "checked-rejection"
        check_answer(problem, doc["science"], answer)
    except (ValueError, KeyError, TypeError):
        return "unknown"
    return "valid"


def check_task(task: dict) -> None:
    """The offer pins a specific service, target and verification policy."""
    if type(task) is not dict:
        raise ValueError("missing task")
    kind = task.get("kind")
    if kind == "check":
        _keys(task, {"kind", "artifact", "checker", "pay_rejections"}, "review")
        reference(task["artifact"])
        if type(task["pay_rejections"]) is not bool or task["checker"] != READER_POLICY:
            raise ValueError("unknown review policy")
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


def report(task: dict, evidence: bytes, tick: int) -> dict:
    """Derive the decisive report from bytes, never from the seller's assertion."""
    check_task(task)
    uint(tick)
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
