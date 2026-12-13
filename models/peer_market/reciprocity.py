"""Two consenting peers can account for services without issuing any tokens.

An outstanding obligation is local to the pair and unsecured. Both must
remember the original head and never sign two successors to the same head.
"""

from __future__ import annotations

from dataclasses import dataclass

from popperpad.core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import MAX_INT, principal_id, reference, uint
from popperpad.core.values import DeeplyImmutable

from .book import verifies
from .evidence import report


@dataclass(frozen=True, slots=True)
class Line(DeeplyImmutable):
    left: str
    right: str
    left_limit: int
    right_limit: int
    head: str
    since: int = 0
    # Positive means that left owes right. Negative means the reverse.
    net: int = 0


def start(left: str, right: str, left_limit: int, right_limit: int, nonce: str) -> Line:
    if principal_id(left) >= principal_id(right):
        raise ValueError("two distinct ordered keys required")
    genesis = canonical_hash("popperpad/model/line/1", [
        left, right, uint(left_limit), uint(right_limit), reference(nonce)])
    return Line(left, right, left_limit, right_limit, genesis)


def offer(line: Line, buyer: str, price: int, tick: int, task: dict, evidence: bytes) -> tuple[bytes, int]:
    if buyer not in (line.left, line.right) or uint(tick) < line.since:
        raise ValueError("wrong party or round")
    delta = uint(price, MAX_INT, 1)
    after = line.net + (delta if buyer == line.left else -delta)
    if not -line.right_limit <= after <= line.left_limit:
        raise ValueError("exposure limit")
    message = canonical_json_bytes({
        "domain": "popperpad/model/barter/1", "prior": line.head, "buyer": buyer,
        "price": price, "tick": tick, "task": task, "report": report(task, evidence, tick), "net": after,
    })
    return message, after


def accept(line: Line, buyer: str, price: int, tick: int, task: dict, evidence: bytes,
           left_signature: bytes, right_signature: bytes) -> Line:
    message, after = offer(line, buyer, price, tick, task, evidence)
    if not (verifies(line.left, left_signature, message) and verifies(line.right, right_signature, message)):
        raise ValueError("need both signatures on this successor")
    return Line(line.left, line.right, line.left_limit, line.right_limit, sha256_bytes(message), tick, after)
