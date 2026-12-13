"""Exercise scheduling separately from checking answers and granting work."""
from __future__ import annotations

from itertools import combinations, product

import pytest

from popperpad.core.peer_codec import MAX_INT
from popperpad.core.peershare import MAX_HISTORY, MAX_INTERVAL, MAX_PEERS, schedule


def test_small_turns_match_exact_constrained_optimum():
    for n in range(1, 5):
        for scores in product(range(3), repeat=n):
            for size in range(1, n + 1):
                teams = tuple(combinations(range(n), size))
                values = {team: sum(scores[i] for i in team) for team in teams}
                for interval in (1, 2, 4):
                    seen = set()
                    loss_total = 0
                    for turn in range(n * interval):
                        selected, due, loss = schedule(scores, size, interval, turn)
                        assert len(selected) == len(set(selected)) == size
                        assert due is None or due in selected
                        assert due == (turn // interval if turn % interval == interval - 1 else None)
                        point = tuple(sorted(selected))
                        assert values[point] == max(v for t, v in values.items() if due is None or due in t)
                        assert max(values.values()) == values[point] + loss
                        loss_total += loss
                        seen.update(selected)
                    assert seen == set(range(n))
                    assert loss_total <= n * sorted(scores, reverse=True)[size-1]


def test_turns_survive_changing_scores_at_the_limit():
    n = MAX_PEERS
    due_labels = []
    for turn in range(n * MAX_INTERVAL):
        expected = turn // MAX_INTERVAL
        scores = tuple(0 if i == expected else MAX_HISTORY for i in range(n))
        selected, due, loss = schedule(scores, 1, MAX_INTERVAL, turn)
        if (turn + 1) % MAX_INTERVAL:
            assert due is None and loss == 0 and expected not in selected
        else:
            assert selected == (due,) == (expected,) and loss == MAX_HISTORY
            due_labels.append(due)
    assert due_labels == list(range(n))


def test_tradeoff_and_periodicity():
    scores = (9, 3, 0)
    frames = range(12)
    choices = [schedule(scores, 1, 4, t) for t in frames]
    mixed = [selection[0] for selection, _, _ in choices]
    assert mixed == [0] * 7 + [1, 0, 0, 0, 2]
    assert sum(scores[i] for i in mixed) == 93
    assert sum(loss for _, _, loss in choices) == 15
    assert sum(max(scores) for _ in frames) == 108
    assert sum(scores[t % 3] for t in frames) == 48
    for t in frames:
        assert schedule(scores, 1, 4, t + 12) == choices[t]
    assert schedule(scores, 1, 4, MAX_INT) == choices[MAX_INT % 12]


def test_empty_all_tied_and_overprovisioned():
    assert schedule((), 1, 4, 0) == ((), None, 0)
    for turn in range(9):
        assert schedule((0, 0, 0), 1, 1, turn) == ((turn % 3,), turn % 3, 0)
        all_peers, due, loss = schedule((9, 0, 1), 64, 2, turn)
        assert all_peers == (0, 2, 1)
        assert due == (turn // 2 % 3 if turn % 2 else None)
        assert loss == 0


@pytest.mark.parametrize(("scores", "slots", "period", "turn"), [
    ((True,), 1, 4, 0), ((1,) * 65, 2, 1, 0), ((1,), 0, 1, 0), ((1,), 1, 65, 0),
    ((1,), 1, 1, -1), ((1,), 1, 0, 0), ((MAX_HISTORY + 1,), 1, 4, 0),
    ((1,), 1, 4, MAX_INT + 1), ((1,), False, 1, 0), ((1,), 1, 1, 0.0),
])
def test_invalid_schedule_rejected(scores, slots, period, turn):
    with pytest.raises(ValueError):
        schedule(scores, slots, period, turn)
