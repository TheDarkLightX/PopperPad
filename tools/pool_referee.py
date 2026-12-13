"""Exponential referee for tiny public-workload examples. No production imports."""
from __future__ import annotations

from itertools import product


def cases():
    for n in range(1, 4):
        for caps in product((1, 2), repeat=n):
            for m in range(5):
                yield from ((caps, jobs) for jobs in product(((1, 1), (1, 2), (2, 1), (2, 2)), repeat=m))


def attainable(caps, jobs):
    """For every ceiling find independently the best value and the best count."""
    best = [(0, 0)] * (len(caps) + 1)
    for match in product(range(-1, len(jobs)), repeat=len(caps)):
        chosen = [job for job in match if job >= 0]
        if len(set(chosen)) != len(chosen):
            continue
        if any(job >= 0 and jobs[job][0] > cap for cap, job in zip(caps, match)):
            continue
        score = sum(jobs[job][1] for job in chosen)
        for k in range(len(chosen), len(best)):
            best[k] = max(best[k][0], score), max(best[k][1], len(chosen))
    return best


def simple(caps, jobs, by_need):
    """Common shortcuts. Input order or highest value first, take first fitting worker."""
    waiting = list(enumerate(jobs))
    if by_need:
        waiting.sort(key=lambda row: -row[1][1])
    available = list(caps)
    total = count = 0
    for _, (steps, points) in waiting:
        for i, cap in enumerate(available):
            if cap >= steps:
                total += points
                count += 1
                available[i] = 0
                break
    return total, count
