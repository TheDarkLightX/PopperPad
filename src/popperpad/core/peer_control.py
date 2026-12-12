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
