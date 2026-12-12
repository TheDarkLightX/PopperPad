"""One foreground worker per local identity. Holds need two fresh clear readings."""
from __future__ import annotations

from dataclasses import dataclass

from .values import DeeplyImmutable


@dataclass(frozen=True, slots=True)
class Gate(DeeplyImmutable):
    clear_polls: int = 0
    stopped: bool = False

    def poll(self, *, clear: bool | None, live: bool, control: str) -> Gate:
        if self.stopped or live is not True or control not in ("enabled", "paused"):
            return Gate(0, True)
        if control == "paused" or clear is not True:
            return Gate()
        return Gate(min(self.clear_polls + 1, 2))

    @property
    def permitted(self) -> bool:
        return not self.stopped and self.clear_polls == 2


@dataclass(frozen=True, slots=True)
class Readings(DeeplyImmutable):
    """A single sample. Temperature units are millidegrees, PSI is in hundredths of a percent."""
    platform: str
    memory_bytes: int
    plugged: bool
    cores: tuple[int, ...] = ()
    auxiliary: tuple[int, ...] = ()
    full_pressure: int | None = None
    thermal_state: int | None = None

    def holds(self) -> tuple[str, ...]:
        reasons = []
        if type(self.memory_bytes) is not int or self.memory_bytes < 2 << 30:
            reasons.append("memory")
        if self.plugged is not True:
            reasons.append("power")
        if self.platform == "linux":
            if type(self.full_pressure) is not int or not 0 <= self.full_pressure <= 10:
                reasons.append("memory_pressure")
            if not self.cores or any(type(t) is not int or not 5000 <= t <= 53000 for t in self.cores):
                reasons.append("cpu_temperature")
            if any(type(t) is not int or not 5000 <= t <= 80000 for t in self.auxiliary):
                reasons.append("package_temperature")
        elif self.platform == "darwin":
            if type(self.thermal_state) is not int or self.thermal_state != 0:
                reasons.append("thermal_state")
        else:
            reasons.append("unsupported_platform")
        return tuple(reasons)
