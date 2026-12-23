"""Most commands never draw a UI or open a connection, so starting the CLI must not load the code for either."""
import json
import os
import subprocess
import sys
from pathlib import Path

import popperpad
from popperpad import cli


def _loaded_after(statement):
    code = f"{statement}; import json, sys; print(json.dumps(sorted(sys.modules)))"
    env = {**os.environ, "PYTHONPATH": str(Path(popperpad.__file__).parents[1]), "PYTHONDONTWRITEBYTECODE": "1"}
    done = subprocess.run([sys.executable, "-c", code], env=env, capture_output=True, text=True, check=True)
    return set(json.loads(done.stdout.splitlines()[-1]))


def test_starting_the_cli_loads_no_ui_or_network_code():
    loaded = _loaded_after("import popperpad.cli")
    assert "popperpad.pad" in loaded
    assert loaded.isdisjoint({"textual", "rich", "urllib.request", "http.client", "ssl"})


def test_the_dashboard_command_still_draws(tmp_path, capsys):
    assert cli.main(["--pad", str(tmp_path / "pad"), "dashboard"]) == 0
    assert "PopperPad Dashboard" in capsys.readouterr().out


def test_the_tui_command_still_launches_the_ui(tmp_path, monkeypatch):
    from popperpad import tui

    launched = []
    monkeypatch.setattr(tui, "run_tui", launched.append)
    pad = str(tmp_path / "pad")
    assert cli.main(["--pad", pad, "tui"]) == 0
    assert launched == [pad]
