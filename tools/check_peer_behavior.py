"""Run the same finite streams of permits against two trusted child sources.

The installed supervisor suppresses child diagnostics. These synthetic fixtures
keep stderr visible on failure. No identity, service or work journal is used.
"""
from __future__ import annotations

import hashlib
import json
import math
import subprocess
import sys
import tempfile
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

    count = 0
    for job in fixtures():
        chunks = (job[1] - job[0] + CHUNK - 1) // CHUNK
        cases = [b"+" * i for i in range(chunks + 1)]
        if chunks > 1:
            cases.append(b"+-+")
        for permits in cases:
            required = expected(job, permits)
            for index, program in enumerate(kernels):
                label = f"kernel={hashes[index]} job={job} input={permits!r}"
                with tempfile.TemporaryDirectory() as folder:
                    try:
                        output = child(program, job, permits, memory_mib, folder)
                    except RuntimeError as exc:
                        raise RuntimeError(f"{label} {exc}") from exc
                    if output != required or any(Path(folder).iterdir()):
                        raise ValueError(f"trace mismatch {label} {output!r} expected {required!r}")
            count += 1
    print("worker-traces", count, "paired permit streams", *hashes, flush=True)
