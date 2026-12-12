"""Pure state transitions for a private issuer's compute orders.

Only accepted patches enter the existing authority journal. An order is identified
by its complete signed publication. A grant covers that one order, worker, budget
and writer epoch. Exposures never cross issuers or pairs of principals.
"""
from __future__ import annotations

from dataclasses import dataclass, replace
from typing import Any

from .codec import canonical_hash, canonical_json_bytes, sha256_bytes
from .peer_codec import (
    MAX_INT,
    decode,
    digest,
    principal_id,
    reference,
    signed,
    topic,
    uint,
)
from .peer_reader import Problem, check_answer, read_problem
from .rank import _keys
from .result import Accept, Reject
from .values import DeeplyImmutable, FrozenDict, JsonValue, freeze_json

COMMAND = "popperpad/peer-command/1"
MAX_ORDER_AGE = 7 * 86400
MAX_LEASE = 3600
MAX_COMMAND_AGE = 300
MAX_ACTIVE = 512
MODES = ("gift", "credit", "barter")


@dataclass(frozen=True, slots=True)
class Command(DeeplyImmutable):
    raw: bytes
    issuer: str
    actor: str
    nonce: str
    action: str
    issued: int
    expires: int
    job: str | None
    person: str | None

    @property
    def intent(self) -> str:
        return canonical_hash("peer-intent/1", [self.issuer, self.actor, self.nonce])

    @property
    def binding(self) -> str:
        return sha256_bytes(self.raw)

    def body(self) -> dict[str, Any]:
        return decode(self.raw)["body"]


def authenticate(raw: bytes, issuer: str) -> Command:
    obj = decode(raw, limit=8192)
    actor = signed(obj, COMMAND, {"issuer", "nonce", "action", "issued", "expires", "body"}, "actor")
    if obj["issuer"] != principal_id(issuer):
        raise ValueError("wrong issuer")
    if actor == issuer:
        raise ValueError("service keys cannot issue user commands")
    nonce = principal_id(obj["nonce"])
    action, body = obj["action"], obj["body"]
    issued, expires = uint(obj["issued"]), uint(obj["expires"], 253402300799)  # UTC through year 9999.
    if not 0 < expires - issued <= (MAX_ORDER_AGE if action == "post" else MAX_COMMAND_AGE):
        raise ValueError("invalid validity window")
    if type(action) is not str or type(body) is not dict:
        raise ValueError("invalid command")
    person = job = None
    if action == "role":
        _keys(body, {"person", "role"}, "membership")
        person = principal_id(body["person"])
        if body["role"] not in ("none", "worker", "requester", "both"):
            raise ValueError("invalid role")
    elif action == "allocate":
        _keys(body, {"person", "amount"}, "allocation")
        person = principal_id(body["person"])
        uint(body["amount"], minimum=1)
    elif action == "post":
        _keys(body, {"record", "mode", "amount", "worker", "topic"}, "compute order")
        job = sha256_bytes(raw)
    else:
        fields = {
            "claim": {"mode", "amount", "limit", "caps"},
            "start": {"attempt"}, "finish": {"attempt", "answer"},
            "release": {"attempt"}, "cancel": set(), "expire": set(),
            "account": {"other"},
        }
        if action not in fields:
            raise ValueError("unknown command")
        if action == "account":
            _keys(body, fields[action], action)
            person = principal_id(body["other"])
        else:
            _keys(body, fields[action] | {"job"}, action)
            job = reference(body["job"])
    return Command(raw, issuer, actor, nonce, action, issued, expires, job, person)


@dataclass(frozen=True, slots=True)
class Terms(DeeplyImmutable):
    order: Command
    problem: Problem
    mode: str
    amount: int
    worker: str | None
    topic: str


