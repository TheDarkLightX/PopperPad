"""Replay the complete small assignment panel with python -m tools.measure_pool."""
from __future__ import annotations

import json
from collections import Counter

from popperpad.core import peer_plan
from popperpad.core.peer_pool import Need, allocate, verify
from tools.pool_referee import attainable, cases, simple


def inputs(caps, jobs):
    devices = tuple((f"{i:064x}", cap) for i, cap in enumerate(caps))
    needs = tuple(Need(f"sha256:{i:064x}", step, weight) for i, (step, weight) in enumerate(jobs))
    return devices, needs


def measure():
    stats = Counter()
    for caps, jobs in cases():
        devices, needs = inputs(caps, jobs)
        a = allocate(devices, needs)
        expected = attainable(caps, jobs)
        for k, optimum in enumerate(expected):
            choice = verify(devices, needs, a, k)
            if (choice.points, len(choice.assignments)) != optimum:
                raise AssertionError((caps, jobs, k, optimum, choice))
            stats["queries"] += 1
        unweighted = peer_plan.allocate_slots(devices, tuple(
            peer_plan.Slot(n.job, None, n.steps, i) for i, n in enumerate(needs)))
        values = {n.job: n.points for n in needs}
        alternatives = {
            "unweighted": sum(values[j] for _, j in unweighted.assignments),
            "first_fit": simple(caps, jobs, False)[0],
            "largest_first": simple(caps, jobs, True)[0],
        }
        for name, score in alternatives.items():
            if score > a.points:
                raise AssertionError((caps, jobs, name, score, a.points))
            stats[name + ("_win" if a.points > score else "_tie")] += 1
        stats["panels"] += 1
    return dict(stats)


if __name__ == "__main__":
    print(json.dumps(measure(), sort_keys=True))
