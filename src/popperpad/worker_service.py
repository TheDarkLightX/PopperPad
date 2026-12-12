"""Host-side worker lifecycle for owner-budgeted idle execution."""
from __future__ import annotations

import json
import math

from dataclasses import astuple, dataclass
from pathlib import Path
from threading import Event, Lock
from typing import Callable, Protocol

from .core.codec import canonical_json_bytes
from .science import natural


@dataclass(frozen=True)
class Budget:
    cpu_seconds: int
    memory_bytes: int
    disk_bytes: int
    network_bytes: int

    def __post_init__(self):
        if not all(map(natural, astuple(self))):
            raise ValueError("resource limits must be natural integers")

    def permits(self, requested: Budget) -> bool:
        return all(need <= ceiling for need, ceiling in zip(astuple(requested), astuple(self)))


@dataclass(frozen=True)
class Signals:
    user_active: bool | None
    on_battery: bool | None
    too_hot: bool | None

    @property
    def idle(self) -> bool:
        return self.user_active is False and self.on_battery is False and self.too_hot is False


class Sensors(Protocol):
    def read(self) -> Signals: ...


class LinuxSensors:
    """Read operator-selected power and thermal inputs and a desktop activity port."""

    def __init__(self, online: Path, temperature: Path, hot_at_millicelsius: int,
                 user_active: Callable[[], bool | None]):
        if type(hot_at_millicelsius) is not int:
            raise ValueError("thermal threshold must be an integer in millidegrees Celsius")
        self._online, self._temperature = Path(online), Path(temperature)
        self._hot_at, self._activity = hot_at_millicelsius, user_active

    def read(self) -> Signals:
        # Linux power_supply online uses 0 for absent power and 1 for present.
        power = {"0": True, "1": False}.get(self._online.read_text(encoding="ascii").strip())
        try:
            heat = int(self._temperature.read_text(encoding="ascii")) >= self._hot_at
        except ValueError:
            heat = None
        return Signals(self._activity(), power, heat)


class BoundedWire(Protocol):
    def __call__(self, peer: str, request: bytes, *, receive_at_most: int) -> bytes:
        """Authenticate before send and enforce the receive ceiling while reading."""
        ...


class MeteredExchange:
    """Charge canonical application bytes within an owner-supplied budget."""

    def __init__(self, budget_bytes: int, wire: BoundedWire):
        if not natural(budget_bytes):
            raise ValueError("network budget must be a natural integer")
        self._remaining, self._wire = budget_bytes, wire
        self._lock = Lock()

    @property
    def remaining(self) -> int:
        """Only a complete, bounded exchange can release a prior reservation."""
        with self._lock:
            return self._remaining

    def bounded_call(self, peer: str, request: dict, *, wire: BoundedWire, maximum: int) -> dict:
        """Reserve a single route's share under the same application-byte ceiling."""
        if not natural(maximum):
            raise ValueError("invalid route budget")
        with self._lock:
            share = min(maximum, self._remaining)
            self._remaining -= share
        child = MeteredExchange(share, wire)
        try:
            return child(peer, request)
        finally:
            with self._lock:
                self._remaining += child.remaining

    def __call__(self, peer: str, request: dict) -> dict:
        payload = canonical_json_bytes(request)
        with self._lock:
            if len(payload) >= self._remaining:
                raise ValueError("network budget cannot fit request and receipt")
            ceiling = self._remaining - len(payload)
            # An interrupted adapter may already have spent the reserved
            # receive bytes. Release only the unused part of a complete frame.
            self._remaining = 0
            response = self._wire(peer, payload, receive_at_most=ceiling)
            if type(response) is not bytes or len(response) > ceiling:
                raise ValueError("wire response exceeds reserved network budget")
            self._remaining = ceiling - len(response)
        decoded = json.loads(response)
        if not isinstance(decoded, dict) or canonical_json_bytes(decoded) != response:
            raise ValueError("invalid canonical work receipt")
        return decoded


class ActiveWork(Protocol):
    def set_paused(self, paused: bool) -> None: ...
    def stop(self) -> None: ...


class ExecutionHost(Protocol):
    def start(self, work: object, budget: Budget, *, idle: bool) -> ActiveWork:
        """Enforce the full budget before execution or refuse the dispatch."""
        ...


@dataclass(frozen=True)
class WorkOffer:
    work: object
    budget: Budget


class WorkerService:
    """Serialize work admission, quiescing and stop on a single service thread."""

    def __init__(self, limits: Budget, sensors: Sensors, host: ExecutionHost):
        self._limits, self._sensors, self._host = limits, sensors, host
        self._active: ActiveWork | None = None
        self._paused = False
        self._stopped = False

    def _idle(self) -> bool:
        try:
            return self._sensors.read().idle
        except OSError:
            return False

    def offer(self, work: object, budget: Budget) -> bool:
        if self._stopped or self._active is not None:
            return False
        if not self._limits.permits(budget):
            raise ValueError("work exceeds owner resource cap")
        if not self._idle():
            return False
        self._active = self._host.start(work, budget, idle=True)
        self._paused = False
        return True

    def poll(self) -> None:
        if self._stopped or self._active is None:
            return
        paused = not self._idle()
        if paused != self._paused:
            self._active.set_paused(paused)
            self._paused = paused

    def finished(self, work: ActiveWork) -> None:
        """Release the slot only after the host has joined the same work."""
        if self._active is not work:
            raise ValueError("completion does not match active work")
        self._active = None
        self._paused = False

    def stop(self) -> None:
        self._stopped = True
        if self._active is not None:
            self._active.stop()
            self._active = None

    def run(self, next_work: Callable[[], WorkOffer | None], collect: Callable[[ActiveWork], bool],
            stopped: Event, interval_seconds: float) -> None:
        """Run under a caller-selected supervisor. Adapters perform bounded polling."""
        if not math.isfinite(interval_seconds) or interval_seconds <= 0:
            raise ValueError("poll interval must be positive")
        try:
            while not self._stopped and not stopped.is_set():
                self.poll()
                if self._active is not None and not self._paused and not stopped.is_set() and collect(self._active):
                    self.finished(self._active)
                if self._active is None and self._idle() and not stopped.is_set():
                    offer = next_work()
                    if offer is not None and not stopped.is_set():
                        self.offer(offer.work, offer.budget)
                stopped.wait(interval_seconds)
        finally:
            self.stop()
