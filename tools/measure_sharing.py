"""Replay synthetic local scheduling panels without a solver or a worker."""
from __future__ import annotations

import hashlib
import json
import sys
from collections import Counter
from itertools import product
from pathlib import Path

from peer_sharing import exhaustive

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "src"))

from popperpad.core import peershare

INTERVALS = (1, 2, 4, 8)


def replay(scores, slots, interval):
    n = len(scores)
    period = n * interval
    results = []
    for t in range(period):
        args = scores, slots, interval
        view = peershare.schedule(*args, t)
        if view != exhaustive(*args, t) or view != peershare.schedule(*args, t + period):
            raise ValueError(f"wrong selection or period for {args} at {t}")
        results.append(view)
    if {i for selected, _, _ in results for i in selected} != set(range(n)):
        raise ValueError("missed contact")
    return results


def shortest(sequence):
    """Shortest repeating block of a known cycle, including wraparound."""
    n = len(sequence)
    return next(k for k in range(1, n + 1) if n % k == 0 and sequence[:k] * (n // k) == sequence)


def periods():
    counts = Counter()
    for n in range(1, 13):
        templates = ((0,) * n, (9,) + (0,) * (n - 1), tuple(range(n))[::-1], tuple(i % 2 for i in range(n)))
        for scores, slots, interval in product(templates, sorted({1, min(n, 3)}), INTERVALS):
            rows = replay(scores, slots, interval)
            chosen = [ids for ids, _, _ in rows]
            due = rows[interval-1::interval]
            if shortest(rows) != n * interval or shortest(due) != n:
                raise ValueError("unexpected period with visible label")
            counts["panels"] += 1
            counts["turns"] += len(rows)
            counts["shorter_choices"] += shortest(chosen) < len(rows)
            counts["shorter_choices_when_due"] += shortest(chosen[interval-1::interval]) < n
    return counts


def comparison():
    counts = Counter()
    for n in range(1, 5):
        for scores, slots, interval in product(product(range(3), repeat=n), range(1, n+1), INTERVALS):
            results = replay(scores, slots, interval)
            balanced = sum(scores[i] for selected, _, _ in results for i in selected)
            best = sum(sorted(scores, reverse=True)[:slots]) * len(results)
            rotation = sum(scores[(t + j) % n] for t in range(len(results)) for j in range(slots))
            if best - balanced != sum(loss for _, _, loss in results):
                raise ValueError("wrong reported score loss")
            if sum(scores) * interval * slots != rotation:
                raise ValueError("wrong rotation")
            counts["panels"] += 1
            counts["turns"] += len(results)
            for name, total in (("rotation", rotation), ("priority", best)):
                relation = "win" if balanced > total else "tie" if balanced == total else "loss"
                counts[f"{name}_{relation}"] += 1
    return counts


if __name__ == "__main__":
    path = ROOT / "src/popperpad/core/peershare.py"
    if Path(peershare.__file__).resolve() != path:
        raise ValueError("expected the scheduler from this checkout")
    print(json.dumps({"scheduler_sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
                      "periods": periods(), "scores": comparison()}, sort_keys=True))
