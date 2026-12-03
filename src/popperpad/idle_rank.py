"""Linux execution host for signed, closed rank slices."""
from __future__ import annotations

import json
import math
import signal
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .core.codec import canonical_json_bytes, sha256_bytes
from .science import RANK_CHECKER, Science, natural
from .worker_service import Budget


@dataclass(frozen=True)
class RankWork:
    manifest: str
    runtime: str
    start: int
    stop: int
    checked_stop: int
    operation: str
    target: int
    modulus: int | None

    @classmethod
    def from_lease(cls, science: Science, grant: dict[str, Any], *, checked_stop: int | None = None) -> RankWork:
        ref, record, attempt = (grant[key] for key in ("manifest", "record", "attempt"))
        science.check_manifest(ref, record)
        if record["checker"] != RANK_CHECKER:
            raise ValueError("idle host requires a checked rank manifest")
        spec = record["spec"]
        lo, hi = spec["domain"]
        start, stop = attempt["start"], attempt["stop"]
        if checked_stop is None:
            checked_stop = stop
        predicate = spec["predicate"]
        target = predicate["target"] if predicate["op"] == "equals" else predicate["remainder"]
        numbers = (start, stop, checked_stop, target)
        modulus = predicate.get("modulus")
        # Keep results within a native signed word. This also bounds the child
        # reply to one short line, well below POSIX's minimum atomic pipe write.
        if (not all(natural(n) and n <= sys.maxsize for n in numbers)
                or not lo <= start < checked_stop <= stop <= hi
                or (modulus is not None and modulus > sys.maxsize)):
            raise ValueError("rank slice exceeds the idle host's native-word boundary")
        return cls(ref, spec["runtime"], start, stop, checked_stop, predicate["op"], target, modulus)

    def offer(self, witness: int | None) -> dict[str, Any]:
        output = {"witness": witness}
        return {"manifest": self.manifest, "runtime": self.runtime, "start": self.start, "stop": self.stop,
                "checked_stop": self.checked_stop, "output": output,
                "output_hash": sha256_bytes(canonical_json_bytes(output))}


class LinuxRankHost:
    """Run closed rank arithmetic in an idle child with hard CPU and address-space limits."""

    def __init__(self, runtime: str, *, stop_seconds: float):
        if not math.isfinite(stop_seconds) or stop_seconds <= 0:
            raise ValueError("clean-stop deadline must be positive and finite")
        self._runtime, self._stop_seconds = runtime, stop_seconds

    def start(self, work: object, budget: Budget, *, idle: bool) -> RankExecution:
        if sys.platform != "linux" or not idle:
            raise ValueError("idle rank host requires Linux idle scheduling")
        if not isinstance(work, RankWork) or work.runtime != self._runtime:
            raise ValueError("work requires the pinned rank runtime")
        if budget.cpu_seconds <= 0 or budget.memory_bytes <= 0:
            raise ValueError("idle worker requires CPU and memory resource capacity")
        argument = json.dumps([work.start, work.checked_stop, work.operation, work.target, work.modulus])
        child = Path(__file__).with_name("_idle_rank_child.py")
        process = subprocess.Popen(
            [sys.executable, "-I", "-B", str(child), str(budget.cpu_seconds), str(budget.memory_bytes), argument],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            close_fds=True,
        )
        return RankExecution(process, work, self._stop_seconds)


class RankExecution:
    def __init__(self, process: subprocess.Popen, work: RankWork, stop_seconds: float):
        self._process, self._work, self._stop_seconds = process, work, stop_seconds
        self._paused = False

    def set_paused(self, paused: bool) -> None:
        if self._process.poll() is None:
            self._process.send_signal(signal.SIGSTOP if paused else signal.SIGCONT)
            self._paused = paused

    def done(self) -> bool:
        return self._process.poll() is not None

    def result(self, *, timeout: float) -> dict[str, Any]:
        output, _ = self._process.communicate(timeout=timeout)
        if self._process.returncode:
            raise RuntimeError("bounded rank worker failed or exhausted its limits")
        return self._work.offer(json.loads(output))

    def stop(self) -> None:
        if self._process.poll() is None:
            self._process.terminate()
            if self._paused:
                self.set_paused(False)
        try:
            self._process.communicate(timeout=self._stop_seconds)
        except subprocess.TimeoutExpired:
            self._process.kill()
            self._process.communicate()
