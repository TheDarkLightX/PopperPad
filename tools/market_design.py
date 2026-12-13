"""Offline comparison for independent service payments and receipt observers.

Nothing here grants authority. Emit the complete finite problem, including
failed constraints and unmeasured profiles, for SiftProve design plan/check.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter
from itertools import combinations, product
from pathlib import Path

SCOPES = ("global", "input", "job", "presentation")
BATCH = {"direct": 1, "path8": 8, "path64": 64}
PROFILES = (*BATCH, "structural", "recursive")
NAMES = ("panelSignatureChecks", "oneRecordBytes")
PANEL = 64
ROSTERS = tuple((n, q) for n in range(1, 11) for q in range(1, n + 1))


def encode(data):
    return (json.dumps(data, sort_keys=True, separators=(",", ":")) + "\n").encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def quorums(n, q):
    """Exhaust all ordered pairs, and each possible missing member, independently."""
    groups = [sum(1 << i for i in chosen) for chosen in combinations(range(n), q)]
    overlap, left, right = min(((x & y).bit_count(), x, y) for x in groups for y in groups)
    blocked = [i for i in range(n) if all(g & (1 << i) for g in groups)]
    if overlap != max(0, 2*q - n) or (not blocked) != (q + 1 <= n):
        raise ValueError("direct enumeration contradicted a threshold rule")
    return {"n": n, "q": q, "pairs": len(groups)**2, "minCommon": overlap,
            "leftMask": left, "rightMask": right, "blockedBy": blocked}


def projections():
    # Competing spends include different job and receipt identifiers. A
    # rotation in a committee cannot grant another spend of the same input.
    # Every illustrated transaction has a *single* conflict dependency.
    base = ("A", 5, 8, 1, 1, 1)
    conflicting = (("A", 5, 8, 2, 2, 1), ("A", 5, 8, 1, 3, 2))
    independent = (("A", 6, 8, 3, 4, 1), ("B", 5, 8, 4, 5, 1))

    def key(name, record):
        domain, obj, version, job, receipt, _epoch = record
        return {"global": (), "input": (domain, obj, version), "job": (domain, job),
                "presentation": (domain, receipt)}[name]

    return {name: {
        "sharedConflict": all(key(name, base) == key(name, c) for c in conflicting),
        "independence": all(key(name, base) != key(name, i) for i in independent),
    } for name in SCOPES}


def evaluate(row, scope, profile):
    q = row["q"]
    checks = {
        "honestIntersection": row["minCommon"] > 1,
        "enoughPresent": not row["blockedBy"],
        **scope,
        # Requiring a current verification mechanism is a hard gate.
        # No assertion about hypothetical recursion's validity or costs.
        "available": profile != "recursive",
        "authenticates": None if profile == "recursive" else profile != "structural",
    }
    if profile in BATCH:
        size = BATCH[profile]
        costs = (q * (PANEL // size), 65*q + 32*(size.bit_length() - 1))
    else:
        costs = (None, None)
    return checks, dict(zip(NAMES, costs, strict=True))


def compare():
    groups = {f"n{n}-q{q}": quorums(n, q) for n, q in ROSTERS}
    scopes = projections()
    observations = {"program": digest(Path(__file__).read_bytes()), "quorums": groups, "keys": scopes}
    rows = []
    frontier = {}
    reasons = Counter()
    viable = 0
    for tag, scope, profile in product(groups, SCOPES, PROFILES):
        member = groups[tag]
        checks, costs = evaluate(member, scopes[scope], profile)
        at = [tag, scope, profile]
        rows.append({"at": at, "checks": checks, "values": costs})
        reasons.update(k for k, v in checks.items() if v is False)
        if False in checks.values():
            continue
        if not all(checks.values()) or None in costs.values():
            raise ValueError("unresolved available profile")
        viable += 1
        # Independently build the frontier by insertion, retaining every tie.
        score = tuple(costs[name] for name in NAMES)
        if score in frontier:
            frontier[score].append(at)
            continue
        if any(x <= score[0] and y <= score[1] for x, y in frontier):
            continue
        for point in list(frontier):
            if score[0] <= point[0] and score[1] <= point[1]:
                del frontier[point]
        frontier[score] = [at]
    panel = {
        "schema": "siftprove/design-optimization/1", "profile": "independent-service-receipts",
        "variables": [{"name": "roster", "values": list(groups)}, {"name": "lock", "values": SCOPES},
                      {"name": "proof", "values": PROFILES}],
        "constraints": list(rows[0]["checks"]),
        "objectives": [{"name": name, "direction": "min", "range": [0, 1024]} for name in NAMES],
        "evidence": {"market-observations.json": digest(encode(observations))}, "evaluations": rows,
    }
    result = {"count": len(rows), "eligible": viable, "excludedBy": dict(reasons),
              "pairs": sum(c["pairs"] for c in groups.values()),
              "points": [{"cost": score, "choices": frontier[score]} for score in sorted(frontier)]}
    return observations, panel, result


def export(directory):
    observations, panel, result = compare()
    for name, value in (("market-observations", observations), ("market-design", panel),
                        ("market-costs", result)):
        with (directory / f"{name}.json").open("xb") as output:
            output.write(encode(value))
    print(json.dumps(result, sort_keys=True), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="new directory for the complete design comparison")
    args = parser.parse_args()
    args.output.mkdir()
    export(args.output)
