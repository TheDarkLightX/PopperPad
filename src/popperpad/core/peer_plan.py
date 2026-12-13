"""Certified, advisory matching for one publisher, runtime, profile, mode and minimum.

After filtering, eligible jobs are dedicated to a single key or available to
every device above a step threshold. A matching is a lower bound. A vertex
cover of the same size is an independently checkable upper bound.
"""
from __future__ import annotations

from dataclasses import dataclass
from heapq import heappop, heappush

from .peer_codec import principal_id, reference, uint
from .peer_exchange import MAX_ACTIVE, Selection, Terms
from .values import DeeplyImmutable

MAX_DEVICES = 64


@dataclass(frozen=True, slots=True)
class Slot(DeeplyImmutable):
    job: str
    target: str | None
    steps: int
    expires: int


@dataclass(frozen=True, slots=True)
class Plan(DeeplyImmutable):
    assignments: tuple[tuple[str, str], ...]
    cover_devices: tuple[str, ...]
    cover_jobs: tuple[str, ...]


def inputs(selectors: tuple[Selection, ...], offers: tuple[Terms, ...], now: int) -> tuple[Slot, ...]:
    if not 1 <= len(selectors) <= MAX_DEVICES or len(offers) > MAX_ACTIVE:
        raise ValueError("plan size")
    first = selectors[0]
    by_key = {s.worker: s for s in selectors}
    if len(by_key) != len(selectors):
        raise ValueError("duplicate device")
    for s in selectors:
        if (s.topic, s.publisher, s.mode, s.minimum, s.runtime, s.kind) != (
            first.topic, first.publisher, first.mode, first.minimum, first.runtime, first.kind
        ):
            raise ValueError("inconsistent selection")
    largest = max(selectors, key=lambda s: s.steps)
    slots = []
    for t in offers:
        s = largest if t.worker is None else by_key.get(t.worker)
        if s and s.matches(t) and t.order.issued <= now < t.order.expires:
            slots.append(Slot(t.order.binding, t.worker, t.problem.size, t.order.expires))
    return tuple(slots)


def verify(devices: tuple[tuple[str, int], ...], slots: tuple[Slot, ...], plan: Plan) -> None:
    """Check coverage and the matching without relying on the allocator's sweep."""
    capacities = dict(devices)
    offers = {s.job: s for s in slots}
    if len(capacities) != len(devices) or len(offers) != len(slots):
        raise ValueError("duplicate input")
    workers, jobs = set(plan.cover_devices), set(plan.cover_jobs)
    if not workers <= capacities.keys() or not jobs <= offers.keys():
        raise ValueError("unknown cover vertex")
    match = dict(plan.assignments)
    size = len(plan.assignments)
    if len(match) != size or len(set(match.values())) != size or len(workers) + len(jobs) != size:
        raise ValueError("matching and cover disagree")
    # An uncovered shared job has an uncovered edge exactly when the largest
    # uncovered device can run it. A dedicated job can only use its own key.
    uncovered = {key: n for key, n in devices if key not in workers}
    if uncovered:
        largest = max(uncovered.values())
        for slot in slots:
            if slot.job in jobs:
                continue
            capacity = largest if slot.target is None else uncovered.get(slot.target)
            if capacity is not None and slot.steps <= capacity:
                raise ValueError("uncovered edge")

    # Check the actual endpoints independently, even if the cover is valid.
    for worker, job in plan.assignments:
        slot = offers.get(job)
        capacity = capacities.get(worker)
        if (slot is None or capacity is None or slot.target not in (None, worker)
                or slot.steps > capacity):
            raise ValueError("ineligible assignment")


def allocate_slots(devices: tuple[tuple[str, int], ...], slots: tuple[Slot, ...]) -> Plan:
    if not 1 <= len(devices) <= MAX_DEVICES or len(slots) > MAX_ACTIVE:
        raise ValueError("plan size")
    capacities = {principal_id(key): uint(steps, 1 << 32, 1) for key, steps in devices}
    dedicated = {}
    shared = []
    for s in slots:
        uint(s.steps, 1 << 32, 1)
        rank = uint(s.expires), reference(s.job)
        if s.target is None:
            shared.append((s.steps, rank))
        elif s.steps <= capacities.get(principal_id(s.target), 0):
            dedicated[s.target] = min(rank, dedicated.get(s.target, rank))
    shared.sort()
    assignments = []
    ready = []
    cursor = threshold = 0
    for key, steps in sorted(devices, key=lambda item: (item[1], item[0])):
        if key in dedicated:
            assignments.append((key, dedicated[key][1]))
            continue
        while cursor < len(shared) and shared[cursor][0] <= steps:
            heappush(ready, shared[cursor][1])
            cursor += 1
        if ready:
            assignments.append((key, heappop(ready)[1]))
        else:
            # This device exhausted every shared job at or below its capacity.
            threshold = steps
    workers = tuple(sorted(k for k, n in devices if k in dedicated or n > threshold))
    jobs = tuple(job for n, (_, job) in shared if n <= threshold)
    plan = Plan(tuple(assignments), workers, jobs)
    verify(devices, slots, plan)
    return plan
