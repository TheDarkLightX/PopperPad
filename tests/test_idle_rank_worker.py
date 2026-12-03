"""One-shot rank computation under the real portable check and Linux limits."""
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from test_round2_science import LEAN_SECONDS, RUNTIME, rank_offer, signed_rank, team

# The fixture's request identifies the first positive rank. The memory
# ceiling allows this interpreter's existing virtual mappings to start.
CHECKED_RANK = 1
PAGE_SIZE = os.sysconf("SC_PAGESIZE") if sys.platform == "linux" else 0


@pytest.fixture
def interpreter_address_space():
    # Linux statm field one measures virtual pages. The parent already
    # imports the science and test frameworks, so its footprint accommodates
    # the bare child interpreter.
    return int(Path("/proc/self/statm").read_text(encoding="ascii").split()[0]) * PAGE_SIZE


@pytest.mark.skipif(sys.platform != "linux", reason="idle policy and rlimits are Linux-specific")
def test_rank_child_enforces_budget_and_returns_checked_offer(team, interpreter_address_space):
    from popperpad.idle_rank import LinuxRankHost, RankWork
    from popperpad.worker_service import Budget

    science, _ = team
    ref = signed_rank(team, target=CHECKED_RANK)
    record = science.load(ref)
    start, stop = record["spec"]["domain"]
    lease = {"manifest": ref, "record": record, "attempt": {"start": start, "stop": stop}}
    work = RankWork.from_lease(science, lease)
    host = LinuxRankHost(RUNTIME, stop_seconds=LEAN_SECONDS)
    with pytest.raises(ValueError, match="resource"):
        host.start(work, Budget(0, PAGE_SIZE, 0, 0), idle=True)
    run = host.start(work, Budget(LEAN_SECONDS, interpreter_address_space, 0, 0), idle=True)
    try:
        offer = run.result(timeout=LEAN_SECONDS)
        assert offer == rank_offer(ref, witness=CHECKED_RANK)
        assert science.verify_rank(ref, offer) == offer
    finally:
        run.stop()


@pytest.mark.skipif(sys.platform != "linux", reason="idle policy and rlimits are Linux-specific")
def test_rank_child_sets_owner_process_limits(interpreter_address_space):
    from popperpad import idle_rank

    # Observe the live kernel limits after the production child entry point
    # returns. The interpreter and all changed limits belong to this subprocess.
    inspect_limits = """
import json
import resource
import runpy
import sys

sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
print(json.dumps([resource.getrlimit(limit) for limit in (
    resource.RLIMIT_CPU, resource.RLIMIT_AS, resource.RLIMIT_FSIZE,
)]))
"""
    child = Path(idle_rank.__file__).with_name("_idle_rank_child.py")
    # A singleton slice gives the smallest admitted successful calculation.
    slice_input = json.dumps([CHECKED_RANK, CHECKED_RANK + 1, "equals", CHECKED_RANK, None])
    result = subprocess.run(
        [sys.executable, "-I", "-B", "-c", inspect_limits, str(child), str(LEAN_SECONDS),
         str(interpreter_address_space), slice_input],
        check=True, capture_output=True, text=True, timeout=LEAN_SECONDS,
    )
    output, limits = result.stdout.splitlines()
    assert json.loads(output) == CHECKED_RANK
    cpu, memory, disk = json.loads(limits)
    assert cpu == [LEAN_SECONDS, LEAN_SECONDS], "worker CPU limit differs from owner cap"
    assert memory == [interpreter_address_space, interpreter_address_space], (
        "worker address-space limit differs from owner cap"
    )
    assert disk == [0, 0], "closed rank worker regular-file output limit is not zero"
