"""Canonical rules for one publicly copied workload and independent local issuers.

Every reader receives bytes or immutable checked values. Validation of a
contribution, the right to promise service and consent to run are separate.
"""
from __future__ import annotations

from dataclasses import dataclass

from .codec import canonical_hash, canonical_json_bytes, sha256_bytes
from .peer_codec import decode, digest, principal_id, reference, signed, uint
from .peer_exchange import MAX_ACTIVE
from .peer_plan import MAX_DEVICES
from .peer_pool import (
    MAX_POINTS,
    Need,
    Pick,
    Prices,
    Shares,
    allocate,
    apportion,
    verify,
)
from .peer_reader import Problem, check_bundle, read_problem
from .peershare import subject
from .rank import _keys
from .values import DeeplyImmutable

PAGE = "popperpad/peershare/pool/1"
OFFER = "popperpad/peershare/offer/1"
VIEW = "popperpad/peershare/view/1"
RESULT = "popperpad/peershare/result/1"
TALLY = "popperpad/peershare/tally/1"
GRANT = "popperpad/peershare/grant/1"
REQUEST = "popperpad/peershare/redeem/1"
DELIVERY = "popperpad/peershare/delivery/1"


def _record(raw: bytes, domain: str, fields: set[str]) -> dict:
    obj = decode(raw)
    _keys(obj, fields | {"domain"}, domain)
    if obj["domain"] != domain:
        raise ValueError("different pool profile")
    return obj


def _pairs(values, maximum: int):
    if type(values) is not list or len(values) > maximum:
        raise ValueError("invalid pool list")
    for entry in values:
        if type(entry) is not list or len(entry) != 2:
            raise ValueError("expected a pool pair")
        yield entry[0], entry[1]


def _problem(raw: bytes, runtime: str) -> Problem:
    p = read_problem(raw)
    if p.scope != "popperpad/peershare/1" or p.runtime != runtime:
        raise ValueError("expected a public request with the local runtime")
    return p


@dataclass(frozen=True, slots=True)
class Page(DeeplyImmutable):
    pool: str
    slots: int
    runtime: str
    needs: tuple[Need, ...]
    questions: tuple[bytes, ...]

    def original(self, job: str) -> bytes:
        for n, raw in zip(self.needs, self.questions, strict=True):
            if n.job == job:
                return raw
        raise ValueError("unknown pool request")


def requirements(raw: bytes, pool: str) -> tuple[tuple[str, int], ...]:
    if sha256_bytes(raw) != reference(pool):
        raise ValueError("wrong pool ID")
    doc = _record(raw, PAGE, {"slots", "needs"})
    uint(doc["slots"], MAX_DEVICES, 1)
    values = tuple((reference(j), uint(v, MAX_POINTS, 1))
                   for j, v in _pairs(doc["needs"], MAX_ACTIVE))
    if not values or tuple(sorted(dict(values).items())) != values:
        raise ValueError("empty, duplicate or unordered needs")
    return values


def page(raw: bytes, pool: str, questions: tuple[bytes, ...], runtime: str) -> Page:
    entries = requirements(raw, pool)
    needs, seen = [], set()
    for (job, value), data in zip(entries, questions, strict=True):
        p = _problem(data, runtime)
        identity = subject(p)
        if p.claim != job or identity in seen:
            raise ValueError("different or repeated mathematical request")
        seen.add(identity)
        needs.append(Need(job, p.size, value))
    return Page(pool, decode(raw)["slots"], runtime, tuple(needs), questions)


@dataclass(frozen=True, slots=True)
class Offer(DeeplyImmutable):
    peer: str
    steps: int
    pledge: int


def offer(doc: dict, pool: str) -> Offer:
    key = signed(doc, OFFER, {"pool", "steps", "pledge"}, "peer")
    if doc["pool"] != pool:
        raise ValueError("offer for another pool")
    return Offer(key, uint(doc["steps"], 1 << 32, 1), uint(doc["pledge"]))


