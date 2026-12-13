"""Compare peer scheduling and warm catalog costs between trusted checkouts.

Run this file from the candidate with --baseline PATH. Use the same interpreter
and dependencies for both. Synthetic snapshots exclude storage, transport and
authentication. Timings are observations. Output mismatches fail the comparison.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
import statistics
import subprocess
import sys
import time
from pathlib import Path
from threading import Lock
from types import SimpleNamespace

from popperpad.core import peer_plan
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.peer_exchange import Command, Deal, Member, Terms
from popperpad.core.peer_reader import Problem
from popperpad.peer import journal


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def measure(fn, repetitions):
    start = time.monotonic_ns()
    before = time.process_time_ns()
    for _ in range(repetitions):
        fn()
    return [time.process_time_ns() - before, time.monotonic_ns() - start]


def planning(rng, observed, costs):
    for count, length, kind in (
        (1, 1, "dense"), (2, 6, "mixed"), (16, 128, "mixed"),
        (64, 512, "mixed"), (64, 512, "dense"), (64, 512, "dedicated"), (64, 512, "none"),
    ):
        devices = tuple((f"{i:064x}", rng.randint(1, 4096)) for i in range(count))
        keys = [key for key, _ in devices]
        slots = []
        for i in range(length):
            steps, target = 1, None
            if kind == "mixed":
                steps = rng.randint(1, 4500)
                target = rng.choice(keys) if rng.randrange(3) == 0 else None
            elif kind == "dedicated":
                target = rng.choice(keys)
            elif kind == "none":
                steps = 4097
            slots.append(peer_plan.Slot(f"sha256:{i:064x}", target, steps, rng.randint(1, 128)))
        rng.shuffle(slots)
        slots = tuple(slots)
        plan = peer_plan.allocate_slots(devices, slots)
        observed.append((devices, slots, plan))
        label = f"{kind}-{count}x{length}"
        runs = 4 if count >= 16 else 64
        costs["verify-" + label] = measure(lambda: peer_plan.verify(devices, slots, plan), runs)
        costs["plan-" + label] = measure(lambda: peer_plan.allocate_slots(devices, slots), runs)


class Snapshot(journal.PeerJournal):
    """An isolated in-memory fixture with no sites, issuer keys or write path."""

    def __init__(self, count):
        self._serial = Lock()
        self._clock = lambda: 2
        owner = "01" * 32
        issuer = "02" * 32
        head = sha256_bytes(b"synthetic")
        self.book = journal._Book(head, {}, owner=owner, members={owner: Member("both")})
        problem = Problem(head, issuer, owner, head, 0, 6, "two-squares", 65, None)
        for i in range(count):
            raw = canonical_json_bytes({"fixture": i, "n": 65})
            key = sha256_bytes(raw)
            command = Command(raw, issuer, owner, f"{i:064x}", "post", 1, 3, key, None)
            self.book.orders[key] = Deal(Terms(command, problem, "gift", 0, None, "math"), 0)
            self.book.active[key] = "math"

    def _acquire(self):
        return self.book, SimpleNamespace(slot=1)


def catalog(rng, observed, costs, counts):
    for count in (1, 6, 128, 512):
        snapshot = Snapshot(count)
        keys = list(snapshot.lookup("math"))
        rng.shuffle(keys)
        batches = [keys[i:i+6] for i in range(0, count, 6)]
        label = f"offers-{count}"

        def fetch():
            return [snapshot.offers("math", batch) for batch in batches]

        costs[label] = measure(fetch, 1 if count >= 128 else 32)
        # Count calls outside the timed region.
        calls = 0
        predicate = journal.offered

        def counted(*args):
            nonlocal calls
            calls += 1
            return predicate(*args)

        journal.offered = counted
        try:
            received = [sha256_bytes(canonical_json_bytes(o)) for batch in fetch() for o in batch]
        finally:
            journal.offered = predicate
        if received != keys or len(keys) != count:
            raise ValueError("ordered batch mismatch")
        observed.append(received)
        counts[label] = calls


def isolated(observed, costs, memory_mib):
    """Two fixed synthetic jobs. Include startup, permits, duty cycle and reaping."""
    from tempfile import TemporaryDirectory

    from popperpad.core.peer_exchange import Caps
    from popperpad.peer import execution

    source = Path(execution.__file__).with_name("_kernel.py").read_bytes()
    width, word = 1 << 16, 1 << 32
    for op, lo, stop, n, modulus, expected in (
        ("two-squares", 0, width + 1, 2 * width**2, None, [width, width]),
        ("mod-equals", word - width, word, word - 1, word, word - 1),
    ):
        counters = []

        def permit():
            counters.append(True)

        progress = []
        problem = Problem(sha256_bytes(b"fixture"), "01" * 32, "02" * 32, sha256_bytes(source),
                          lo, stop, op, n, modulus)
        caps = Caps(stop - lo, 5, memory_mib << 20, 120)
        with TemporaryDirectory() as folder:
            before = time.monotonic_ns()
            result, usage = execution.execute(
                source, problem, caps, Path(folder), time.monotonic() + caps.wall_seconds,
                permit, lambda label, completed: progress.append((label, completed)))
            elapsed = time.monotonic_ns() - before
        witness = result["output"]["witness"]
        if (witness != expected or progress[-1] != ("computing", stop - lo)
                or len(counters) != 1 + (stop - lo + 16383) // 16384):
            raise ValueError("unexpected isolated result")
        observed.append((op, witness, progress[-1], len(counters)))
        costs["child-" + op] = [usage["cpu_us"] * 1000, elapsed]
    return hashlib.sha256(source).hexdigest()


def sample(seed):
    rng = random.Random(seed)
    observed, costs, counts = [], {}, {}
    planning(rng, observed, costs)
    catalog(rng, observed, costs, counts)
    child = None
    if "POPPERPAD_TEST_WORKER_MIB" in os.environ:
        child = isolated(observed, costs, int(os.environ["POPPERPAD_TEST_WORKER_MIB"]))
    return dict(seed=seed, outputs=sha256_bytes(repr(observed).encode("ascii")),
                source=[digest(m.__file__) for m in (peer_plan, journal)],
                costs=costs, counts=counts, child=child, child_mib=os.getenv("POPPERPAD_TEST_WORKER_MIB"))


def compare(baseline, candidate):
    paired_mib = None
    if "POPPERPAD_TEST_WORKER_MIB" in os.environ:
        from check_peer_behavior import compare_workers

        paired_mib = compare_workers(baseline, candidate, int(os.environ["POPPERPAD_TEST_WORKER_MIB"]))
    pairs, samples = [], []
    for seed in range(9347091, 9347098):
        row = {}
        order = ("before", "after") if seed % 2 else ("after", "before")
        for arm in order:
            tree = baseline if arm == "before" else candidate
            src = tree.resolve() / "src"
            env = dict(os.environ, PYTHONPATH=str(src), PYTHONHASHSEED="27")
            if paired_mib is not None:
                env["POPPERPAD_TEST_WORKER_MIB"] = str(paired_mib)
            command = [sys.executable, "-B", __file__, "--sample", str(seed)]
            if arm == "after":
                command.append("--arithmetic")
            data = subprocess.check_output(command, env=env, text=True)
            value = json.loads(data)
            expected = [digest(src / "popperpad" / f) for f in ("core/peer_plan.py", "peer/journal.py")]
            if value["source"] != expected or value["seed"] != seed:
                raise ValueError("unexpected measurement source")
            kernel = digest(src / "popperpad/peer/_kernel.py")
            if "POPPERPAD_TEST_WORKER_MIB" in env and value["child"] != kernel:
                raise ValueError("unexpected isolated source")
            if value["child_mib"] != env.get("POPPERPAD_TEST_WORKER_MIB"):
                raise ValueError("unexpected memory budget")
            if arm == "after":
                numeric = value.pop("arithmetic")
                if numeric["kernel"] != kernel or numeric["seed"] != seed:
                    raise ValueError("unexpected arithmetic source")
                samples.append(numeric)
                print("search-sample", json.dumps(numeric, sort_keys=True))
            row[arm] = value
        if row["before"]["outputs"] != row["after"]["outputs"]:
            raise ValueError(f"result disagreement at seed {seed}")
        pairs.append(row)
        print("peer-sample", json.dumps(row, sort_keys=True))
    for case in pairs[0]["before"]["costs"]:
        ratios = [statistics.median(r["before"]["costs"][case][i] / r["after"]["costs"][case][i]
                                    for r in pairs) for i in (0, 1)]
        print(f"peer-ratio {case} cpu={ratios[0]:.3f} wall={ratios[1]:.3f}")
    if len({s["input"] for s in samples}) != len(samples):
        raise ValueError("repeated arithmetic input panel")
    for case in samples[0]["costs"]:
        values = [s["costs"][case] for s in samples]
        ratios = [statistics.median(v["original"][i] / v["worker"][i] for v in values)
                  for i in (0, 1)]
        print(f"search-ratio {case} cpu={ratios[0]:.3f} wall={ratios[1]:.3f}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--baseline", type=Path)
    group.add_argument("--sample", type=int)
    parser.add_argument("--arithmetic", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.sample is not None:
        result = sample(args.sample)
        if args.arithmetic:
            from measure_search import arithmetic

            result["arithmetic"] = arithmetic(args.sample)
        print(json.dumps(result))
    else:
        compare(args.baseline, Path(__file__).resolve().parents[1])
