"""One-shot rank computation under the real portable check and Linux limits."""
import os
import sys
from pathlib import Path

import pytest

from test_round2_science import LEAN_SECONDS, RUNTIME, rank_offer, signed_rank, team

# The fixture's request identifies the first positive rank. The memory
# ceiling allows this interpreter's existing virtual mappings to start.
CHECKED_RANK = 1
PAGE_SIZE = os.sysconf("SC_PAGESIZE") if sys.platform == "linux" else 0


@pytest.mark.skipif(sys.platform != "linux", reason="idle policy and rlimits are Linux-specific")
def test_rank_child_enforces_budget_and_returns_checked_offer(team):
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
    # Linux statm field one measures virtual pages. The parent already
    # imports the science and test frameworks, so its footprint accommodates
    # the bare child interpreter. Reuse the fixture's cold-start deadline.
    covered_memory = int(Path("/proc/self/statm").read_text(encoding="ascii").split()[0]) * PAGE_SIZE
    run = host.start(work, Budget(LEAN_SECONDS, covered_memory, 0, 0), idle=True)
    try:
        offer = run.result(timeout=LEAN_SECONDS)
        assert offer == rank_offer(ref, witness=CHECKED_RANK)
        assert science.verify_rank(ref, offer) == offer
    finally:
        run.stop()
