"""The answers the Rust tests replay are the answers this Python code gives today."""

from __future__ import annotations

import sys
from pathlib import Path

import pytest

TOOL = Path(__file__).resolve().parents[1] / "tools" / "rust_parity"


@pytest.mark.skipif(sys.version_info[:2] != (3, 12), reason="some texts of the json module differ between versions")
def test_recorded_answers_are_current(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.syspath_prepend(str(TOOL))
    import parity

    names = parity.module_names()
    assert {path.stem for path in parity.VECTORS.glob("*.jsonl")} == set(names)
    for name in names:
        assert (parity.VECTORS / f"{name}.jsonl").read_text(encoding="utf-8") == parity.recorded(name), name