def inspect_order(order: Command) -> Terms:
    if order.action != "post":
        raise ValueError("expected signed publication")
    body = order.body()
    problem = read_problem(canonical_json_bytes(body["record"]))
    if problem.scope != order.issuer or problem.author != order.actor:
        raise ValueError("publisher mismatch")
    mode, amount, worker = body["mode"], uint(body["amount"]), body["worker"]
    if mode not in MODES or (mode == "gift") != (amount == 0):
        raise ValueError("wrong exchange terms")
    if worker is not None and principal_id(worker) in (order.actor, order.issuer):
        raise ValueError("invalid counterparty")
    if mode == "barter" and worker is None:
        raise ValueError("barter needs a counterparty")
    return Terms(order, problem, mode, amount, worker, topic(body["topic"]))


@dataclass(frozen=True, slots=True)
class Caps(DeeplyImmutable):
    steps: int
    cpu_seconds: int
    memory_bytes: int
    wall_seconds: int
    network_bytes: int = 1 << 20

    def __post_init__(self) -> None:
        uint(self.steps, 1 << 32, 1)
        uint(self.cpu_seconds, MAX_LEASE, 1)
        uint(self.wall_seconds, MAX_LEASE, self.cpu_seconds)
        uint(self.memory_bytes, 1 << 30, 32 << 20)
        uint(self.network_bytes, 64 << 20, 1)
        DeeplyImmutable.__post_init__(self)

    @classmethod
    def parse(cls, body: dict) -> Caps:
        _keys(body, {"steps", "cpu_seconds", "memory_bytes", "wall_seconds", "network_bytes"}, "caps")
        return cls(**body)


@dataclass(frozen=True, slots=True)
class Member(DeeplyImmutable):
    role: str = "none"
    generation: int = 0

    @property
    def work(self) -> bool:
        return self.role in ("worker", "both")

    @property
    def post(self) -> bool:
        return self.role in ("requester", "both")


@dataclass(frozen=True, slots=True)
class Lease(DeeplyImmutable):
    attempt: str
    worker: str
    expires: int
    epoch: int
    generation: int
    started: bool
    limit: int
    consent: str


@dataclass(frozen=True, slots=True)
class Deal(DeeplyImmutable):
    terms: Terms
    generation: int
    phase: str = "open"
    lease: Lease | None = None
    answer: bytes | None = None

    @property
    def active(self) -> bool:
        return self.phase in ("open", "leased", "running")


@dataclass(frozen=True, slots=True)
class Line(DeeplyImmutable):
    # Positive means the lexicographically smaller key owes the larger key.
    net: int = 0
    pending: str | None = None

    def debt(self, buyer: str, worker: str) -> int:
        return self.net if buyer < worker else -self.net


@dataclass(frozen=True, slots=True)
class View(DeeplyImmutable):
    """One coherent projection acquired at head. Keys are determined by the signed command."""
    head: str
    epoch: int
    now: int
    active: int
    actor: Member
    buyer: Member
    person: Member
    actor_credit: int
    buyer_credit: int
    line: Line
    deal: Deal | None
    owner: str
    person_credit: int


@dataclass(frozen=True, slots=True)
class Patch(DeeplyImmutable):
    deal: Deal | None = None
    member: tuple[str, Member] | None = None
    line: tuple[str, str, Line] | None = None


@dataclass(frozen=True, slots=True)
class Balance(DeeplyImmutable):
    principal: str
    before: int
    after: int


Decision = Accept[Patch, Balance, FrozenDict[JsonValue]] | Reject


@dataclass(frozen=True, slots=True)
class Selection(DeeplyImmutable):
    """One deliberately narrow standing request, scoped to a topic and publisher."""
    topic: str
    publisher: str
    worker: str
    mode: str
    minimum: int
    runtime: str
    steps: int
    kind: str

    def __post_init__(self):
        topic(self.topic)
        principal_id(self.publisher)
        principal_id(self.worker)
        reference(self.runtime)
        uint(self.steps, 1 << 32, 1)
        uint(self.minimum)
        if (self.publisher == self.worker or self.mode not in MODES or (self.mode == "gift" and self.minimum)
                or self.kind not in ("rank", "squares")):
            raise ValueError("invalid work selection")
        DeeplyImmutable.__post_init__(self)

    @classmethod
    def parse(cls, obj: dict) -> Selection:
        _keys(obj, {"topic", "publisher", "worker", "mode", "minimum", "runtime", "steps", "kind"}, "selection")
        return cls(**obj)

    def matches(self, terms: Terms) -> bool:
        return (
            terms.topic == self.topic and terms.order.actor == self.publisher
            and terms.worker in (None, self.worker)
            and terms.mode == self.mode and terms.amount >= self.minimum
            and terms.problem.runtime == self.runtime and terms.problem.size <= self.steps
            and (terms.problem.operation == "two-squares") == (self.kind == "squares")
        )


