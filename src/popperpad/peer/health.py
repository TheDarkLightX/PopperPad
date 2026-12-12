"""Local sensors for foreground opt-in. Unknown required inputs withhold permission."""
from __future__ import annotations

import ctypes
import re
import subprocess
import sys
from pathlib import Path

from ..core.peer_control import Readings


def _number(file: Path) -> int:
    return int(file.read_text(encoding="ascii").strip())


def _linux_memory(info: str, pressure: str) -> tuple[int, int]:
    free = re.search(r"^MemAvailable:\s+([0-9]+) kB$", info, re.MULTILINE)
    full = re.search(r"^full avg10=([0-9]+)\.([0-9]{2}) ", pressure, re.MULTILINE)
    if not free or not full:
        raise ValueError("missing memory or pressure reading")
    return int(free[1]) << 10, 100 * int(full[1]) + int(full[2])


def _linux() -> Readings:
    memory, pressure = _linux_memory(Path("/proc/meminfo").read_text(),
                                     Path("/proc/pressure/memory").read_text())
    cores, auxiliary = [], []
    for path in Path("/sys/class/hwmon").glob("hwmon*"):
        if (path / "name").read_text().strip() not in ("k10temp", "coretemp", "zenpower"):
            continue
        before = len(cores)
        for label in path.glob("temp*_label"):
            name = label.read_text().strip()
            value = _number(label.with_name(label.name.replace("label", "input")))
            if name == "Tdie" or name.startswith(("Core ", "Package id ")):
                cores.append(value)
            elif name == "Tctl" or name.startswith("Tccd"):
                auxiliary.append(value)
        if len(cores) == before:
            raise ValueError("missing CPU sensor")
    supplies = [(p, (p / "type").read_text().strip())
                for p in Path("/sys/class/power_supply").iterdir()]
    batteries = [p for p, kind in supplies if kind == "Battery"]
    plugged = not batteries or (
        all((p / "status").read_text().strip() in ("Full", "Charging") for p in batteries)
        and any(_number(p / "online") == 1 for p, kind in supplies if kind == "Mains")
    )
    return Readings("linux", memory, plugged, tuple(cores), tuple(auxiliary), pressure)


def _mac_memory(memory: str) -> int:
    size = int(re.search(r"page size of (\d+) bytes", memory)[1])
    if size not in (4096, 16384):
        raise ValueError("unknown page size")
    pages = sum(int(re.search(r"^Pages " + kind + r":\s+([0-9]+)\.$", memory, re.MULTILINE)[1])
                for kind in ("free", "inactive"))
    return pages * size


def _darwin() -> Readings:
    def read(cmd: list[str]) -> str:
        return subprocess.check_output(cmd, timeout=2, text=True, env={"LC_ALL": "C"})

    plugged = "'AC Power'" in read(["/usr/bin/pmset", "-g", "batt"]).splitlines()[0]
    memory = _mac_memory(read(["/usr/bin/vm_stat"]))
    # Query NSProcessInfo.thermalState via the local Objective-C runtime.
    ctypes.CDLL("/System/Library/Frameworks/Foundation.framework/Foundation")
    objc = ctypes.CDLL("/usr/lib/libobjc.A.dylib")
    pointer = ctypes.c_void_p
    for lookup in (objc.objc_getClass, objc.sel_registerName):
        lookup.argtypes = [ctypes.c_char_p]
        lookup.restype = pointer
    send = objc.objc_msgSend
    send.argtypes = [pointer, pointer]
    send.restype = pointer
    cls = objc.objc_getClass(b"NSProcessInfo")
    info = send(cls, objc.sel_registerName(b"processInfo"))
    if not info:
        raise ValueError("process info unavailable")
    send.restype = ctypes.c_long
    return Readings("darwin", memory, plugged, thermal_state=send(info, objc.sel_registerName(b"thermalState")))


def holds() -> tuple[str, ...]:
    try:
        if sys.platform == "linux":
            return _linux().holds()
        if sys.platform == "darwin":
            return _darwin().holds()
    except (OSError, AttributeError, IndexError, TypeError, ValueError, subprocess.SubprocessError):
        return ("sensor_unavailable",)
    return ("unsupported_platform",)


def clear() -> bool:
    return not holds()
