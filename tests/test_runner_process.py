import hashlib
import os
import sys
import time

import pytest

from popperpad.cas import ContentAddressedStore
from popperpad.refs import CheckStatus
from popperpad.runner import run_recipe

pytestmark = pytest.mark.skipif(os.name != "posix", reason="uses POSIX executables and sessions")


def _tool(directory, text):
    directory.mkdir()
    path = directory / "popper-tool"
    path.write_text(f"#!/bin/sh\necho {text}\n")
    path.chmod(0o755)
    return path


def _sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _run(tmp_path, recipe):
    return run_recipe(cas=ContentAddressedStore(root=tmp_path / "cas"), recipe={"expect": {"exit_code": 0}, **recipe})


@pytest.fixture
def host_tool(tmp_path, monkeypatch):
    tool = _tool(tmp_path / "host", "host")
    monkeypatch.setenv("PATH", f"{tool.parent}{os.pathsep}{os.environ['PATH']}")
    return tool


def test_the_recorded_tool_is_the_one_the_recipe_path_selects(tmp_path, host_tool):
    chosen = _tool(tmp_path / "recipe", "recipe")
    result = _run(tmp_path, {
        "argv": ["popper-tool"], "requires": ["popper-tool"], "env": {"PATH": str(chosen.parent)},
        "expect": {"exit_code": 0, "stdout_contains": "recipe"},
    })
    assert result.status == CheckStatus.PASS
    recorded = result.toolchain["executables"]["popper-tool"]
    assert recorded["path"] == str(chosen.resolve())
    assert recorded["sha256"].endswith(_sha256(chosen))


def test_relative_path_entries_belong_to_the_recipe_directory(tmp_path, host_tool, monkeypatch):
    _tool(tmp_path / "nearby", "nearby")
    monkeypatch.chdir(tmp_path)
    result = _run(tmp_path, {
        "argv": ["popper-tool"], "env": {"PATH": f"nearby{os.pathsep}{host_tool.parent}"},
        "expect": {"exit_code": 0, "stdout_contains": "host"},
    })
    assert result.status == CheckStatus.PASS
    assert result.toolchain["executables"]["popper-tool"]["path"] == str(host_tool.resolve())


def test_without_an_override_the_host_tool_is_recorded(tmp_path, host_tool):
    result = _run(tmp_path, {"argv": ["popper-tool"]})
    assert result.toolchain["executables"]["popper-tool"]["path"] == str(host_tool.resolve())


def test_a_detached_child_that_keeps_the_output_open_cannot_outlast_the_timeout(tmp_path):
    script = (
        "import subprocess, sys, time;"
        "subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(6)'], start_new_session=True);"
        "time.sleep(6)"
    )
    started = time.monotonic()
    result = _run(tmp_path, {"argv": [sys.executable, "-c", script], "timeout_ms": 500})
    assert result.status == CheckStatus.TIMEOUT
    assert result.reason == "timeout after 500ms"
    assert time.monotonic() - started < 5