def select_order(selector: Selection, candidates: tuple[Terms, ...]) -> Command | None:
    """Earliest expiry, then oldest publication, then canonical ID. Never reserve on a read."""
    orders = (t.order for t in candidates if selector.matches(t))
    return min(orders, key=lambda o: (o.expires, o.issued, o.job), default=None)


def expired_orders(orders: tuple[Terms, ...], now: int, limit: int) -> tuple[str, ...]:
    """Candidates for ordinary signed expiry. Eligibility is checked again on the write."""
    uint(limit, MAX_ACTIVE, 1)
    expired = sorted((t.order.expires, t.order.job) for t in orders if t.order.expires <= now)
    return tuple(job for _, job in expired[:limit])


def offered(deal: Deal, buyer: Member, epoch: int, now: int) -> bool:
    """Only an eligible, currently claimable order belongs in discovery."""
    order, lease = deal.terms.order, deal.lease
    return (
        deal.active and buyer.post and buyer.generation == deal.generation
        and order.issued <= now < order.expires
        and (lease is None or lease.epoch != epoch or now >= lease.expires)
    )


def running(deal: Deal, buyer: Member, worker: Member, epoch: int, now: int, attempt: str) -> bool:
    """A live precondition for each bounded work period, never authority to settle."""
    order, lease = deal.terms.order, deal.lease
    return (
        deal.phase == "running" and lease is not None and lease.started and lease.attempt == attempt
        and lease.epoch == epoch and order.issued <= now < min(lease.expires, order.expires)
        and worker.work and worker.generation == lease.generation
        and buyer.post and buyer.generation == deal.generation
    )


def account(view: View, cmd: Command) -> FrozenDict[JsonValue]:
    """An authenticated actor may see its own balance and one bilateral line."""
    if cmd.action != "account" or cmd.person is None or not cmd.issued <= view.now < cmd.expires:
        raise ValueError("stale account request")
    debt = view.line.debt(cmd.actor, cmd.person)
    return freeze_json({"credit": view.actor_credit, "owe": max(0, debt),
                        "owed": max(0, -debt), "role": view.actor.role})


def can_work(terms: Terms, *, who: str, mode: str, minimum: int, limit: int,
             caps: Caps, runtime: str, now: int) -> None:
    """Check local consent before presenting a signed claim to the issuer."""
    uint(minimum)
    uint(limit)
    if (mode not in MODES or mode != terms.mode or terms.amount < minimum
            or (mode == "gift" and minimum) or (mode != "barter" and limit)
            or terms.worker not in (None, who) or who == terms.order.actor):
        raise ValueError("order outside worker terms")
    if (terms.problem.runtime != runtime or terms.problem.size > caps.steps
            or not terms.order.issued <= now < terms.order.expires):
        raise ValueError("runtime, step limit or window mismatch")


def _ok(patch: Patch, effects: tuple[Balance, ...] = (), **receipt: Any) -> Decision:
    return Accept(patch, effects, freeze_json(receipt))