@dataclass(frozen=True, slots=True)
class View(DeeplyImmutable):
    pool: str
    ref: str
    offers: tuple[Offer, ...]
    pick: Pick

    def budget(self, key: str) -> int:
        for member in self.offers:
            if member.peer == key:
                return member.pledge
        raise ValueError("provider missing from this view")


def observe(work: Page, raw: bytes, expected: str | None = None) -> View:
    doc = _record(raw, VIEW, {"pool", "offers"})
    ref = sha256_bytes(raw)
    if expected is not None and ref != reference(expected):
        raise ValueError("different view")
    if doc["pool"] != work.pool or type(doc["offers"]) is not list:
        raise ValueError("different workload")
    uint(len(doc["offers"]), MAX_DEVICES)
    cards = tuple(offer(o, work.pool) for o in doc["offers"])
    keys = [c.peer for c in cards]
    if keys != sorted(set(keys)):
        raise ValueError("unordered or duplicate worker")
    pick = Pick((), 0, 0)
    if cards:
        devices = tuple((o.peer, o.steps) for o in cards)
        proof = allocate(devices, work.needs)
        pick = verify(devices, work.needs, proof, work.slots)
    return View(work.pool, ref, cards, pick)


def replay(parts: dict, original: bytes) -> str:
    """Independently recheck the exact question and mathematical answer."""
    _keys(parts, {"manifest", "science", "answer"}, "bundle")
    if canonical_json_bytes(parts["science"]) != original:
        raise ValueError("different original request")
    root = canonical_hash("bundle-manifest/v1", parts["manifest"])
    check_bundle(canonical_json_bytes(parts["manifest"]), original,
                 canonical_json_bytes(parts["answer"]), expected=root)
    return root


@dataclass(frozen=True, slots=True)
class Tally(DeeplyImmutable):
    view: str
    ref: str
    results: tuple[tuple[str, str], ...]
    completed: Prices


def tally(work: Page, view: View, replies: tuple[bytes, ...]) -> Tally:
    if view.pool != work.pool or len(replies) > len(view.pick.assignments):
        raise ValueError("wrong view or too many replies")
    values = {n.job: n.points for n in work.needs}
    remaining = dict(view.pick.assignments)
    results, completed = [], []
    for raw in replies:
        doc = decode(raw)
        key = signed(doc, RESULT, {"view", "job", "parts"}, "peer")
        job = reference(doc["job"])
        if doc["view"] != view.ref or remaining.pop(key, None) != job:
            raise ValueError("unassigned, duplicate or stale result")
        replay(doc["parts"], work.original(job))
        results.append((key, sha256_bytes(raw)))
        completed.append((key, values[job]))
    ordered = tuple(sorted(results))
    ref = digest({"domain": TALLY, "view": view.ref, "results": [list(i) for i in ordered]})
    return Tally(view.ref, ref, ordered, tuple(sorted(completed)))


def proposal(view: View, checked: Tally, provider: str) -> Shares:
    if checked.view != view.ref:
        raise ValueError("different result view")
    return apportion(provider, view.budget(provider), checked.completed)


def grant_body(view: View, checked: Tally, provider: str, expected: str) -> dict:
    if checked.ref != reference(expected):
        raise ValueError("tally changed")
    shares = proposal(view, checked, provider)
    if not shares.awards:
        raise ValueError("no service shares payable")
    return {"domain": GRANT, "provider": provider, "pool": view.pool, "view": view.ref,
            "tally": checked.ref, "results": [list(i) for i in checked.results],
            "awards": [list(i) for i in shares.awards], "retained": shares.retained}


def grant_inputs(raw: bytes, pool: str, provider: str) -> tuple[str, tuple[tuple[str, str], ...]]:
    """Authenticate before permitting even a bounded selection of local evidence."""
    doc = decode(raw)
    signed(doc, GRANT, {"pool", "view", "tally", "results", "awards", "retained"},
           "provider", principal_id(provider))
    if doc["pool"] != pool:
        raise ValueError("grant for another pool")
    entries = tuple((principal_id(k), reference(v)) for k, v in _pairs(doc["results"], MAX_DEVICES))
    return reference(doc["view"]), entries


