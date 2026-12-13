"""Compare numeric work only, charging filter setup on every request.

The unfiltered reference preserves the original loop and the other controls
compare the best fixed filters from development. The separate child timings
in measure_peer.py run the actual isolated programs from both checkouts.
"""
from __future__ import annotations

import hashlib
import math
import random
import time
from pathlib import Path

from popperpad.peer import _kernel as kernel


def original(start, stop, op, target, modulus, witness):
    for n in range(start, stop):
        if op == "two-squares":
            other = target - n*n
            root = math.isqrt(other)
            if root*root == other:
                return n, root
        elif (n == target if op == "equals" else n % modulus == target) and witness is None:
            witness = n
    return witness


def fixed_lift(n):
    period, offsets = 1, (0,)
    for m in (16, 3, 5, 7):
        width = m // 2 if m == 16 else m
        squares = {x*x % m for x in range(width)}
        lifted = []
        for base in range(0, period * width, period):
            for offset in offsets:
                a = base + offset
                if (n - a*a) % m in squares:
                    lifted.append(a)
        period, offsets = period * width, tuple(lifted)
        if not offsets:
            break
    return period, offsets


def control(n, factors, ordered):
    """Reconstruct a competing fixed wheel once per job."""
    period, offsets = 1, (0,)
    rows = [CONTROLS[q][n % q] for q in factors]
    if "0" in rows:
        return 1, ()
    if ordered:
        rows.sort(key=lambda row: (row.count("1") - 1) / len(row))
    for row in rows:
        if len(row) == 1:
            continue
        span = period * len(row)
        lifted = []
        for base in range(0, span, period):
            for offset in offsets:
                x = base + offset
                if row[x % len(row)] == "1":
                    lifted.append(x)
        period, offsets = span, tuple(lifted)
    return period, offsets


def masks(m):
    # Independent enumeration for the comparison. Deployed rows can be literals.
    rows = []
    for target in range(m):
        possible = {a for a in range(m) for b in range(m) if (a*a + b*b) % m == target}
        bits = "".join("1" if a in possible else "0" for a in range(m))
        rows.append(next(bits[:k] for k in range(1, m+1) if bits[:k] * (m // k) == bits))
    return tuple(rows)


CONTROLS = {m: masks(m) for m in (16, 9, 5, 11)}


def trace(job, method):
    lo, hi, op, n, modulus = job
    answer = wheel = None
    events = []
    if method == "lift":
        wheel = fixed_lift(n)
    elif method in ("static", "ordered"):
        wheel = control(n, (16, 9, 5, 11), method == "ordered")
    while lo < hi:
        end = min(hi, lo + kernel.CHUNK)
        if method == "original":
            answer = original(lo, end, op, n, modulus, answer)
        elif method != "worker":
            answer = kernel.square_chunk(lo, end, n, wheel)
        elif op == "two-squares":
            answer, wheel = kernel.square_step(lo, end, n, wheel)
        else:
            answer = kernel.rank_chunk(lo, end, op, n, modulus, answer)
        if op == "two-squares" and answer is not None:
            events.append((answer[0] + 1, answer))
            break
        events.append((end, answer if end == hi else None))
        lo = end
    return events


def panels(seed):
    rng = random.Random(seed)

    def squares(n):
        return 0, math.isqrt(n // 2) + 1, "two-squares", n, None

    long, ranks = [], []
    for _ in range(3):
        a = rng.randrange(18000, 42000)
        b = rng.randrange(a, 48000)
        # A planted solution, a miss with two primes 3 mod 4, and an unrestricted input.
        long.extend((squares(a*a + b*b), squares(19 * 23 * rng.randrange(1200, 3000)**2),
                     squares(rng.randrange(1 << 30, 1 << 32))))
        lo = rng.randrange(2**32 - 2**18)
        hi = lo + rng.randrange(33000, 65536)
        ranks.extend(((lo, hi, "equals", rng.randrange(lo, hi), None),
                      (lo, hi, "mod-equals", rng.randrange(41), 41),
                      (lo, hi, "equals", hi, None)))
    early = [squares(rng.randrange(20000, 60000)**2 + i*i) for i in range(64)]
    tiny = [squares(rng.randrange(1, 8192)) for _ in range(128)]
    other = [squares(rng.randrange(20000, 60000)**2 + i*i) for i in range(64, 128)]
    return {"long": long, "early": early, "next": other, "tiny": tiny, "rank": ranks}


def arithmetic(seed):
    panel = panels(seed)
    rows = {}
    for group, jobs in panel.items():
        cases = ["original", "worker"]
        if group == "long":
            cases.extend(("lift", "static", "ordered"))
        random.Random(seed + len(group)).shuffle(cases)
        expected = [trace(job, "original") for job in jobs]
        for method in cases:
            clock = time.monotonic_ns()
            cpu = time.process_time_ns()
            observed = [trace(job, method) for job in jobs]
            elapsed = [time.process_time_ns() - cpu, time.monotonic_ns() - clock]
            if observed != expected:
                raise ValueError(f"trace mismatch {group} {method} {seed}")
            rows.setdefault(group, {})[method] = elapsed
    return {"seed": seed, "input": hashlib.sha256(repr(panel).encode()).hexdigest(),
            "kernel": hashlib.sha256(Path(kernel.__file__).read_bytes()).hexdigest(), "costs": rows}
