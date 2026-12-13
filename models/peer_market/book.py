"""Reference model of a fixed credit domain. Never loaded by the service.

All accepted inputs start at a locally pinned genesis and a coherent set of
unspent outputs. No private keys, clock, storage, discovery, workers or value
movement live here. The caller must supply a certified round and honest
voters must durably retain each lock *before* returning a signature.
The external-ledger experiment shares the service rules and uses a
separate opening domain. It can never use the group certificate path.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass

from popperpad.core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import decode, principal_id, reference, signed, uint
from popperpad.core.rank import _keys
from popperpad.core.values import DeeplyImmutable
from popperpad.core.verifier import verify_ed25519_signature

from . import init_terms
from .evidence import check_task, report

# Separate domains from one another, from payment systems and from the team API.
GENESIS = "popperpad/model/genesis/1"
COMMAND = "popperpad/model/command/1"
VOTE = "popperpad/model/vote/1"
RECEIVED = "popperpad/model/received/1"
OUTPUT = "popperpad/model/output/1"

Signature = tuple[str, bytes]


@dataclass(frozen=True, slots=True)
class Group(DeeplyImmutable):
    nonce: str
    members: tuple[str, ...]
    threshold: int
    faults: int
    grants: tuple[tuple[str, int], ...]

    @property
    def book(self) -> str:
        return canonical_hash(GENESIS, asdict(self))

    def validate(self) -> None:
        n = uint(len(self.members), 10, 2)
        reference(self.nonce)
        if tuple(sorted({principal_id(k) for k in self.members})) != self.members:
            raise ValueError("need distinct ordered voting positions")
        q, f = uint(self.threshold, n, 1), uint(self.faults, n - 1, 1)
        # Two equal partners deliberately accept a veto by either one.
        bilateral = (n, q, f) == (2, 2, 1)
        if 2*q <= n + f or (not bilateral and q + f > n):
            raise ValueError("insufficient intersection or insufficient available votes")
        _validate_grants(self.grants)


def _validate_grants(grants: tuple[tuple[str, int], ...]) -> None:
    uint(len(grants), 64, 1)
    uint(sum(uint(amount, minimum=1) for _, amount in grants))
    for owner, _ in grants:
        principal_id(owner)


@dataclass(frozen=True, slots=True)
class Contract(DeeplyImmutable):
    """Pinned external ledger model. No API or administrative access."""
    network: str
    address: str
    asset: str
    grants: tuple[tuple[str, int], ...]
    allow_init: bool = False

    @property
    def book(self) -> str:
        data = asdict(self)
        if data.pop("allow_init"):
            return canonical_hash("popperpad/model/external/genesis/2", [
                data, init_terms.CHECKER, init_terms.VERSION, init_terms.REVISION,
            ])
        # Never add a new service to the meaning of the original v1 ID.
        return canonical_hash("popperpad/model/external/genesis/1", data)

    def validate(self) -> None:
        if type(self.allow_init) is not bool:
            raise ValueError("unknown contract profile")
        for pin in (self.network, self.address, self.asset):
            reference(pin)
        _validate_grants(self.grants)


@dataclass(frozen=True, slots=True)
class Cell(DeeplyImmutable):
    key: str
    owner: str
    amount: int
    since: int
    offer: bytes | None = None


@dataclass(frozen=True, slots=True)
class State(DeeplyImmutable):
    group: Group | Contract
    unspent: tuple[Cell, ...]
    retired: frozenset[str] = frozenset()

    def funds(self, owner: str) -> int:
        return sum(c.amount for c in self.unspent if c.owner == owner and c.offer is None)

    @property
    def supply(self) -> int:
        return sum(c.amount for c in self.unspent)


def start(group: Group | Contract) -> State:
    if type(group) not in (Group, Contract):
        raise ValueError("unknown opening domain")
    group.validate()
    return State(group, tuple(Cell(canonical_hash(OUTPUT, [group.book, i]), who, amount, 0)
                              for i, (who, amount) in enumerate(group.grants)))


@dataclass(frozen=True, slots=True)
class Proposal(DeeplyImmutable):
    book: str
    source: str
    decision: str
    outputs: tuple[Cell, ...]

    @property
    def message(self) -> bytes:
        return canonical_json_bytes({"domain": VOTE, "book": self.book, "input": self.source,
                                     "decision": self.decision, "outputs": [output_id(c) for c in self.outputs]})


def output_id(cell: Cell) -> str:
    return canonical_hash(OUTPUT, [cell.key, cell.owner, cell.amount, cell.since,
                                   None if cell.offer is None else sha256_bytes(cell.offer)])


def acknowledgement(command: bytes) -> bytes:
    """Buyer attests to receipt of the exact signed, period-specific retrieval."""
    return canonical_json_bytes({"domain": RECEIVED, "command": sha256_bytes(command)})


def verifies(key: str, signature: bytes, message: bytes) -> bool:
    return verify_ed25519_signature(public_key=bytes.fromhex(principal_id(key)),
                                    signature=signature, message=message)


def _reserve(cell: Cell, buyer: str, body: dict, tick: int, child, allow_init: bool) -> tuple[Cell, ...]:
    if buyer != cell.owner or cell.offer is not None:
        raise ValueError("unavailable funds")
    _keys(body, {"task", "provider", "price", "until"}, "reserve")
    price = uint(body["price"], cell.amount, 1)
    until = uint(body["until"], minimum=tick + 1)
    if body["provider"] is not None and principal_id(body["provider"]) == buyer:
        raise ValueError("self payment")
    task = body["task"]
    check_task(task, allow_init=allow_init)
    if task["kind"] == "storage" and not tick < task["period"] < until:
        raise ValueError("retrieval outside contract")
    escrow = child(0, buyer, price, canonical_json_bytes(body))
    if price == cell.amount:
        return (escrow,)
    return escrow, child(1, buyer, cell.amount - price)


def _resolve(cell, actor, action, body, tick, command, evidence, received, local):
    if cell.offer is None:
        raise ValueError("missing escrow")
    offer = decode(cell.offer)
    if action == "refund":
        _keys(body, set(), "refund")
        if actor != cell.owner or tick < offer["until"] or evidence or received:
            raise ValueError("refund not authorized")
        return
    if action != "claim" or tick >= offer["until"] or actor == cell.owner:
        raise ValueError("ineligible or expired claim")
    if offer["provider"] is not None and actor != offer["provider"]:
        raise ValueError("wrong provider")
    task = offer["task"]
    if canonical_json_bytes(body) != canonical_json_bytes(report(task, evidence, tick, local=local)):
        raise ValueError("wrong report")
    if task["kind"] == "storage":
        if not verifies(cell.owner, received, acknowledgement(command)):
            raise ValueError("unconfirmed retrieval")
    elif received:
        raise ValueError("unexpected acknowledgement")


def propose(state: State, command: bytes, tick: int, evidence: bytes = b"", received: bytes = b"",
            *, local: init_terms.Observation | None = None) -> Proposal:
    """Evaluate one transaction with one consumed output and at most two new ones."""
    doc = decode(command)
    actor = signed(doc, COMMAND, {"book", "input", "tick", "action", "body"}, "actor")
    book = state.group.book
    if doc["book"] != book or uint(doc["tick"]) != uint(tick):
        raise ValueError("wrong group or round")
    key = reference(doc["input"])
    cell = next((c for c in state.unspent if c.key == key), None)
    if cell is None or tick < cell.since or key in state.retired:
        raise ValueError("spent, missing or future input")
    action, body = doc["action"], doc["body"]
    allow_init = type(state.group) is Contract and state.group.allow_init
    if local is not None and (not allow_init or action != "claim"):
        raise ValueError("unexpected local replay")
    # The command commits to the digest of delivered evidence. Neither certificate
    # ordering nor a different set of eligible voters can create a second output.
    decision = canonical_hash(COMMAND, {k: v for k, v in doc.items() if k != "signature"})

    def child(index: int, owner: str, amount: int, terms: bytes | None = None):
        return Cell(canonical_hash(OUTPUT, [book, key, decision, index]), owner, amount, tick, terms)

    if action == "reserve":
        if evidence or received:
            raise ValueError("unexpected service evidence")
        outputs = _reserve(cell, actor, body, tick, child, allow_init)
    else:
        _resolve(cell, actor, action, body, tick, command, evidence, received, local)
        outputs = (child(0, actor, cell.amount),)
    if sum(c.amount for c in outputs) != cell.amount:
        raise ValueError("supply changed")
    created = {c.key for c in outputs}
    if (len(created) != len(outputs) or not created.isdisjoint(state.retired)
            or any(c.key in created for c in state.unspent)):
        raise ValueError("output key already used")
    return Proposal(book, key, decision, outputs)


def lock(votes: tuple[Proposal, ...], proposal: Proposal) -> tuple[Proposal, ...]:
    """Pure projection of one voter's durable prior choices. No epoch reset."""
    for old in votes:
        if (old.book, old.source) == (proposal.book, proposal.source):
            if old != proposal:
                raise ValueError("already voted on this input")
            return votes
    return (*votes, proposal)