@dataclass(frozen=True, slots=True)
class Grant(DeeplyImmutable):
    pool: str
    ref: str
    provider: str
    awards: Prices

    def credit(self, holder: str) -> int:
        return dict(self.awards).get(holder, 0)


def grant(raw: bytes, provider: str, view: View, checked: Tally) -> Grant:
    grant_inputs(raw, view.pool, provider)
    body = decode(raw)
    body.pop("signature")
    correct = grant_body(view, checked, provider, checked.ref)
    if canonical_json_bytes(body) != canonical_json_bytes(correct):
        raise ValueError("service grant differs from verified contributions")
    return Grant(view.pool, sha256_bytes(raw), provider, tuple((k, n) for k, n in correct["awards"]))


@dataclass(frozen=True, slots=True)
class Ticket(DeeplyImmutable):
    ref: str
    grant: str
    provider: str
    holder: str
    question: bytes
    request: str
    price: int


def ticket(raw: bytes, award: Grant, runtime: str) -> Ticket:
    doc = decode(raw)
    holder = signed(doc, REQUEST, {"grant", "provider", "question", "price"}, "holder")
    if doc["grant"] != award.ref or doc["provider"] != award.provider:
        raise ValueError("different service grant or provider")
    question = canonical_json_bytes(doc["question"])
    p = _problem(question, runtime)
    if uint(doc["price"]) != p.size or award.credit(holder) < p.size:
        raise ValueError("wrong step price or insufficient grant")
    # Identity excludes the signature. A second signature cannot create another spend.
    ref = digest({"domain": REQUEST, "grant": award.ref, "holder": holder, "request": p.claim})
    return Ticket(ref, award.ref, award.provider, holder, question, p.claim, p.size)


def debit(award: Grant, order: Ticket, spent: int) -> int:
    """The provider obtains spent from its own serialized, original journal."""
    if order.provider != award.provider or order.grant != award.ref:
        raise ValueError("different grant")
    credit = award.credit(order.holder)
    if uint(spent) + uint(order.price, 1 << 32, 1) > credit:
        raise ValueError("insufficient remaining service")
    return credit - spent - order.price


def delivery(raw: bytes, order: Ticket, award: Grant) -> tuple[str, int]:
    doc = decode(raw)
    signed(doc, DELIVERY, {"ticket", "parts", "price", "remaining"}, "provider", award.provider)
    if (order.grant != award.ref or order.provider != award.provider
            or doc["ticket"] != order.ref or uint(doc["price"]) != order.price):
        raise ValueError("different ticket or charge")
    remaining = uint(doc["remaining"], award.credit(order.holder) - order.price)
    return replay(doc["parts"], order.question), remaining


def provider_for(pledged: tuple[str, ...], selected: str | None) -> str:
    """An explicit key or the sole other provider from the saved signed view."""
    if selected is not None:
        if principal_id(selected) not in pledged:
            raise ValueError("provider did not pledge in the saved view")
        return selected
    if len(pledged) != 1:
        raise ValueError("expected a sole pledged provider, choose --provider explicitly")
    return principal_id(pledged[0])


def service_effect(credit: int, spent: int, price: int, *, original: bool, repeated: bool,
                   verified: bool) -> tuple[int, int]:
    """Local facts after validation. 0 refuses, 1 replays, 2 commits."""
    uint(credit)
    uint(spent)
    uint(price, 1 << 32)
    if any(type(flag) is not bool for flag in (original, repeated, verified)):
        raise ValueError("expected local decisions")
    if not (original and verified and spent <= credit):
        return 0, spent
    if repeated:
        return 1, spent
    if price == 0 or price > credit - spent:
        return 0, spent
    return 2, spent + price
