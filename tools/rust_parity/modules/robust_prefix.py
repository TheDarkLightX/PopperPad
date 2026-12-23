"""Plan charts: values, regret, zero-regret prefixes and prefixes within a budget."""

from __future__ import annotations

import json
import random
from collections.abc import Iterator
from typing import Any

from one_change import changed
from parity import ROOT
from plain import plain
from popperpad.core.robust_prefix import PlanChart, Step, plan_values, regret, within_budget, zero_regret


def _chart(cells, root, worlds) -> PlanChart:
    cells = tuple(tuple(Step(tuple(costs), credit, child) for costs, credit, child in steps) for steps in cells)
    return PlanChart(cells=cells, root=root, worlds=worlds)


CALLS = {
    "plan_values": lambda chart: plain(plan_values(_chart(*chart))),
    "zero_regret": lambda chart: plain(zero_regret(_chart(*chart))),
    "within_budget": lambda chart, budget: plain(within_budget(_chart(*chart), tuple(budget))),
    "regret": lambda chart, rules: plain(regret(_chart(*chart), tuple(map(tuple, rules)))),
}


def _shared_charts() -> Iterator[tuple[list[Any], list[int]]]:
    """The charts and budgets that another implementation answered too."""
    recorded = json.loads((ROOT / "vectors" / "zeno_adp_0_8_0.json").read_text(encoding="utf-8"))
    for case in (*recorded["robust_prefix"], *recorded["experiment_charts"]):
        cells = [[[step["costs"], step["credit"], step["child"]] for step in steps] for steps in case["cells"]]
        yield [cells, case["root"], case["worlds"]], case["budget"]


def _answered(chart: list[Any], budget: list[int]) -> Iterator[list[Any]]:
    yield ["zero_regret", chart]
    yield ["within_budget", chart, budget]


def cases() -> Iterator[list[Any]]:
    for name, *arguments in (*_answers(), *_refusals()):
        yield [f"robust_prefix.{name}", *arguments]


def _answers() -> Iterator[list[Any]]:
    for chart, budget in _shared_charts():
        yield from _answered(chart, budget)
    # No plan of the first cell is best in both worlds, so a plan for both worlds has to go around it.
    apart, stop, on = [[[0, 1], 0, None], [[1, 0], 0, None]], [[0, 0], 0, None], [[0, 0], 0, 0]
    for steps in ([on], [on, stop], [stop, on]):
        yield from _answered([[apart, steps], 1, 2], [1, 0])
    # The first step of the last cell has no regret, and leads to a cell where no plan does.
    ends = [[[-2, 0], 0, 1], [[-2, 0], 0, 1]]
    yield ["zero_regret", [[[[[3, -1], 2, None], [[2, 0], 0, None]], [[[0, 2], 2, 0]], ends], 2, 2]]
    huge = 2**70
    wide = [[[[huge, -huge], huge, None], [[0, 0], 1, None]], [[[1, huge], 0, 0], [[-huge, 3], huge, 0], [[1, 1], 0, None]]]
    dead = [[], [[[1, 1], 1, 0], [[2, 1], 3, None]], [[[1, 0], 5, 0], [[0, 1], 1, 1], [[0, 0], 2, 1]]]
    for cells in (wide, dead):
        chart = [cells, len(cells) - 1, 2]
        yield ["plan_values", chart]
        yield from _answered(chart, [huge, 3])
        yield from (["regret", chart, rules] for rules in _rules(cells))


def _rules(cells: list[Any]) -> Iterator[list[list[int]]]:
    """Every way of up to two rules from the last cell, and ways that are none."""
    last = len(cells) - 1
    yield []
    for index, (_costs, _credit, child) in enumerate(cells[last]):
        yield [[last, index]]
        if child is None:
            yield [[last, index], [0, 0]]
        else:
            yield from ([[last, index], [child, after]] for after in range(len(cells[child]) + 1))
    yield from ([[last, len(cells[last])]], [[0, 0]], [[last + 1, 0]], [[last, 0], [last, 0]])


def _refusals() -> Iterator[list[Any]]:
    step = [[1, 2], 1, None]
    chart = [[[step], [[[1, 2], 0, 0]]], 1, 2]
    for path, value in (
        ((0, 0, 0, 0), []), ((0, 0, 0, 1), -1), ((0, 1, 0, 0), []), ((0, 1, 0, 1), -1),  # one step
        ((2,), 0), ((2,), 1), ((2,), 3), ((1,), 2), ((0,), []), ((0,), [[]]), ((0,), [[], []]), ((0, 0), []),
        ((0, 1, 0, 0), [1]), ((0, 1, 0, 2), 1), ((0, 0, 0, 2), 0), ((0, 1, 0, 2), 7),
        ((0, 0), [step, [[1], 1, None], [[1, 1], 1, 4]]), ((0, 0), [step, [[1, 1], 1, 4], [[1], 1, None]]),
        ((0, 1), [[[1], 0, 1]]), ((0, 1), []),
    ):
        yield ["zero_regret", changed(chart, path, value)]
    yield ["zero_regret", [[], 0, 0]]
    yield ["zero_regret", [[[[[], -1, None]]], 0, 1]]
    for budget in ([], [1], [1, 1, 1], [0, -1], [-1, 0], [-1]):
        yield ["within_budget", chart, budget]


def random_call(rng: random.Random) -> list[Any]:
    worlds, most = rng.randint(1, 4), rng.choice((1, 1, 2, 5, 2**65))
    cells = []
    for cell in range(rng.randint(1, 7)):
        steps = [[[rng.randint(rng.choice((0, 0, -most)), most) for _ in range(worlds)], rng.randint(0, rng.choice((1, most))),
                  rng.randrange(cell) if cell and rng.random() < 0.7 else None] for _ in range(rng.choice((0, 1, 2, 3, 4)))]
        cells.append(steps)
    chart = [cells, len(cells) - 1 if rng.random() < 0.8 else rng.randrange(len(cells)), worlds]
    name = rng.choice(("plan_values", "zero_regret", "within_budget", "within_budget", "regret"))
    if rng.random() < 0.08:
        chart = _damaged(rng, chart)
    if name == "within_budget":
        budget = [rng.randint(0, 3 * most) for _ in range(worlds)]
        return [f"robust_prefix.{name}", chart, budget if rng.random() < 0.95 else rng.choice((budget[1:], [*budget, 0], [-1, *budget[1:]]))]
    return [f"robust_prefix.{name}", chart, *([_random_rules(rng, chart)] if name == "regret" else [])]


def _random_rules(rng: random.Random, chart: list[Any]) -> list[list[int]]:
    cells, cell, _worlds = chart
    rules = []
    while cell is not None and cell < len(cells) and cells[cell] and rng.random() < 0.85:
        index = rng.randrange(len(cells[cell]))
        rules.append([cell, index])
        cell = cells[cell][index][2]
    if rules and rng.random() < 0.1:
        rng.choice(rules)[rng.randrange(2)] += rng.choice((1, 5))
    return rules


def _damaged(rng: random.Random, chart: list[Any]) -> list[Any]:
    places: list[tuple[tuple[Any, ...], tuple[Any, ...]]] = [((1,), (len(chart[0]), 0)), ((2,), (0, chart[2] + 1)), ((0,), ([],))]
    for cell, steps in enumerate(chart[0]):
        for index, step in enumerate(steps):
            at = (0, cell, index)
            places += [((*at, 0), ([], step[0][1:], [*step[0], 1])), ((*at, 1), (-1,)), ((*at, 2), (cell, cell + 1))]
    path, values = rng.choice(places)
    return changed(chart, path, rng.choice(values))
