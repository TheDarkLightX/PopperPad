"""Finite comparisons for free replay. No orders or real payment credentials."""
from __future__ import annotations

import hashlib
import json
import math
import sys
from pathlib import Path

from peer_decisions import domain, lower


def square_observations():
    from popperpad.peer.publication import publish

    shape = (64, 8, 8)
    direct, packaged = [], []
    for offset, a, b in domain(shape):
        n = offset + 1
        direct.append(int(a <= b and a*a + b*b == n))
        try:
            proof = publish({"kind": "two-squares", "n": n, "question": "public"}, [a, b])
        except ValueError:
            packaged.append(0)
        else:
            body = proof.parts()
            if body["answer"]["output"]["witness"] != [a, b] or body["science"]["spec"]["n"] != n:
                raise ValueError("publication changed the problem or witness")
            packaged.append(1)
    return shape, direct, packaged


def rank_observations():
    from popperpad.peer.publication import publish

    # Mode zero selects equality. Modes one to four select a modulus.
    # The final index six denotes a claim of no solution.
    shape = (3, 4, 5, 5, 7)
    direct, packaged = [], []
    for start, width, mode, target, answer in domain(shape):
        stop = start + width + 1
        value = answer if answer < 6 else None
        if mode:
            predicate = {"op": "mod-equals", "modulus": mode, "remainder": target}
            expected = next((i for i in range(start, stop) if i % mode == target), None)
            valid = target < mode and value == expected
        else:
            predicate = {"op": "equals", "target": target}
            expected = next((i for i in range(start, stop) if i == target), None)
            valid = value == expected
        direct.append(int(valid))
        spec = {"kind": "compute", "question": "public", "predicate": predicate,
                "domain": [start, stop], "combine": "ordered-cover"}
        try:
            proof = publish(spec, value)
        except ValueError:
            packaged.append(0)
        else:
            body = proof.parts()
            if (body["answer"]["output"]["witness"] != value
                    or {**spec, "runtime": body["answer"]["runtime"]} != body["science"]["spec"]):
                raise ValueError("publication changed the predicate, interval or answer")
            packaged.append(1)
    return shape, direct, packaged


def compare_publications(binary, directory, check, interval):
    path = Path(__file__).resolve()
    source = path.parents[1] / "src"
    sys.path.insert(0, str(source))
    import popperpad.peer.publication  # from the measured checkout

    if Path(popperpad.peer.publication.__file__).resolve() != source / "popperpad/peer/publication.py":
        raise ValueError("public verifier was loaded from another tree")
    sources = {path.name: hashlib.sha256(path.read_bytes()).hexdigest()}
    for name in ("peer/publication", "peer/content", "peer/client", "core/peer_reader",
                 "core/peer_codec", "core/rank"):
        raw = (path.parents[1] / "src" / "popperpad" / (name + ".py")).read_bytes()
        sources[name] = hashlib.sha256(raw).hexdigest()
    for name, observe in (("public-squares", square_observations), ("public-rank", rank_observations)):
        shape, direct, packaged = observe()
        record = {"sources": sources, "shape": shape, "direct": direct, "packaged": packaged}
        (directory / (name + ".observed.json")).write_text(json.dumps(record, sort_keys=True), encoding="utf-8")
        # Bound the decision diagram without removing any rows. A shard
        # covers consecutive target values (squares) or a single start (rank).
        width = 16 if name == "public-squares" else 1
        shard = (width, *shape[1:]) if width > 1 else shape[1:]
        size = math.prod(shard)
        if len(direct) != len(packaged) or len(direct) != math.prod(shape) or len(direct) % size:
            raise ValueError("incomplete observation panel")
        for start in range(0, len(direct), size):
            portion = slice(start, start + size)
            check(binary, directory, f"{name}-{start // size}",
                  [interval(0, n - 1) for n in shard], [interval(0, 1)],
                  lower(shard, direct[portion], packaged[portion], (1, 0)))
        if direct != packaged:
            raise ValueError("unpaid replay disagrees with the direct reference")
