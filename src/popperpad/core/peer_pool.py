"""Weighted, public, single-runtime Peershare planning and service arithmetic.

Only shared jobs with a step threshold. A plan has no authority. Every
matching comes with independently checkable upper bounds on count and
value. No user-provided worker price is used for charging service.
"""
from __future__ import annotations

from bisect import bisect_left
from dataclasses import dataclass

from . import peer_plan
from .peer_codec import MAX_INT, principal_id, reference, uint
from .peer_exchange import MAX_ACTIVE
from .values import DeeplyImmutable

MAX_POINTS = MAX_INT // MAX_ACTIVE
Devices = tuple[tuple[str, int], ...]
Prices = tuple[tuple[str, int], ...]


@dataclass(frozen=True, slots=True)
class Need(DeeplyImmutable):
    job: str
    steps: int
    points: int

    def __post_init__(self) -> None:
        reference(self.job)
        uint(self.steps, 1 << 32, 1)
        uint(self.points, MAX_POINTS, 1)
        DeeplyImmutable.__post_init__(self)


@dataclass(frozen=True, slots=True)
class Allocation(DeeplyImmutable):
    plan: peer_plan.Plan
    worker_prices: Prices
    job_prices: Prices
    points: int


@dataclass(frozen=True, slots=True)
class Pick(DeeplyImmutable):
    assignments: tuple[tuple[str, str], ...]
    points: int
    cutoff: int


def _slots(devices: Devices, needs: tuple[Need, ...]) -> tuple[peer_plan.Slot, ...]:
    uint(len(devices), peer_plan.MAX_DEVICES, 1)
    uint(len(needs), MAX_ACTIVE)
    for key, steps in devices:
        principal_id(key)
        uint(steps, 1 << 32, 1)
    if len(dict(devices)) != len(devices) or len({n.job for n in needs}) != len(needs):
        raise ValueError("duplicate device or job")
    # In allocate_slots the final field is the ascending priority. Team
    # planning keeps its existing expiry order. Public requests have no lease.
    return tuple(peer_plan.Slot(n.job, None, n.steps, MAX_POINTS - n.points) for n in needs)


def _prices(prices: Prices, expected: set[str]) -> dict[str, int]:
    result = dict(prices)
    if len(result) != len(prices) or result.keys() != expected:
        raise ValueError("incomplete or duplicate prices")
    for value in result.values():
        uint(value, MAX_POINTS)
    return result


def verify(devices: Devices, needs: tuple[Need, ...], a: Allocation, limit: int) -> Pick:
    """Check both objectives and a requested prefix without repeating allocation."""
    uint(limit, peer_plan.MAX_DEVICES)
    slots = _slots(devices, needs)
    peer_plan.verify(devices, slots, a.plan)
    values = {n.job: n.points for n in needs}
    worker = _prices(a.worker_prices, set(dict(devices)))
    job = _prices(a.job_prices, set(values))
    ranked = sorted(a.plan.assignments, key=lambda pair: (-values[pair[1]], pair[1]))
    total = sum(values[j] for _, j in ranked)
    if total != uint(a.points) or total != sum(worker.values()) + sum(job.values()):
        raise ValueError("assignment value differs from price bound")

    # At most k edges can collect the cutoff. Only the excess over
    # the cutoff has to be covered by the reduced vertex prices.
    chosen = tuple(ranked[:limit])
    cutoff = values[chosen[-1][1]] if 0 < limit < len(ranked) else 0
    if limit == 0:
        cutoff = max(values.values(), default=0)
    upper = limit * cutoff + sum(max(0, u - cutoff) for u in worker.values())

    ordered = sorted((steps, worker[key]) for key, steps in devices)
    capacities = [n for n, _ in ordered]
    minimum = [u for _, u in ordered]
    for i in reversed(range(len(minimum) - 1)):
        minimum[i] = min(minimum[i], minimum[i+1])
    for n in needs:
        i = bisect_left(capacities, n.steps)
        if i < len(minimum):
            cheapest = minimum[i]
            if cheapest + job[n.job] < n.points:
                raise ValueError("price misses an eligible edge")
            upper += max(0, n.points - max(cutoff, cheapest))
    score = sum(values[j] for _, j in chosen)
    if score != upper:
        raise ValueError("prefix fails the quota bound")
    return Pick(chosen, score, cutoff)


def allocate(devices: Devices, needs: tuple[Need, ...]) -> Allocation:
    """One heap sweep and a reverse pass over intersecting eligibility intervals."""
    plan = peer_plan.allocate_slots(devices, _slots(devices, needs))
    matched = dict(plan.assignments)
    used = set(matched.values())
    ordered = sorted((steps, key) for key, steps in devices)
    caps = [step for step, _ in ordered]
    values = {n.job: n.points for n in needs}
    first = {n.job: bisect_left(caps, n.steps) for n in needs}

    # An unmatched job has zero price. Every device capable of doing it
    # must therefore carry at least its weight.
    floor = [0] * len(ordered)
    for n in needs:
        i = first[n.job]
        if i < len(ordered) and n.job not in used:
            floor[i] = max(floor[i], n.points)
    for i in range(1, len(floor)):
        floor[i] = max(floor[i], floor[i-1])

    # A job assigned at i also fit every earlier device back to first[j].
    # Give that whole interval one price so the assigned device is cheapest.
    left = len(ordered)
    price = 0
    worker = {}
    job = dict.fromkeys(values, 0)
    for i in reversed(range(len(ordered))):
        if i < left:
            left, price = i, floor[i]
        _, key = ordered[i]
        worker[key] = price
        if key in matched:
            j = matched[key]
            left = min(left, first[j])
            job[j] = values[j] - price
    a = Allocation(plan, tuple(sorted(worker.items())), tuple(sorted(job.items())),
                   sum(values[j] for j in used))
    verify(devices, needs, a, len(devices))
    return a


@dataclass(frozen=True, slots=True)
class Shares(DeeplyImmutable):
    awards: Prices
    retained: int


def apportion(provider: str, budget: int, completed: Prices) -> Shares:
    """Only a provider's own future service. Keep dust and the provider's share."""
    principal_id(provider)
    uint(budget)
    uint(len(completed), peer_plan.MAX_DEVICES)
    if len(dict(completed)) != len(completed):
        raise ValueError("duplicate participant")
    for key, value in completed:
        principal_id(key)
        uint(value, MAX_POINTS, 1)
    total = sum(n for _, n in completed)
    awards = []
    for key, n in sorted(completed):
        amount = budget * n // total
        if key != provider and amount:
            awards.append((key, amount))
    return Shares(tuple(awards), budget - sum(v for _, v in awards))
