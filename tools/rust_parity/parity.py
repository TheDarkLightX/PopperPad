"""Calls to the Python reference, answered the way the Rust program answers them."""

from __future__ import annotations

import importlib
import json
import sys
from pathlib import Path
from types import ModuleType
from typing import Any

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
VECTORS = ROOT / "vectors" / "rust"
sys.path[:0] = [str(ROOT / "src"), str(HERE)]


def module_names() -> list[str]:
    return sorted(path.stem for path in (HERE / "modules").glob("*.py") if path.stem != "__init__")


def load(name: str) -> ModuleType:
    return importlib.import_module(f"modules.{name}")


def answer(module: ModuleType, call: list[Any]) -> dict[str, Any]:
    name, *arguments = call
    function = module.CALLS[name.split(".", 1)[1]]
    try:
        return {"value": function(*arguments)}
    except Exception as error:  # the class and the text are the answer
        return {"error": [type(error).__name__, str(error)]}


def line(value: Any) -> str:
    return json.dumps(value, separators=(",", ":"))


def recorded(name: str) -> str:
    module = load(name)
    return "".join(line({"call": call, "answer": answer(module, call)}) + "\n" for call in module.cases())
