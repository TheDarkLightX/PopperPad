"""Pure slot advice for a hypothetical pool. No access to controls or settlement.

Every action, including a learned one, passes through the same owner envelope.
Only the recommendation is modeled. A slot is never a permit to start a job.
"""
from __future__ import annotations

from typing import NamedTuple

STEP = 2
MAX_AGE = 2
# Round 8 exp(-exp(-(r-3)/2)) once on 0..8. For r >= 9 it rounds to 8.
CURVE = (0, 1, 2, 3, 4, 6, 6, 7, 7, 8)


class State(NamedTuple):
    level: int = 0
    error: int = 0
    earlier: int = 0


class Reading(NamedTuple):
    report: int
    age: int
    uncertainty: int
    completed: int
    cap: int
    hold: bool = False


def clamp(x: int, lo: int, hi: int) -> int:
    return min(max(x, lo), hi)


def envelope(previous: int, cap: int) -> tuple[int, int]:
    return min(cap, max(0, previous - STEP)), min(cap, previous + STEP)


def interval(r: Reading) -> tuple[int, int]:
    """Honest queues, error <= uncertainty, 0..8 new arrivals per elapsed tick."""
    net = r.report - r.completed
    return max(0, net - r.uncertainty), max(0, net + r.uncertainty + 8 * r.age)


def worst(x: int, p: int, left: int, right: int) -> int:
    """Maximum one-step regret for left <= x <= right, using projected demand."""
    return abs(x - p) + max(2 * (x - left) - abs(left - p),
                            4 * (right - x) - abs(right - p))


def minimax(p: int, cap: int, low: int, high: int) -> tuple[int, int]:
    """Best level and worst regret. Two integer tests regardless of interval width."""
    if any(type(i) is not int or i < 0 for i in (p, cap, low, high)) or low > high:
        raise ValueError("expected ordered nonnegative integer bounds")
    lo, hi = envelope(p, cap)
    left, right = clamp(low, lo, hi), clamp(high, lo, hi)
    cross = 2 * left + 4 * right + abs(left - p) - abs(right - p)
    floor = cross // 6
    score, _, selected = min((worst(x, p, left, right), abs(x - p), x)
                             for x in (floor, min(right, floor + 1)))
    return selected, score


def _quarter(n: int) -> int:
    return (1 if n >= 0 else -1) * ((abs(n) + 2) // 4)


def _adjustments(e: int, last: int, older: int) -> tuple[int, int, int]:
    pi = 2 * (e - last) + 2 * e
    pid = pi + e - 2 * last + older
    return e, _quarter(pi), _quarter(pid)


# The second layer returns the three possible increments for each error history.
# The first layer chooses a column using only the age and a strict reversal bit.
_DELTAS = tuple(_adjustments(e, last, older)
                for e in range(-4, 5) for last in range(-4, 5) for older in range(-4, 5))


def advise(rule: str | tuple[int, ...], state: State, r: Reading) -> State:
    if (type(r.hold) is not bool or any(type(i) is not int or i < 0 for i in r[:-1])
            or type(state.level) is not int or state.level < 0
            or any(type(e) is not int or abs(e) > 4 for e in state[1:])):
        raise ValueError("invalid reading or state")
    if r.hold or r.age > MAX_AGE:
        return State()
    p, last, older = state
    e = clamp(r.report - p, -4, 4)
    lo, hi = envelope(p, r.cap)
    if isinstance(rule, tuple):
        if len(rule) != 6 or any(type(i) is not int or i not in (0, 1, 2) for i in rule):
            raise ValueError("invalid switch table")
        column = rule[2 * r.age + int(e * last < 0)]
        proposed = p + _DELTAS[(e + 4) * 81 + (last + 4) * 9 + older + 4][column]
    elif rule == "track":
        proposed = r.report
    elif rule == "net":
        proposed = r.report - r.completed
    elif rule == "mid":
        proposed = sum(interval(r)) // 2
    elif rule == "minimax":
        proposed, _ = minimax(p, r.cap, *interval(r))
    elif rule == "deadband":
        proposed = p if abs(e) <= 1 else r.report
    elif rule == "gompertz":
        proposed = CURVE[min(9, r.report)]
    elif rule in ("fixed4", "fixed8"):
        proposed = 4 if rule == "fixed4" else 8
    elif rule == "p":
        proposed = p + _quarter(2 * e)
    elif rule in ("pi", "pid"):
        proposed = p + _adjustments(e, last, older)[1 if rule == "pi" else 2]
    else:
        raise ValueError("unknown rule")
    return State(clamp(proposed, lo, hi), e, last)
