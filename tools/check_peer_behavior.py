"""Run the same finite streams of permits against two trusted child sources.

The installed supervisor suppresses child diagnostics. These synthetic fixtures
keep stderr visible on failure. No identity, service or work journal is used.
"""
from __future__ import annotations

import hashlib
import json
import math
import os
import resource
import subprocess
import sys
import tempfile
import time
from pathlib import Path

CHUNK = 1 << 14
WORD = 1 << 32
BASE_KERNEL = "dd6acd9100fe53cd05d472dd934ec903214ce8675183925e995ee9d1cc88fa8c"


def fixtures():
    last = 2 * CHUNK
    square = 2 * last**2
    impossible = square + (3 - square) % 9
    for n in (65, 2 * 128**2, square, impossible):
        yield (0, math.isqrt(n // 2) + 1, "two-squares", n, None)
    yield (19, 19 + last + 7, "equals", 19, None)
    yield (19, 19 + last + 7, "equals", 19 + CHUNK, None)
    yield (19, 19 + last + 7, "equals", 19 + last + 7, None)
    yield (0, last + 1, "mod-equals", 0, 1)
    yield (WORD - last - 1, WORD, "mod-equals", WORD - 1, WORD)


def expected(job, permits):
    """Independent output specification, using the rank formula only as an oracle."""
    start, stop, op, target, modulus = job
    if op == "two-squares":
        witness = None
        for a in range(start, stop):
            b = math.isqrt(target - a*a)
            if a*a + b*b == target:
                witness = [a, b]
                stop = a + 1
                break
    else:
        first = target if op == "equals" else start + (target - start) % modulus
        witness = first if start <= first < stop else None
    lines = [b"ready\n"]
    for byte in permits:
        if byte != ord("+") or start == stop:
            break
        start = min(start + CHUNK, stop)
        final = start == stop
        lines.append((json.dumps([start, final, witness if final else None]) + "\n").encode())
    return b"".join(lines)


def child(source, job, permits, memory_mib, cwd):
    result = subprocess.run(
        [sys.executable, "-I", "-S", "-B", "-c", source.decode("utf-8"), "5",
         str(memory_mib << 20), json.dumps(job)],
        input=permits, close_fds=True, cwd=cwd, env={}, capture_output=True, timeout=120)
    if result.returncode != 0:
        raise RuntimeError(f"child exited with {result.returncode} {result.stderr[-1200:]!r}")
    return result.stdout


def child_ns():
    # This observer runs one child at a time and reaps it before reading again.
    r = resource.getrusage(resource.RUSAGE_CHILDREN)
    return round((r.ru_utime + r.ru_stime) * 1e9)


def compare_workers(baseline: Path, candidate: Path, memory_mib: int):
    kernels = [(root / "src/popperpad/peer/_kernel.py").read_bytes()
               for root in (baseline, candidate)]
    hashes = [hashlib.sha256(program).hexdigest() for program in kernels]
    if hashes[0] == BASE_KERNEL:
        for name in ("peer/execution", "peer/worker", "core/peer_control", "core/peer_reader",
                     "core/peer_exchange", "core/peer_receipt", "core/rank"):
            relative = f"src/popperpad/{name}.py"
            if (baseline / relative).read_bytes() != (candidate / relative).read_bytes():
                raise ValueError(f"recheck the behavior contract for changed dependency {name}")

    # The old macOS worker can refuse trusted sandbox setup at 128 MiB.
    # Always test the candidate at the requested limit. Only on hosted Macs
    # add a second comparison at the full suite's allowance for *both* arms.
    paired_mib = memory_mib
    if (sys.platform == "darwin" and os.getenv("GITHUB_ACTIONS") == "true"
            and hashes[0] == BASE_KERNEL and memory_mib == 128):
        paired_mib = 512
    print(f"worker-budget candidate={memory_mib} paired={paired_mib} MiB", flush=True)
    count = 0
    for fixture, job in enumerate(fixtures()):
        arms = (1, 0) if fixture % 2 else (0, 1)
        checks = [(index, paired_mib) for index in arms]
        if paired_mib != memory_mib:
            checks.insert(0, (1, memory_mib))
        chunks = (job[1] - job[0] + CHUNK - 1) // CHUNK
        cases = [b"+" * i for i in range(chunks + 1)]
        if chunks > 1:
            cases.append(b"+-+")
        for permits in cases:
            required = expected(job, permits)
            costs = {}
            for index, mib in checks:
                label = f"kernel={hashes[index]} MiB={mib} job={job} input={permits!r}"
                with tempfile.TemporaryDirectory() as folder:
                    try:
                        cpu, wall = child_ns(), time.monotonic_ns()
                        output = child(kernels[index], job, permits, mib, folder)
                        if mib == paired_mib:
                            costs[("before", "after")[index]] = [child_ns() - cpu, time.monotonic_ns() - wall]
                    except RuntimeError as exc:
                        raise RuntimeError(f"{label} {exc}") from exc
                    if output != required or any(Path(folder).iterdir()):
                        raise ValueError(f"trace mismatch {label} {output!r} expected {required!r}")
            if not permits or (chunks > 1 and permits in (b"+", b"+-+")):
                case = {b"": "eof", b"+": "one-eof", b"+-+": "one-stop"}[permits]
                report = dict(case=case, fixture=fixture, memory=paired_mib, costs=costs,
                              frames=hashlib.sha256(required).hexdigest())
                print("worker-refusal", json.dumps(report, sort_keys=True), flush=True)
            count += 1
    print("worker-traces", count, "paired permit streams", *hashes, flush=True)
    return paired_mib
