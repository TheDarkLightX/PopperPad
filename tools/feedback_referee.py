"""Independent, finite referee for a local slot recommendation experiment.

A tick is an abstract unit. No worker runs and no observations come from a host.
"""
from __future__ import annotations

from typing import NamedTuple


class Sample(NamedTuple):
    arrivals: int
    age: int
    error: int
    bound: int
    cap: int
    available: int
    hold: bool


def trace(seed: int, size: int) -> tuple[Sample, ...]:
    """The same disturbances and owner decisions for every contender."""
    state = seed

    def draw(choices):
        nonlocal state
        state = (1664525 * state + 1013904223) % (1 << 32)
        return (state * choices) >> 32

    result = []
    scenario = seed % 8
    for t in range(size):
        batch = draw(9)
        age = min(t, draw(3))
        bound = draw(2)
        error = draw(2 * bound + 1) - bound
        cap, available, hold = 8, 8, False
        if scenario == 0:
            batch, age, error, bound = (0, 2, 6, 0)[4 * t // size], 0, 0, 0
        elif scenario == 1:
            batch = (8, 0)[t % 2]
        elif scenario == 2:
            batch = 8 if t % 12 < 4 else 0
            age = min(t, 2)
        elif scenario == 3:
            cap = (8, 2, 0, 8)[t // 5 % 4]
        elif scenario == 4:
            hold, available = t % 11 == 0, draw(9)
        elif scenario == 5:
            age = min(t, draw(5))
            batch //= 2
        elif scenario == 6:
            batch = draw(2) if t % 10 else 6
        else:
            batch = 7 + draw(2)
        result.append(Sample(batch, age, error, bound, cap, available, hold))
    return tuple(result)


def cost(demand: int, n: int, previous: int) -> int:
    return 4 * max(demand - n, 0) + 2 * max(n - demand, 0) + abs(n - previous)


def oracle(previous: int, cap: int, low: int, high: int) -> tuple[int, int]:
    """Enumerate every legal action and every possible observation, including interiors."""
    feasible = {min(cap, x) for x in range(previous - 2, previous + 3) if x >= 0}
    scenarios = range(low, high + 1)
    best = [min(cost(d, x, previous) for x in feasible) for d in scenarios]
    regret, _, chosen = min(
        (max(cost(d, x, previous) - v for d, v in zip(scenarios, best)),
         abs(x - previous), x)
        for x in feasible
    )
    return chosen, regret
