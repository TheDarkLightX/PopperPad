"""Private compute projection of the existing full-copy authority log.

The projection is a disposable index. It is never an independent payment store.
Each writer fences its predecessor, and every read still prepares the next slot.
"""
from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass, field
from threading import Lock

from ..authority import ENTRY, Authority, Receipt, Writer, _Prefix
from ..core.codec import canonical_hash, canonical_json_bytes
from ..core.peer_codec import decode, principal_id, reference, topic, uint
from ..core.peer_exchange import (
    Command,
    Deal,
    Line,
    Member,
    Selection,
    Terms,
    View,
    account,
    authenticate,
    expired_orders,
    offered,
    running,
    select_order,
    step,
    transition_ref,
)
from ..core.result import Reject
from ..core.values import thaw_json


class _Rejected(ValueError):
    """A pure rejection leaves the projection unchanged."""


@dataclass
class _Book(_Prefix):
    owner: str = field(kw_only=True)
    upgraded: bool = False
    members: dict[str, Member] = field(default_factory=dict)
    orders: dict[str, Deal] = field(default_factory=dict)
    lines: dict[tuple[str, str], Line] = field(default_factory=dict)
    active: dict[str, str] = field(default_factory=dict)

    def member(self, actor: str) -> Member:
        return self.members.get(actor) or Member()

    def line(self, a: str, b: str) -> Line:
        return self.lines.get((min(a, b), max(a, b)), Line())

    def project(self, cmd: Command, now: int) -> View:
        deal = self.orders.get(cmd.job)
        buyer = deal.terms.order.actor if deal else cmd.actor
        other = deal.terms.worker if deal else cmd.person or cmd.body().get("worker")
        line = self.line(buyer, other) if isinstance(other, str) else Line()
        return View(self.head, self.epoch, now, len(self.active), self.member(cmd.actor),
                    self.member(buyer), self.member(cmd.person), self.credits.get(cmd.actor, 0),
                    self.credits.get(buyer, 0), line, deal, self.owner, self.credits.get(cmd.person, 0))

    def apply(self, cmd: Command, now: int, *, replay_v1: bool = False) -> tuple[dict, str]:
        if uint(now) < self.time:
            raise ValueError("clock regressed")
        view = self.project(cmd, now)
        plan = step(view, cmd, replay_v1=replay_v1)
        if isinstance(plan, Reject):
            raise _Rejected(plan.code)
        effect = transition_ref(view, cmd, plan)
        patch = plan.next_state
        for change in plan.effects:
            if self.credits.get(change.principal, 0) != change.before:
                raise ValueError("stale account")
            self.credits[change.principal] = change.after
        if patch.member:
            person, member = patch.member
            self.members[person] = member
        if patch.line:
            a, b, line = patch.line
            self.lines[min(a, b), max(a, b)] = line
        if patch.deal:
            self.orders[cmd.job] = patch.deal
            if patch.deal.active:
                self.active[cmd.job] = patch.deal.terms.topic
            else:
                self.active.pop(cmd.job, None)
        self.upgraded |= not replay_v1
        self.time = now
        return thaw_json(plan.receipt), effect


