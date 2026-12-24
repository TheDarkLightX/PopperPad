from __future__ import annotations

import json
from pathlib import Path
from typing import Callable

import pytest

from popperpad.cli import main


@pytest.mark.parametrize(
    "arguments",
    [
        lambda root: ["--pad", str(root), "init"],
        lambda root: ["init", "--pad", str(root)],
    ],
    ids=["global-option", "documented-subcommand-option"],
)
def test_init_accepts_pad_before_or_after_subcommand(
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
    arguments: Callable[[Path], list[str]],
) -> None:
    root = tmp_path / "pad"

    assert main(arguments(root)) == 0

    output = json.loads(capsys.readouterr().out)
    assert output == {"ok": True, "pad": str(root.resolve())}
    assert root.is_dir()
    assert (root / "log.jsonl").is_file()
    assert (root / "log.jsonl.lock").is_file()


@pytest.mark.parametrize(
    ("arguments", "message"),
    [
        (["status", "x"], "popperpad: invalid ref\n"),
        (["add", "--json", "none.json"], "popperpad: [Errno 2] No such file or directory: 'none.json'\n"),
        (["checkpoint"], "popperpad: "),
        (["query"], "popperpad: "),
        (["dashboard"], "popperpad: "),
    ],
)
def test_an_error_is_a_message_and_not_a_traceback(
    tmp_path: Path, capsys: pytest.CaptureFixture[str], arguments: list[str], message: str
) -> None:
    pad = ["--pad", str(tmp_path / "pad")]
    assert main([*pad, "init"]) == 0
    capsys.readouterr()
    if arguments[0] in ("checkpoint", "query", "dashboard"):
        (tmp_path / "pad" / "log.jsonl").write_bytes(b"{")
    assert main([*pad, *arguments]) == 1
    shown = capsys.readouterr()
    assert shown.out == ""
    assert shown.err.startswith(message)
    assert shown.err.count("\n") == 1
