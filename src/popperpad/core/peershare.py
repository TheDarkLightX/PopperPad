"""Local Peershare scheduling. A suggestion never authorizes a computation.

A label means one contact in a local address book. The caller vouches for
who helped. It also supplies only replies already checked against specific
local requests. There is no portable reputation or settlement here.
"""
from __future__ import annotations

from dataclasses import dataclass

from .codec import canonical_hash
from .peer_codec import reference, topic, uint
from .peer_reader import Problem
from .values import DeeplyImmutable

MAX_PEERS = 64
MAX_HISTORY = 512
MAX_INTERVAL = 64


@dataclass(frozen=True, slots=True)
class Choice(DeeplyImmutable):
    label: str
    request: str
    steps: int
    contributions: int


@dataclass(frozen=True, slots=True)
class Advice(DeeplyImmutable):
    selected: tuple[Choice, ...]
    due: str | None
    eligible: int
    skipped: tuple[str, ...]
    score_loss: int


def subject(problem: Problem) -> str:
    """Rephrasing, re-signing or changing witnesses creates no extra priority."""
    return canonical_hash("popperpad/peershare-predicate/1", [
        problem.operation, problem.target, problem.modulus, problem.start, problem.stop,
    ])


def schedule(scores: tuple[int, ...], slots: int, interval: int, turn: int) -> tuple[tuple[int, ...], int | None, int]:
    """Select at most one job per eligible local label, in canonical label order.

    On the last turn of each interval, include the next label in rotation.
    Otherwise simply take the highest scores. Break equal scores cyclically.
    The last number is the exact score forgone by reserving this turn.
    """
    uint(slots, MAX_PEERS, 1)
    uint(interval, MAX_INTERVAL, 1)
    uint(turn)
    if type(scores) is not tuple or len(scores) > MAX_PEERS:
        raise ValueError("expected a bounded score vector")
    for value in scores:
        uint(value, MAX_HISTORY)
    n = len(scores)
    if not n:
        return (), None, 0
    frame, offset = divmod(turn, interval)
    due = frame % n if offset + 1 == interval else None
    # Ties already put a due peer first. No score is sacrificed in that case.
    first = turn % n if due is None else due
    ordered = sorted(range(n), key=lambda i: (-scores[i], (i - first) % n))
    best = tuple(ordered[:slots])
    if due is None or due in best:
        return best, due, 0
    return (*best[:-1], due), due, scores[best[-1]] - scores[due]


def suggest(pending: tuple[tuple[str, Problem], ...], history: tuple[tuple[str, Problem], ...],
            *, runtime: str, steps: int, slots: int, interval: int, turn: int) -> Advice:
    """Count distinct useful replies, then filter requests before rotating."""
    uint(len(pending), MAX_PEERS, 1)
    uint(len(history), MAX_HISTORY)
    reference(runtime)
    uint(steps, 1 << 32, 1)
    helped: dict[str, set[str]] = {}
    seen = set()
    for name, problem in history:
        key = subject(problem)
        if key in seen:
            raise ValueError("attribute a completed predicate only once")
        seen.add(key)
        helped.setdefault(topic(name), set()).add(key)

    waiting: dict[str, Problem] = {}
    current = set()
    for name, problem in pending:
        key = subject(problem)
        if topic(name) in waiting or key in current:
            raise ValueError("expected one distinct request per local contact")
        current.add(key)
        waiting[name] = problem

    choices = []
    skipped = []
    for name, problem in sorted(waiting.items()):
        if problem.runtime != runtime or problem.size > steps:
            skipped.append(name)
        else:
            choices.append(Choice(name, reference(problem.claim), problem.size, len(helped.get(name, ()))))
    order, due, loss = schedule(tuple(c.contributions for c in choices), slots, interval, turn)
    return Advice(tuple(choices[i] for i in order), None if due is None else choices[due].label,
                  len(choices), tuple(skipped), loss)
