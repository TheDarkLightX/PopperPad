"""A disposable, resource-limited arithmetic child. No network or credential imports."""
from __future__ import annotations

import json
import math
import os
import select
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from ..core.codec import sha256_bytes
from ..core.peer_codec import uint
from ..core.peer_exchange import Caps
from ..core.peer_reader import Problem, result_for


def _line(proc, deadline):
    remaining = deadline - time.monotonic()
    if remaining <= 0 or not select.select([proc.stdout], [], [], remaining)[0]:
        raise TimeoutError("worker deadline")
    line = os.read(proc.stdout.fileno(), 128)
    if not line.endswith(b"\n"):
        raise RuntimeError("isolated worker refused setup or exceeded a limit")
    return line


@contextmanager
def _child(source: bytes, problem: Problem, caps: Caps, home: Path, deadline: float):
    if sha256_bytes(source) != problem.runtime:
        raise ValueError("different kernel")
    numbers = [problem.start, problem.stop, problem.operation, problem.target, problem.modulus]
    argv = [sys.executable, "-I", "-S", "-B", "-c", source.decode("utf8"),
            str(caps.cpu_seconds), str(caps.memory_bytes), json.dumps(numbers)]
    with (
        tempfile.TemporaryDirectory(dir=home) as cwd,
        subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0,
                         close_fds=True, stderr=subprocess.DEVNULL, cwd=cwd, env={}) as proc,
    ):
        try:
            if _line(proc, deadline) != b"ready\n":
                raise RuntimeError("isolation handshake failed")
            yield proc
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait()


def _usage(proc: subprocess.Popen, deadline: float) -> dict[str, int]:
    """Reap this exact child once, including its kernel-reported CPU time and peak RSS."""
    while time.monotonic() < deadline:
        pid, status, stats = os.wait4(proc.pid, os.WNOHANG)
        if pid:
            proc.returncode = os.waitstatus_to_exitcode(status)
            if proc.returncode != 0:
                raise RuntimeError("kernel failed")
            scale = 1 if sys.platform == "darwin" else 1024
            return {"cpu_us": math.ceil((stats.ru_utime + stats.ru_stime) * 1_000_000),
                    "peak_rss_bytes": stats.ru_maxrss * scale}
        time.sleep(0.005)
    raise TimeoutError("worker exit deadline")


def _execute(proc, problem: Problem, deadline: float, allowed, progress) -> tuple[dict, dict]:
    cursor, last = problem.start, 0.0
    while cursor < problem.stop:
        allowed()
        before = time.monotonic()
        if before >= deadline:
            raise TimeoutError("job expired")
        proc.stdin.write(b"+")
        next_cursor, done, witness = json.loads(_line(proc, deadline))
        uint(next_cursor, problem.stop, cursor + 1)
        if type(done) is not bool:
            raise ValueError("invalid progress")
        cursor = next_cursor
        now = time.monotonic()
        if done or now - last >= 1:
            progress("computing", cursor - problem.start)
            last = now
        if done:
            if problem.operation != "two-squares" and cursor != problem.stop:
                raise ValueError("partial result")
            return result_for(problem, witness), _usage(proc, deadline)
        # Duty-cycle each bounded chunk. No new arithmetic until another permit.
        time.sleep(min(0.1, max(0, (now - before) * 4)))
    raise ValueError("missing terminal answer")


def execute(source: bytes, problem: Problem, caps: Caps, home: Path, deadline: float,
            allowed, progress) -> tuple[dict, dict]:
    """Only numeric input and two anonymous pipes cross the worker boundary."""
    allowed()
    with _child(source, problem, caps, home, deadline) as proc:
        answer, usage = _execute(proc, problem, deadline, allowed, progress)
    if (not 0 < usage["peak_rss_bytes"] <= caps.memory_bytes
            or not 0 <= usage["cpu_us"] <= caps.cpu_seconds * 1_000_000):
        raise ValueError(
            f"resource envelope exceeded (peak RSS {usage['peak_rss_bytes']}/{caps.memory_bytes} bytes, "
            f"CPU {usage['cpu_us']}/{caps.cpu_seconds * 1_000_000} us)"
        )
    return answer, usage
