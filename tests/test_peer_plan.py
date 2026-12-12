"""The reference enumerates distinct assignments without using the planner."""
from dataclasses import replace
from itertools import product

import pytest
from test_peer_roundtrip import order, serving

from popperpad.core.peer_exchange import Selection
from popperpad.core.peer_plan import Slot, allocate_slots, inputs, verify
from popperpad.peer.client import runtime_id
from popperpad.peer.identity import initialize, load_key

A, B, C = ("01" * 32, "02" * 32, "03" * 32)
JOBS = tuple("sha256:" + str(i) * 64 for i in range(4))


def optimum(devices, slots):
    if not devices:
        return 0
    (who, cap), *tail = devices
    best = optimum(tail, slots)
    for slot in slots:
        if (not slot.target or slot.target == who) and cap >= slot.steps:
            best = max(best, 1 + optimum(tail, tuple(s for s in slots if s != slot)))
    return best


def test_small_assignment_space_including_equal_capacities_and_unreachable_work():
    for capacities in [(1, 1, 2), (3, 2, 1)]:
        devices = tuple(zip((A, B, C), capacities))
        options = tuple(product((None, A, B, C), (1, 2, 4)))
        for triple in product(options, repeat=3):
            slots = tuple(Slot(JOBS[i], key, size, i + 1) for i, (key, size) in enumerate(triple))
            plan = allocate_slots(devices, slots)
            assert len(plan.assignments) == optimum(devices, slots)
            assert plan == allocate_slots(devices[::-1], slots[::-1])


def test_dedicated_jobs_leave_shared_work_for_another_device_and_cover_is_checked():
    slots = (Slot(JOBS[0], None, 1, 1), Slot(JOBS[1], A, 1, 2))
    devices = ((A, 1), (B, 2))
    plan = allocate_slots(devices, slots)
    assert plan.assignments == ((A, JOBS[1]), (B, JOBS[0]))
    with pytest.raises(ValueError, match="ineligible"):
        verify(devices, slots, replace(plan, assignments=((A, JOBS[0]), (B, JOBS[1]))))
    with pytest.raises(ValueError, match="uncovered"):
        verify(devices, slots, replace(plan, cover_devices=(B,), cover_jobs=(JOBS[0],)))
    with pytest.raises(ValueError):
        allocate_slots(devices, slots + slots)
    with pytest.raises(ValueError):
        allocate_slots(devices + devices, slots)


def test_plan_uses_only_live_matching_signed_publications_and_never_reserves(tmp_path):
    publisher = initialize(tmp_path / "source")
    owner = load_key(tmp_path / "source")
    with serving(tmp_path / "source") as peer:
        jobs = [order(peer, owner, who, "gift", 0) for who in (None, A, B, C, None, B, C)]
        before = peer.lookup("number-theory")[0]
        offers = peer.catalog("number-theory")
        selectors = tuple(Selection("number-theory", publisher, key, "gift", 0, runtime_id(), cap, "rank")
                          for key, cap in ((A, 32), (B, 31)))
        eligible = inputs(selectors, offers, peer.clock())
        assert {s.job for s in eligible} == {jobs[0], jobs[1], jobs[4]}
        assert inputs(selectors, offers, 10000) == ()
        assert peer.lookup("number-theory")[0] == before
        with pytest.raises(ValueError, match="batch"):
            peer.call("offers", topic="number-theory", jobs=jobs)