def certificate(group: Group, message: bytes, signatures: tuple[Signature, ...]) -> None:
    if type(group) is not Group:
        raise ValueError("wrong settlement profile")
    group.validate()
    if len(signatures) != group.threshold:
        raise ValueError("wrong quorum size")
    keys = tuple(key for key, _ in signatures)
    if keys != tuple(sorted(set(keys))) or not set(keys).issubset(group.members):
        raise ValueError("invalid roster positions")
    if not all(verifies(key, signature, message) for key, signature in signatures):
        raise ValueError("invalid certificate")


def apply(state: State, command: bytes, tick: int, signatures: tuple[Signature, ...],
          evidence: bytes = b"", received: bytes = b"") -> State:
    """Recompute from the original bytes and the recipient's own trusted state."""
    if type(state.group) is not Group:
        raise ValueError("wrong settlement profile")
    proposal = propose(state, command, tick, evidence, received)
    certificate(state.group, proposal.message, signatures)
    return _project(state, proposal)


def _project(state: State, proposal: Proposal) -> State:
    """Internal effect for an immediately recomputed proposal only."""
    remaining = (c for c in state.unspent if c.key != proposal.source)
    cells = tuple(sorted((*remaining, *proposal.outputs), key=lambda c: c.key))
    if len({c.key for c in cells}) != len(cells):
        raise ValueError("colliding output")
    if sum(c.amount for c in cells) != state.supply:
        raise ValueError("unbalanced transition")
    return State(state.group, cells, state.retired | {proposal.source})
