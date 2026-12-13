"""Deterministic CPU comparisons for the closed worker's arithmetic only.

All variants build their filter once per request. Every arm returns a trace
of chunk endpoints and witnesses, checked against exhaustive enumeration.
Imported by measure_peer.py. No identity, network, subprocess or issuer access.
"""
from __future__ import annotations

import hashlib
import json
import math
import random
import statistics
import time

from popperpad.peer import _kernel as kernel

FACTORS = ((16,), (64,), (256,), (16, 9), (16, 3, 5), (16, 9, 5), (16, 9, 7),
           (16, 3, 5, 7), (16, 9, 5, 7), (16, 9, 5, 11), (64, 9, 7), (32, 9, 7), (32, 9, 5))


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


def scan(start, stop, target, mask):
    for n in range(start, stop):
        if mask and not mask[n % len(mask)]:
            continue
        other = target - n*n
        b = math.isqrt(other)
        if b*b == other:
            return n, b
    return None


def trace(job, method, factors):
    lo, hi, op, n, modulus = job
    answer = wheel = mask = None
    events = []
    if method == "mask":
        squares = {i*i % 64 for i in range(32)}
        mask = tuple((n - i*i) % 64 in squares for i in range(32))
    elif method == "flat":
        wheel = kernel.square_wheel(n, hi, (math.prod(factors),))
    elif method == "lift":
        wheel = kernel.square_wheel(n, hi, factors)
    while lo < hi:
        end = min(hi, lo + kernel.CHUNK)
        if method == "original":
            answer = original(lo, end, op, n, modulus, answer)
        elif method == "rank":
            answer = kernel.rank_chunk(lo, end, op, n, modulus, answer)
        elif wheel:
            answer = kernel.square_chunk(lo, end, n, wheel)
        else:
            answer = scan(lo, end, n, mask)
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
    early = [squares(rng.randrange(20000, 60000)**2 + i*i) for i in range(16)]
    tiny = [squares(rng.randrange(1, 8192)) for _ in range(128)]
    return {"long": long, "early": early, "tiny": tiny, "rank": ranks}


def measure(seed, development, rotation=0):
    panel = panels(seed)
    rows = {}
    for group, jobs in panel.items():
        cases = [("original", ())]
        if group == "rank":
            cases.append(("rank", ()))
        else:
            cases.extend((("scan", ()), ("mask", ())))
            factors = FACTORS if development and group == "long" else (kernel.SQUARE_MODULI,)
            cases.extend((kind, f) for f in factors for kind in ("flat", "lift"))
        random.Random(seed + len(group) + rotation).shuffle(cases)
        expected = [trace(job, "original", ()) for job in jobs]
        for method, factors in cases:
            key = method + ("-" + str(math.prod(factors)) if factors else "")
            clock = time.monotonic_ns()
            cpu = time.process_time_ns()
            observed = [trace(job, method, factors) for job in jobs]
            elapsed = [time.process_time_ns() - cpu, time.monotonic_ns() - clock]
            if observed != expected:
                raise ValueError(f"trace mismatch {group} {key} {seed}")
            rows.setdefault(group, {})[key] = elapsed
    return {"seed": seed, "input": hashlib.sha256(repr(panel).encode()).hexdigest(), "costs": rows}


def development():
    rows = [measure(117, True, i) for i in range(3)]
    for r in rows:
        print("search-sample", json.dumps(r, sort_keys=True))
    totals = {k: statistics.median(r["costs"]["long"][k][0] for r in rows)
              for k in rows[0]["costs"]["long"]}
    print("search-median-ns", json.dumps(totals, sort_keys=True))