class PeerJournal(Authority):
    """Versioned opt-in journal, sharing the ballot, durability and recovery machinery."""

    def __init__(self, *args, clock: Callable[[], int], owner: str, **kwargs):
        super().__init__(*args, **kwargs)
        self.issuer = principal_id(self.science.scope)
        self.owner = principal_id(owner)
        if self.owner == self.issuer or self.issuer in self._credits:
            raise ValueError("service identity must be separate from owner and accounts")
        for person in self._credits:
            principal_id(person)
        uint(sum(self._credits.values()))
        self._config = canonical_hash("peer-genesis/1", [self.owner, self._config])
        self._clock = clock
        self._serial = Lock()
        self._projection: tuple[int, _Book] | None = None

    def _origin(self) -> _Book:
        return _Book(self._config, dict(self._credits), ancestors={self._config},
                     owner=self.owner, members={self.owner: Member("both")})

    def change(self, *args, **kwargs):
        raise ValueError("peer profile requires a signed command")

    def _replay(self, prefix: _Book, entry: dict) -> None:
        if type(entry["epoch"]) is not int or type(entry["payload"]) is not dict:
            raise ValueError("invalid peer journal framing")
        if entry["kind"] == "fence":
            if entry["intent"] is not None or entry["request"] is not None or entry["payload"].keys() != {"binding"}:
                raise ValueError("invalid writer fence")
            reference(entry["payload"]["binding"])
            super()._replay(prefix, entry)
            return
        data = entry["payload"]
        # The first published checkpoint used a receipt-only prefix. Preserve
        # its role-generation semantics. No new entry may revert the upgrade.
        legacy = entry["kind"] == "peer" and not prefix.upgraded
        fields = {"command", "now", "receipt"}
        if not legacy:
            if entry["kind"] != "peer/2":
                raise ValueError("different journal profile")
            fields.add("transition")
        if data.keys() != fields:
            raise ValueError("different journal profile")
        cmd = authenticate(canonical_json_bytes(data["command"]), self.issuer)
        if (cmd.intent != entry["intent"] or cmd.binding != entry["request"]
                or cmd.intent in prefix.intents):
            raise ValueError("invalid command binding")
        value, effect = prefix.apply(cmd, data["now"], replay_v1=legacy)
        if not legacy and effect != data["transition"]:
            raise ValueError("transition disagrees with replay")
        if canonical_json_bytes(value) != canonical_json_bytes(data["receipt"]):
            raise ValueError("receipt disagrees with replay")
        self._index(prefix, cmd, entry)

    @staticmethod
    def _index(book: _Book, cmd: Command, entry: dict) -> None:
        book.head = canonical_hash(ENTRY, entry)
        book.ancestors.add(book.head)
        book.intents[cmd.intent] = (cmd.binding, Receipt(book.head, entry["payload"]["receipt"]))

    def _acquire(self):
        # Move ownership out of the cache. Interrupted/partial transitions cannot
        # be reused. Fence, quorum and tail checks remain mandatory on every call.
        projection, self._projection = self._projection, None
        return self._read(resume=projection)

    def submit(self, writer: Writer, raw: bytes) -> Receipt:
        cmd = authenticate(raw, self.issuer)
        with self._serial:
            book, ballot = self._acquire()
            if book.epoch != writer.epoch or book.writer != writer.binding:
                raise ValueError("stale writer")
            now = uint(self._clock())
            if now < book.time:
                raise ValueError("clock regressed")
            old = book.intents.get(cmd.intent)
            if old:
                self._projection = (ballot.slot, book)
                if old[0] != cmd.binding:
                    raise ValueError("request id reused")
                return Receipt(old[1].head, decode(canonical_json_bytes(old[1].value)))
            if cmd.action == "account":
                self._projection = (ballot.slot, book)
                return Receipt(book.head, thaw_json(account(book.project(cmd, now), cmd)))
            try:
                value, effect = book.apply(cmd, now)
            except _Rejected:
                self._projection = (ballot.slot, book)
                raise
            data = {"command": decode(cmd.raw), "now": now, "receipt": value, "transition": effect}
            entry = self._entry(book, "peer/2", data, intent=cmd.intent, request=cmd.binding)
            self._store(ballot, entry)
            self._remember(ballot.slot, canonical_json_bytes(entry))
            self._index(book, cmd, entry)
            self._projection = (ballot.slot + 1, book)
            return Receipt(book.head, decode(canonical_json_bytes(value)))

    def _available(self, name: str, jobs: tuple[str, ...] | None = None) -> tuple[Terms, ...]:
        """Recheck either the entire topic or the requested keys at one fresh head."""
        topic(name)
        with self._serial:
            book, ballot = self._acquire()
            now = uint(self._clock())
            if now < book.time:
                raise ValueError("clock regressed")
            self._projection = (ballot.slot, book)
            matches = []
            for job in (book.active if jobs is None else jobs):
                if book.active.get(job) != name:
                    continue
                deal = book.orders[job]
                if offered(deal, book.member(deal.terms.order.actor), book.epoch, now):
                    matches.append(deal.terms)
            return tuple(matches)

    def lookup(self, name: str) -> tuple[str, ...]:
        return tuple(terms.order.job for terms in self._available(name))

    def offers(self, name: str, jobs: list[str]) -> list[dict]:
        if type(jobs) is not list or not 1 <= len(jobs) <= 6:
            raise ValueError("offer batch size")
        keys = tuple(reference(job) for job in jobs)
        if len(set(keys)) != len(keys):
            raise ValueError("duplicate job")
        available = {t.order.job: t.order for t in self._available(name, keys)}
        if any(job not in available for job in keys):
            raise ValueError("offers changed, refresh the plan")
        return [decode(available[job].raw) for job in keys]

    def select(self, selector: Selection) -> Command | None:
        return select_order(selector, self._available(selector.topic))

    def expired(self, limit: int) -> tuple[str, ...]:
        with self._serial:
            book, ballot = self._acquire()
            now = uint(self._clock())
            if now < book.time:
                raise ValueError("clock regressed")
            self._projection = (ballot.slot, book)
            return expired_orders(tuple(book.orders[job].terms for job in book.active), now, limit)

    def read_order(self, job: str) -> Deal:
        reference(job)
        with self._serial:
            book, ballot = self._acquire()
            self._projection = (ballot.slot, book)
            if job not in book.orders:
                raise ValueError("unknown order")
            return book.orders[job]

    def current(self, job: str, attempt: str) -> bool:
        reference(job)
        reference(attempt)
        with self._serial:
            book, ballot = self._acquire()
            self._projection = (ballot.slot, book)
            deal = book.orders.get(job)
            now = uint(self._clock())
            if not deal or not deal.lease or now < book.time:
                return False
            return running(deal, book.member(deal.terms.order.actor), book.member(deal.lease.worker),
                           book.epoch, now, attempt)
