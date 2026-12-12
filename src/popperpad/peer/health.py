"""Local sensors for foreground opt-in. Unknown required inputs withhold permission."""
from __future__ import annotations

import ctypes
import re
import subprocess
import sys
from pathlib import Path


def _number(file: Path) -> int:
    return int(file.read_text(encoding="ascii").strip())


def _linux() -> bool:
    free = next(line for line in Path("/proc/meminfo").read_text().splitlines()
                if line.startswith("MemAvailable:"))
    pressure = Path("/proc/pressure/memory").read_text().splitlines()[1]
    if int(free.split()[1]) < 2 * 1024 * 1024 or float(pressure.split()[1][6:]) > 0.1:
        return False
    sensors = []
    for path in Path("/sys/class/hwmon").glob("hwmon*"):
        if (path / "name").read_text().strip() not in ("k10temp", "coretemp", "zenpower"):
            continue
        labels = list(path.glob("temp*_label"))
        if not labels:
            return False
        for label in labels:
            name = label.read_text().strip()
            value = _number(label.with_name(label.name.replace("label", "input")))
            if name == "Tctl":
                if not 5000 <= value <= 80000:
                    return False
            elif name == "Tdie" or name.startswith(("Core ", "Package id ")):
                sensors.append(value)
    if not sensors or not all(5000 <= value <= 53000 for value in sensors):
        return False
    power = Path("/sys/class/power_supply")
    if not power.is_dir():
        return False
    supplies = [(p, (p / "type").read_text().strip()) for p in power.iterdir()]
    batteries = [p for p, kind in supplies if kind == "Battery"]
    if any((p / "status").read_text().strip() not in ("Full", "Charging") for p in batteries):
        return False
    return not batteries or any(_number(p / "online") == 1 for p, kind in supplies if kind == "Mains")


def _darwin() -> bool:
    def read(cmd: list[str]) -> str:
        return subprocess.check_output(cmd, timeout=2, text=True, env={"LC_ALL": "C"})

    if "AC Power" not in read(["/usr/bin/pmset", "-g", "batt"]).splitlines()[0]:
        return False
    memory = read(["/usr/bin/vm_stat"])
    page_size = int(re.search(r"page size of (\d+) bytes", memory).group(1))
    pages = sum(int(re.search(r"Pages " + kind + r":\s+(\d+)", memory).group(1))
                for kind in ("free", "inactive"))
    if pages * page_size < 2 << 30:
        return False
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
        return False
    send.restype = ctypes.c_long
    return send(info, objc.sel_registerName(b"thermalState")) == 0


def clear() -> bool | None:
    try:
        if sys.platform == "linux":
            return _linux()
        if sys.platform == "darwin":
            return _darwin()
    except (OSError, AttributeError, IndexError, StopIteration, ValueError, subprocess.SubprocessError):
        return None
    return None
