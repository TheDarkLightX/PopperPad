from __future__ import annotations

import math
from itertools import product

import pytest

from models.peer_market import feedback as f
from tools.feedback_referee import oracle, trace
from tools.measure_feedback import FIXED, check_projection, simulate


def test_endpoint_reduction_and_ties():
    assert check_projection() == 7371
    assert f.minimax(0, 8, 0, 1) == (0, 3)
    n = 10**180
    assert f.minimax(n, n+5, 0, 2*n) == (n+1, 5)
    assert f.minimax(n, 3, 0, 2*n) == (3, 0)
    for p, cap, low, high in ((2, 8, 0, 4), (5, 8, 2, 6), (5, 1, 2, 6)):
        x, value = oracle(p, cap, low, high)
        assert f.minimax(p+n, cap+n, low+n, high+n) == (x+n, value)
    for args in ((-1, 1, 1, 1), (0, True, 0, 1), (0, 1, 1, 0)):
        with pytest.raises(ValueError):
            f.minimax(*args)


def test_velocity_and_table_columns():
    assert f.CURVE == tuple(round(8 * math.exp(-math.exp(-(r-3)/2))) for r in range(10))
    for previous, last, older, age, raw in product((0, 4, 8), range(-4, 5), range(-4, 5), range(3), (0, 4, 8)):
        state = f.State(previous, last, older)
        reading = f.Reading(raw, age, 0, 0, 8)
        e = max(-4, min(4, raw - previous))
        index = 2 * age + int(last * e < 0)
        for column, method in enumerate(("track", "pi", "pid")):
            policy = tuple(column if k == index else (column + 1) % 3 for k in range(6))
            assert f.advise(policy, state, reading) == f.advise(method, state, reading)


def test_immediate_local_cut_and_fresh_restart():
    for rule in (*FIXED, (1,) * 6):
        high = f.State(8, 3, 2)
        for age, hold in ((3, False), (0, True), (2, True)):
            assert f.advise(rule, high, f.Reading(999, age, 0, 0, 8, hold)) == f.State()
        assert f.advise(rule, high, f.Reading(80, 0, 0, 0, 1)).level == 1
        assert f.advise(rule, f.State(), f.Reading(999, 2, 1, 0, 8)).level <= 2
    for rule in ((1,)*5, (True,)*6, (3,)*6, "unknown"):
        with pytest.raises(ValueError):
            f.advise(rule, f.State(), f.Reading(1, 0, 0, 0, 8))
    with pytest.raises(ValueError):
        f.advise("track", f.State(2, -5), f.Reading(1, 0, 0, 0, 8))
    with pytest.raises(ValueError):
        f.advise("track", f.State(2), f.Reading(1, 0, -1, 0, 8))


def test_estimator_contains_honest_queue_even_after_holds():
    for seed, rule in product(range(8), FIXED):
        row = simulate(rule, trace(seed, 48))
        assert row.score == 4 * row.waiting + 2 * row.idle + row.movement + 12 * row.final
