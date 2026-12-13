"""Read-only observer timings. Use synthetic events and disposable signatures."""

from __future__ import annotations

import hashlib
import json
import random
import statistics
import sys
import time
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "src"))

from models.peer_market import book, observer  # noqa: E402
from popperpad.core.codec import sha256_bytes  # noqa: E402
from popperpad.science import principal  # noqa: E402

PANEL = 64
WORKLOADS = {
    "one": (0,),
    "nearby": tuple(range(8)),
    "spread": tuple(range(0, 64, 8)),
    "all": tuple(range(64)),
}
# Exact authentication cost per workload, excluding shared metadata.
EXPECTED = {
    "one": (195, 291, 387),
    "nearby": (1560, 195, 291),
    "spread": (1560, 2328, 963),
    "all": (12480, 1560, 195),
}


def compile_panel(keys, group, refs, size):
    blocks = []
    prior = sha256_bytes(b"synthetic origin")
    for start in range(0, PANEL, size):
        events = refs[start:start+size]
        message, path = observer.prepare(group, prior, start, events, tuple(range(size)))
        if path:
            raise ValueError("complete batch has unnecessary path hashes")
        votes = b"".join(bytes([i]) + keys[k].sign(message)
                         for i, k in enumerate(group.members[:group.threshold]))
        blocks.append((prior, start, events, message, votes))
        prior = sha256_bytes(message)
    return blocks


def prepare_work(group, blocks, positions):
    projections = []
    for prior, start, events, message, votes in blocks:
        indices = tuple(i-start for i in positions if start <= i < start + len(events))
        if not indices:
            continue
        reconstructed, path = observer.prepare(group, prior, start, events, indices)
        if message != reconstructed:
            raise ValueError("root changed with selected positions")
        opened = tuple((i, events[i]) for i in indices)
        proof = votes + path
        projections.append(((group, prior, start, len(events), opened, proof), message))
    return projections


def measure(projections, wanted):
    begin = time.perf_counter_ns()
    cpu = time.process_time_ns()
    results = [observer.inspect(*args) for args, _ in projections]
    elapsed = (time.process_time_ns() - cpu, time.perf_counter_ns() - begin)
    if results != [expected for _, expected in projections]:
        raise ValueError("mismatched signed header")
    got = tuple((first + i, event) for (_, _, first, _, opened, _), _ in projections
                for i, event in opened)
    if got != wanted:
        raise ValueError("wrong observed events")
    return elapsed


def run():
    for module in (book, observer):
        if Path(module.__file__).resolve() != ROOT / "models/peer_market" / Path(module.__file__).name:
            raise ValueError("model not loaded from checkout")
    print("observer-source", json.dumps({
        str(p.relative_to(ROOT)): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in (Path(__file__).resolve(), Path(book.__file__), Path(observer.__file__))
    }, sort_keys=True))
    pairs = {name: [] for name in WORKLOADS}
    for rep in range(7):
        rng = random.Random(470923 + rep)
        keys = {principal(k): k for k in (Ed25519PrivateKey.generate() for _ in range(4))}
        members = tuple(sorted(keys))
        group = book.Group(sha256_bytes(rng.randbytes(32)), members, 3, 1, ((members[0], 64),))
        refs = tuple(sha256_bytes(rng.randbytes(32)) for _ in range(PANEL))
        blocks = {size: compile_panel(keys, group, refs, size) for size in observer.WIDTHS}
        for name, positions in WORKLOADS.items():
            wanted = tuple((i, refs[i]) for i in positions)
            prepared = {s: prepare_work(group, panel, positions) for s, panel in blocks.items()}
            for s, work in prepared.items():
                if len(work) != len({i//s for i in positions}):
                    raise ValueError("wrong number of quorum checks")
                if sum(len(args[-1]) for args, _ in work) != EXPECTED[name][observer.WIDTHS.index(s)]:
                    raise ValueError("wrong authentication bytes")
                measure(work, wanted)  # warm up every arm
            order = list(prepared)
            rng.shuffle(order)
            row = {s: measure(prepared[s], wanted) for s in order}
            print("observer-sample", json.dumps([name, rep, order, row]))
            pairs[name].append(row)
    for name, rows in pairs.items():
        for size in (8, 64):
            cpu, wall = (statistics.median(r[1][i] / r[size][i] for r in rows) for i in (0, 1))
            print(f"observer-ratio {name} {size} cpu={cpu:.3f} wall={wall:.3f}")


if __name__ == "__main__":
    run()