def _post(v: View, cmd: Command) -> Decision:
    if not v.actor.post or v.active >= MAX_ACTIVE or v.deal is not None:
        return Reject("post_refused")
    terms = inspect_order(cmd)
    effects = ()
    line = None
    if terms.mode == "credit":
        if v.actor_credit < terms.amount:
            return Reject("insufficient_credit")
        effects = (Balance(cmd.actor, v.actor_credit, v.actor_credit - terms.amount),)
    elif terms.mode == "barter":
        if v.line.pending is not None:
            return Reject("pair_busy")
        line = (cmd.actor, terms.worker, replace(v.line, pending=cmd.job))
    deal = Deal(terms, v.actor.generation)
    return _ok(Patch(deal, line=line), effects, job=cmd.job, phase="open")


def _close(v: View, cmd: Command, deal: Deal) -> Decision:
    order = deal.terms.order
    if cmd.action == "expire":
        if v.now < order.expires:
            return Reject("not_expired")
        phase = "expired"
    else:
        if cmd.actor not in (v.owner, order.actor, deal.terms.worker):
            return Reject("not_participant")
        if deal.lease and deal.lease.epoch == v.epoch and v.now < min(deal.lease.expires, order.expires):
            return Reject("lease_live")
        phase = "cancelled"
    effects = ()
    line = None
    if deal.terms.mode == "credit":
        after = uint(v.buyer_credit + deal.terms.amount)
        effects = (Balance(order.actor, v.buyer_credit, after),)
    if deal.terms.mode == "barter":
        line = (order.actor, deal.terms.worker, replace(v.line, pending=None))
    return _ok(Patch(replace(deal, phase=phase, lease=None), line=line), effects,
               job=cmd.job, phase=phase)


def _claim(v: View, cmd: Command, deal: Deal) -> Decision:
    terms, body = deal.terms, cmd.body()
    if deal.lease and deal.lease.epoch == v.epoch and v.now < deal.lease.expires:
        return Reject("lease_live")
    if terms.mode != body["mode"] or terms.amount != uint(body["amount"]):
        return Reject("terms_changed")
    caps = Caps.parse(body["caps"])
    if caps.steps < terms.problem.size:
        return Reject("steps_exceeded")
    limit = uint(body["limit"])
    if terms.mode == "barter":
        if v.line.debt(terms.order.actor, cmd.actor) + terms.amount > limit:
            return Reject("debt_limit")
    elif limit:
        return Reject("unexpected_barter_limit")
    until = min(terms.order.expires, v.now + caps.wall_seconds)
    attempt = canonical_hash("peer-attempt/1", [v.head, cmd.binding, v.epoch])
    lease = Lease(attempt, cmd.actor, until, v.epoch, v.actor.generation, False, limit, cmd.binding)
    return _ok(Patch(replace(deal, lease=lease, phase="leased")), job=cmd.job, phase="leased",
               worker=cmd.actor, attempt=attempt, consent=cmd.binding, epoch=v.epoch, expires=until)


def _finish(v: View, cmd: Command, deal: Deal, lease: Lease) -> Decision:
    terms = deal.terms
    answer = cmd.body()["answer"]
    check_answer(terms.problem, terms.order.body()["record"], answer)
    effects = ()
    line = None
    if terms.mode == "credit":
        after = uint(v.actor_credit + terms.amount)
        effects = (Balance(cmd.actor, v.actor_credit, after),)
    if terms.mode == "barter":
        buyer = terms.order.actor
        debt = v.line.debt(buyer, cmd.actor) + terms.amount
        if debt > lease.limit or abs(debt) > MAX_INT:
            return Reject("debt_limit")
        line = (buyer, cmd.actor, Line(debt if buyer < cmd.actor else -debt))
    result = replace(deal, phase="complete", answer=canonical_json_bytes(answer))
    return _ok(Patch(result, line=line), effects, job=cmd.job, phase="complete",
               worker=cmd.actor, attempt=lease.attempt, answer=digest(answer),
               mode=terms.mode, amount=terms.amount)


