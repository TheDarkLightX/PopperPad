from __future__ import annotations

from dataclasses import replace
from itertools import permutations, product

import pytest

from popperpad.core import peer_pool as p
from tools.measure_pool import inputs, measure

ALICE, BOB, CAROL = (f"{i:064x}" for i in range(3))


def test_every_match_and_every_prefix():
    outcome = measure()
    assert outcome["panels"] == (2 + 4 + 8) * sum(4**m for m in range(5))
    assert outcome["queries"] == (2*2 + 4*3 + 8*4) * sum(4**m for m in range(5))
    for name in ("unweighted", "first_fit", "largest_first"):
        assert min(outcome[name + "_win"], outcome[name + "_tie"]) > 0


def test_intersections_and_permutations():
    devices, needs = inputs((5, 1, 3), ((1, 8), (3, 7), (1, 9), (5, 6)))
    a = p.allocate(devices, needs)
    assert a.points == 24
    assert p.verify(devices, needs, a, 2).points == 17
    assert p.verify(devices, needs, a, 0).assignments == ()
    for ds, ns in product(permutations(devices), permutations(needs)):
        assert p.allocate(ds, ns) == a


def test_certificate_is_checked_independently():
    devices, needs = inputs((1, 2), ((1, 3), (2, 4), (2, 2)))
    a = p.allocate(devices, needs)
    prices = ((needs[0].job, 2), (needs[1].job, 2), (needs[2].job, 0))
    broken = replace(a.plan, assignments=a.plan.assignments[:1])
    for bad in (replace(a, worker_prices=((ALICE, 2), (BOB, 1)), job_prices=prices),
                replace(a, worker_prices=((ALICE, 2), (ALICE, 1))),
                replace(a, job_prices=prices[:-1]), replace(a, points=True),
                replace(a, worker_prices=((ALICE, -1), (BOB, 3))),
                replace(a, plan=broken)):
        with pytest.raises(ValueError):
            p.verify(devices, needs, bad, 1)
    for invalid in (-1, True, 65):
        with pytest.raises(ValueError):
            p.verify(devices, needs, a, invalid)


def test_sizes_duplicates_empty_and_no_eligible_work():
    devices, needs = inputs((1,)*64, ((1, p.MAX_POINTS),)*512)
    a = p.allocate(devices, needs)
    assert a.points == p.MAX_POINTS * 64
    assert p.verify(devices, needs, a, 16).points == p.MAX_POINTS * 16
    for ds, ns in ((devices, needs + needs[:1]), (devices + devices[:1], needs),
                   (devices[:1]*2, needs), (devices, needs[:1]*2), ((), needs)):
        with pytest.raises(ValueError):
            p.allocate(ds, ns)
    assert p.allocate(devices, ()).points == 0
    assert p.allocate(devices, (replace(needs[0], steps=2),)).points == 0
    for bad in (0, -1, True, p.MAX_POINTS + 1):
        with pytest.raises(ValueError):
            replace(needs[0], points=bad)


def test_proportional_service_retains_rounding_and_own_work():
    assert p.apportion(ALICE, 42, ()) == p.Shares((), 42)
    assert p.apportion(ALICE, 10, ((BOB, 2), (ALICE, 1))) == p.Shares(((BOB, 6),), 4)
    assert p.apportion(ALICE, 0, ((BOB, 1),)) == p.Shares((), 0)
    for budget, b, c in product((0, 1, 7, 12, p.MAX_INT), range(1, 5), range(1, 5)):
        split = p.apportion(ALICE, budget, ((BOB, b), (CAROL, c), (ALICE, 3)))
        same = p.apportion(ALICE, budget, ((ALICE, 3), (CAROL, c), (BOB, b)))
        full = p.apportion(ALICE, budget, ((BOB, b+c), (ALICE, 3)))
        assert split == same
        assert sum(x for _, x in split.awards) + split.retained == budget
        assert full.retained <= split.retained <= full.retained + 1
    for bad in (((BOB, 1), (BOB, 2)), ((CAROL, 0),), ((ALICE, True),)):
        with pytest.raises(ValueError):
            p.apportion(ALICE, 1, bad)
