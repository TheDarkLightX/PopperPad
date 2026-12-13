"""Local, explicit one-request opt-in for Peershare. No issuer or network."""
from __future__ import annotations

import secrets
import time
from dataclasses import asdict
from pathlib import Path

from ..core.codec import canonical_json_bytes, sha256_bytes
from ..core.peer_codec import decode
from ..core.peer_control import Gate
from ..core.peer_exchange import Caps
from .content import Bundle
from .execution import execute
from .health import clear
from .identity import exclusive, private
from .peershare import _requested
from .publication import seal, share
from .worker import POLL, Controls


def control(home: Path, action: str) -> dict:
    """Separate opt-in from the team worker even with the same home."""
    state = home / "peershare"
    if action == "enable":
        home.mkdir(mode=0o700, exist_ok=True)
        private(home, directory=True)
        state.mkdir(mode=0o700, exist_ok=True)
    elif not state.exists():
        if action == "status":
            return {"state": "disabled", "last": None}
        raise ValueError("enable the Peershare worker first")
    private(home, directory=True)
    controls = Controls(state)
    if action != "status":
        controls.set(action)
    return controls.status()


def solve(home: Path, raw: bytes, expected: str, caps: Caps, out: Path) -> tuple[Bundle, dict]:
    """The user selects both the request digest and local limits afresh."""
    problem = _requested(raw, expected)
    if problem.size > caps.steps:
        raise ValueError("request exceeds step budget")
    source = Path(__file__).with_name("_kernel.py").read_bytes()
    if sha256_bytes(source) != problem.runtime:
        raise ValueError("different kernel")
    state = home / "peershare"
    if not state.exists():
        raise ValueError("enable the Peershare worker first")
    with exclusive(home, "worker"):
        controls = Controls(state)
        enabled, serial = controls.read()
        if enabled != "enabled":
            raise ValueError("Peershare worker is disabled or paused")
        began = time.monotonic()
        deadline = began + caps.wall_seconds
        grant = canonical_json_bytes({
            "domain": "popperpad/peershare-local/1", "request": expected,
            "caps": asdict(caps), "generation": serial, "nonce": secrets.token_hex(16),
        })
        attempt = sha256_bytes(grant)
        gate = Gate()
        count = 0
        last = float("-inf")

        def progress(phase: str, checked: int) -> None:
            nonlocal count
            count = checked
            controls.mark(attempt, phase, count)

        def remaining() -> None:
            if time.monotonic() >= deadline:
                raise TimeoutError("Peershare worker deadline")

        def allowed(*, fresh: bool = False, preflight: bool = False) -> None:
            nonlocal gate, last
            while True:
                remaining()
                if fresh or time.monotonic() - last >= POLL:
                    safe = clear()
                    mode, generation = controls.read()
                    prior = gate.permitted
                    gate = gate.poll(clear=safe, control=mode, live=generation == serial)
                    last = time.monotonic()
                    if gate.stopped or (preflight and not gate.clear_polls):
                        raise ValueError("worker stopped by owner or held by sensors")
                    if prior and not gate.permitted:
                        progress("held", count)
                    if not preflight and not prior and gate.permitted:
                        progress("computing", count)
                if gate.permitted:
                    remaining()
                    return
                time.sleep(POLL)
                fresh = True

        allowed(preflight=True)
        controls.reserve(attempt, expected, grant, serial)
        try:
            result, usage = execute(source, problem, caps, state, deadline, allowed, progress)
            bundle = seal(decode(raw), result)
            usage.update(application_bytes=0, through_exit_us=int((time.monotonic() - began) * 1_000_000))
            controls.record(attempt, usage)
            allowed(fresh=True)
            share(bundle, out)
        except BaseException:
            progress("stopped", count)
            raise
        progress("complete", count)
        return bundle, usage