def _step(v: View, cmd: Command, *, replay_v1: bool = False) -> Decision:
    if not cmd.issued <= v.now < cmd.expires:
        return Reject("stale_command")
    if cmd.action == "role":
        if cmd.actor != v.owner or cmd.person in (cmd.issuer, v.owner):
            return Reject("owner_required")
        role = cmd.body()["role"]
        if not replay_v1 and v.person.role == role:
            return _ok(Patch(), person=cmd.person, role=role)
        member = Member(role, v.person.generation + 1)
        return _ok(Patch(member=(cmd.person, member)), person=cmd.person, role=member.role)
    if cmd.action == "allocate":
        if cmd.actor != v.owner:
            return Reject("owner_required")
        if cmd.person in (v.owner, cmd.issuer, None) or not v.person.post:
            return Reject("requester_required")
        amount = cmd.body()["amount"]
        if v.actor_credit < amount:
            return Reject("insufficient_credit")
        effects = (Balance(v.owner, v.actor_credit, v.actor_credit - amount),
                   Balance(cmd.person, v.person_credit, uint(v.person_credit + amount)))
        return _ok(Patch(), effects, person=cmd.person, amount=amount)
    if cmd.action == "post":
        return _post(v, cmd)
    deal = v.deal
    if deal is None or not deal.active:
        return Reject("unknown_or_closed")
    terms, lease = deal.terms, deal.lease
    order = terms.order
    if cmd.job != order.binding or (terms.mode == "barter" and v.line.pending != cmd.job):
        return Reject("wrong_subject")
    if cmd.action in ("cancel", "expire"):
        return _close(v, cmd, deal)
    if not v.buyer.post or deal.generation != v.buyer.generation or v.now >= order.expires:
        return Reject("offer_inactive")
    if (not v.actor.work or cmd.actor == order.actor
            or terms.worker not in (None, cmd.actor)):
        return Reject("worker_refused")
    if cmd.action == "claim":
        return _claim(v, cmd, deal)
    if (lease is None or lease.worker != cmd.actor or lease.attempt != cmd.body()["attempt"]
            or lease.epoch != v.epoch or lease.generation != v.actor.generation or v.now >= lease.expires):
        return Reject("stale_grant")
    if cmd.action == "release":
        return _ok(Patch(replace(deal, phase="open", lease=None)), job=cmd.job, phase="open")
    if cmd.action == "start" and not lease.started:
        running = replace(deal, phase="running", lease=replace(lease, started=True))
        return _ok(Patch(running), job=cmd.job, phase="running", attempt=lease.attempt,
                   worker=cmd.actor, consent=lease.consent, expires=lease.expires)
    if cmd.action == "finish" and lease.started:
        return _finish(v, cmd, deal, lease)
    return Reject("wrong_phase")


def step(view: View, command: Command, *, replay_v1: bool = False) -> Decision:
    """Apply an authenticated command to the exact issuer snapshot or reject without effects."""
    try:
        return _step(view, command, replay_v1=replay_v1)
    except (ValueError, TypeError, KeyError, OverflowError):
        return Reject("invalid_evidence")


def transition_ref(v: View, cmd: Command, plan: Accept[Patch, Balance, FrozenDict[JsonValue]]) -> str:
    """Commit the exact write set. Command and predecessor identify its read snapshot."""
    patch = plan.next_state
    member = line = job = None
    if patch.member is not None:
        who, membership = patch.member
        member = (who, membership.role, membership.generation)
    if patch.line is not None:
        a, b, pair = patch.line
        line = (min(a, b), max(a, b), pair.net, pair.pending)
    if patch.deal is not None:
        deal, lease = patch.deal, patch.deal.lease
        grant = None if lease is None else (
            lease.attempt, lease.worker, lease.expires, lease.epoch, lease.generation,
            lease.started, lease.limit, lease.consent,
        )
        job = (deal.terms.order.binding, deal.generation, deal.phase, grant,
               None if deal.answer is None else sha256_bytes(deal.answer))
    return canonical_hash("peer-transition/1", {
        "predecessor": v.head, "epoch": v.epoch, "now": v.now, "command": cmd.binding,
        "member": member, "line": line, "job": job,
        "balances": tuple((entry.principal, entry.before, entry.after) for entry in plan.effects),
        "receipt": plan.receipt,
    })
