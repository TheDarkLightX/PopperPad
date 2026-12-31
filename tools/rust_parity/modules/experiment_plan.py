"""The experiment planner: its closed form, and the chart that the closed form replaces."""

from __future__ import annotations

import random
from collections.abc import Iterator
from itertools import permutations
from typing import Any

from one_change import changed
from plain import plain
from popperpad.core.experiment_plan import (
    CandidateCheck,
    ExperimentRequest,
    experiment_chart,
    plan_experiments,
    plan_from_chart,
)
from popperpad.core.result import Reject


def _request(hypotheses, checks, pending_cost, regret_budget) -> ExperimentRequest:
    checks = tuple(CandidateCheck(*check) for check in checks)
    return ExperimentRequest(tuple(hypotheses), checks, pending_cost, regret_budget)


def _if_admitted(solve):
    """The chart is only defined for a request that the planner does not reject."""
    def call(*request) -> Any:
        given = _request(*request)
        plan = plan_experiments(given)
        return plain(plan if isinstance(plan, Reject) else solve(given))
    return call


def _chart(request: ExperimentRequest) -> dict[str, Any]:
    chart, subsets = experiment_chart(request)
    return {"chart": chart, "subsets": [[i for i, check in enumerate(request.checks) if check in ran] for ran in subsets]}


CALLS = {
    "check": lambda *check: plain(CandidateCheck(*check)),
    "plan": lambda *request: plain(plan_experiments(_request(*request))),
    "from_chart": _if_admitted(plan_from_chart),
    "chart": _if_admitted(_chart),
}


def _check(hypothesis: str, verdict: str, cost: int, recipe: str = "r") -> list[Any]:
    return [hypothesis, recipe, verdict, cost]


def cases() -> Iterator[list[Any]]:
    for name, *arguments in (*_checks(), *_answers(), *_refusals()):
        yield [f"experiment_plan.{name}", *arguments]


def _checks() -> Iterator[list[Any]]:
    good = _check("h", "support", 5)
    yield ["check", *good]
    for path, values in (((0,), ("", "é")), ((1,), ("",)), ((2,), ("", "refute", "Support", "neutral")), ((3,), (-(2**70), 0, 1, 1_000_000, 1_000_001, 2**70))):
        for value in values:
            yield ["check", *changed(good, path, value)]
    yield ["check", "", "", "", 0]
    yield ["check", "h", "", "", 0]
    yield ["check", "h", "r", "", 0]


def _answers() -> Iterator[list[Any]]:
    several = [_check("a", "support", 3), _check("b", "refute", 2), _check("a", "refute", 4), _check("b", "support", 2, "s"), _check("a", "support", 3, "t")]
    # Every budget from none to all of the checks' cost, so that each set of checks is the longest that fits for some.
    for pending in (1, 2, 3, 4, 5):
        for budget in (*range(sum(check[3] for check in several) + 1), 1000):
            yield ["plan", ["b", "a"], several, pending, budget]
            yield ["from_chart", ["b", "a"], several, pending, budget]
    yield ["plan", ["a"], [_check("a", "support", 1)], 1, 1]
    for checks in permutations([_check("a", "support", 2), _check("a", "refute", 1)]):
        yield ["plan", ["a"], list(checks), 2, 1]
    yield ["chart", ["a"], [_check("a", "support", 3)], 5, 0]
    yield ["chart", ["b", "a"], several[:4], 5, 0]
    # The largest request, and each number at its limits.
    names = list("abcdef")
    most = [_check(names[number % 6], ("support", "refute")[number // 3 % 2], 1 + number % 3, f"r{number}") for number in range(8)]
    for budget in (0, 3, 1000):
        yield ["plan", names, most, 2, budget]
    expensive = [_check("a", verdict, 1_000_000, recipe) for verdict in ("support", "refute") for recipe in "rs"]
    for pending in (1, 999_999, 1_000_000):
        yield ["plan", ["a"], expensive, pending, 1000]
    pairs = [_check("a", verdict, cost, f"r{cost}") for cost in (500, 501) for verdict in ("support", "refute")]
    for pending in (499, 500, 501):
        for budget in (499, 500, 501):
            yield ["plan", ["a"], pairs, pending, budget]


def _refusals() -> Iterator[list[Any]]:
    good = [["a", "b"], [_check("a", "support", 3), _check("b", "support", 3)], 5, 1]
    wrong = (
        ((0,), ([], ["a", "a"], ["a", "b", "c", "d", "e", "f"], ["a", "b", "c", "d", "e", "f", "g"], ["a", "b", "c", "d"] * 2, [""])),
        ((1,), ([], [_check("a", "support", 3)] * 2, *([_check("a", "support", 1, f"r{number}") for number in range(count)] for count in (8, 9)))),
        ((1, 0, 0), ("c",)),
        ((2,), (-(2**70), 0, 1, 1_000_000, 1_000_001, 2**70)),
        ((3,), (-(2**70), -1, 0, 1_000, 1_001, 2**70)),
    )
    for path, values in wrong:
        for value in values:
            yield ["plan", *changed(good, path, value)]
    # The first reason counts.
    worst = [[], [], 0, -1]
    for upto in range(5):
        for call in ("plan", "from_chart", "chart"):
            yield [call, *good[:upto], *worst[upto:]] if call == "plan" or upto < 4 else [call, *good]
    yield ["plan", ["a"], good[1], 0, -1]
    yield ["plan", *changed(good, (1, 0), _check("", "", 0))]
    yield ["plan", [], [_check("a", "support", 0)], 0, 0]


def random_call(rng: random.Random) -> list[Any]:
    if rng.random() < 0.1:
        good = _check(rng.choice("ab"), rng.choice(("support", "refute")), rng.choice((1, 7, 1_000_000)))
        path, value = rng.choice((((0,), ""), ((1,), ""), ((2,), "x"), ((3,), 0), ((3,), 1_000_001), ((3,), 1_000_000)))
        return ["experiment_plan.check", *changed(good, path, value)]
    name = rng.choice(("plan", "plan", "plan", "plan", "plan", "from_chart", "chart"))
    most_checks, most_names = (8, 6) if name == "plan" else (5, 3) if rng.random() < 0.05 else (3, 3)
    names = rng.sample("abcdef", rng.randint(1, most_names))
    top = rng.choice((2, 5, 5, 30, 1000, 1_000_000))
    checks = [_check(rng.choice(names), rng.choice(("support", "refute")), rng.randint(1, top), rng.choice("rst"))
              for _ in range(rng.randint(1, most_checks))]
    unique = [check for number, check in enumerate(checks) if check not in checks[:number]]
    request = [names, unique, rng.randint(1, top), rng.choice((0, rng.randint(0, min(1000, 3 * top)), 1000))]
    if rng.random() < 0.1:
        path, value = rng.choice((
            ((0,), []), ((0,), names * 2), ((0,), list("abcdefg")), ((1,), []), ((1,), unique * 2), ((1,), checks * 8), ((1, 0, 0), "z"), ((1, 0, 2), "x"),
            ((1, 0, 3), 0), ((2,), 0), ((2,), 1_000_001), ((3,), -1), ((3,), 1001), ((3,), 2**64),
        ))
        request = changed(request, path, value)
    return [f"experiment_plan.{name}", *request]
