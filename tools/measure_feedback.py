"""Replay the frozen synthetic slot experiment with python -m tools.measure_feedback."""
from __future__ import annotations

import json
from itertools import product
from typing import NamedTuple

from models.peer_market import feedback as f
from tools.feedback_referee import oracle, trace

FIXED = ("fixed4", "fixed8", "track", "net", "mid", "deadband", "gompertz", "p", "pi", "pid", "minimax")


class Metrics(NamedTuple):
    score: int
    waiting: int
    idle: int
    movement: int
    final: int


def simulate(rule, events) -> Metrics:
    state = f.State()
    waiting = idle = movement = pending = 0
    ready, done = [], []
    for event in events:
        pending += event.arrivals
        ready.append(pending)
        age = event.age
        report = max(0, ready[-1-age] + event.error)
        r = f.Reading(report, age, event.bound, sum(done[len(done)-age:]), event.cap, event.hold)
        low, high = f.interval(r)
        new = f.advise(rule, state, r)
        x = new.level
        if not low <= pending <= high or not 0 <= x <= min(event.cap, state.level + 2):
            raise AssertionError("envelope failure")
        if (event.hold or age > 2) and new != f.State():
            raise AssertionError("stale state")
        done.append(min(pending, x, event.available))
        pending -= done[-1]
        waiting += pending
        idle += x - done[-1]
        movement += abs(x - state.level)
        state = new
    return Metrics(4 * waiting + 2 * idle + movement + 12 * pending, waiting, idle, movement, pending)


def evaluate(rule, panels) -> tuple[Metrics, ...]:
    return tuple(simulate(rule, samples) for samples in panels)


def total(rows) -> Metrics:
    return Metrics(*map(sum, zip(*rows)))


def training():
    panels = tuple(trace(seed, 48) for seed in range(8))
    words = {word: total(evaluate(word, panels)) for word in product(range(3), repeat=6)}
    fixed = {rule: total(evaluate(rule, panels)) for rule in FIXED}
    return words, fixed


def select(words):
    best = min(x.score for x in words.values())
    winners = [w for w, m in words.items() if m.score == best]
    return min(winners), best, len(winners)


def held_out(word):
    panels = tuple(trace(seed, 64) for seed in range(100, 124))
    observed = {name: evaluate(name, panels) for name in FIXED}
    observed["layered"] = evaluate(word, panels)
    return observed


def check_projection() -> int:
    count = 0
    for p, cap, low in product(range(9), range(9), range(13)):
        for high in range(low, 13):
            if f.minimax(p, cap, low, high) != oracle(p, cap, low, high):
                raise AssertionError((p, cap, low, high))
            count += 1
    return count


def summary(word, score, ways, fixed):
    observed = held_out(word)
    chosen = observed["layered"]
    return {
        "winner": word, "training_score": score, "ways": ways,
        "fixed_training": {k: m._asdict() for k, m in fixed.items()},
        "held_out": {k: total(rows)._asdict() for k, rows in observed.items()},
        "layered_win_tie_loss": {
            k: [sum((x.score > y.score) - (x.score < y.score) == sign
                    for x, y in zip(chosen, rows)) for sign in (-1, 0, 1)]
            for k, rows in observed.items()
        },
        "test_by_seed": {k: [x._asdict() for x in rows] for k, rows in observed.items()},
    }


if __name__ == "__main__":
    count = check_projection()
    words, fixed = training()
    print(json.dumps({"oracle": count, **summary(*select(words), fixed)}, sort_keys=True))
