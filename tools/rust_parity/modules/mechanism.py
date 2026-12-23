"""Economic guards, over exact amounts and over the plain numbers of the first released interface."""

from __future__ import annotations

import random
from collections.abc import Iterator
from itertools import product
from typing import Any

from plain import plain
from popperpad import mechanism as legacy
from popperpad.core import mechanism
from popperpad.core.values import Amount

INFINITY, NAN = float("inf"), float("nan")


def _treasury(name, *amounts) -> dict[str, Any]:
    epoch = mechanism.TreasuryEpoch(name, *map(Amount, amounts))
    return {"name": epoch.name, "margin": mechanism.treasury_margin(epoch), "solvent": mechanism.treasury_solvent(epoch)}


def _budget(budget_id, *amounts) -> mechanism.ResourceBudget:
    return mechanism.ResourceBudget(budget_id, *map(Amount, amounts))


def _earn(name, *amounts) -> dict[str, Any]:
    path = mechanism.EarnPath(name, *map(Amount, amounts))
    return {"name": path.name, "margin": mechanism.earn_margin(path)}


def _certificate(name, payment, *facts) -> dict[str, Any]:
    case = mechanism.CertificateCase(name, Amount(payment), *facts)
    return {"name": case.name, "payable": mechanism.certificate_payable(case)}


def _legacy(function, kind):
    """An amount is written ``{"amount": atoms}``, so that it differs from a plain integer."""
    def call(*given) -> Any:
        value = function(kind("legacy", *(Amount(one["amount"]) if isinstance(one, dict) else one for one in given)))
        return {"amount": value.atoms} if isinstance(value, Amount) else value
    return call


CALLS = {
    "treasury": _treasury,
    "resource_cost": lambda *budget: plain(mechanism.resource_cost(_budget(*budget))),
    "resource_budget_covered": lambda *budget: mechanism.resource_budget_covered(_budget(*budget)),
    "earn": _earn,
    "certificate": _certificate,
    "truth_boundary": lambda *facts: mechanism.truth_boundary_holds(mechanism.TruthBoundaryInputs(*facts)),
    "legacy_treasury_margin": _legacy(legacy.treasury_margin, legacy.TreasuryEpoch),
    "legacy_treasury_solvent": _legacy(legacy.treasury_solvent, legacy.TreasuryEpoch),
    "legacy_resource_cost": _legacy(legacy.resource_cost, legacy.ResourceBudget),
    "legacy_resource_budget_covered": _legacy(legacy.resource_budget_covered, legacy.ResourceBudget),
    "legacy_earn_margin": _legacy(legacy.earn_margin, legacy.EarnPath),
    "legacy_certificate_payable": _legacy(legacy.certificate_payable, legacy.CertificateCase),
}


MOST = 2**128 - 1  # the largest amount
FIELDS = {"treasury": 4, "resource_cost": 6, "resource_budget_covered": 6, "earn": 2, "certificate": 1}
LEGACY = {"treasury_margin": 4, "treasury_solvent": 4, "resource_cost": 6, "resource_budget_covered": 6, "earn_margin": 2, "certificate_payable": 1}


def cases() -> Iterator[list[Any]]:
    for name, *arguments in (*_exact_cases(), *_legacy_cases()):
        yield [f"mechanism.{name}", *arguments]


def _exact_cases() -> Iterator[list[Any]]:
    for name, count in FIELDS.items():
        flags = [True, True, False] if name == "certificate" else []
        # Powers of ten, so that the answer shows which amount went where, and each of them at its limits.
        amounts = [10**place for place in range(count)]
        yield [name, "one", *amounts, *flags]
        yield [name, "", *amounts, *flags]
        yield [name, "", *[-1] * count, *flags]
        for place in range(count):
            for value in (-1, 0, 1, MOST, MOST + 1):
                yield [name, "one", *amounts[:place], value, *amounts[place + 1:], *flags]
        for low in range(count):
            yield [name, "one", *[1] * low, *[-1, MOST + 1, -1, MOST + 1, -1, MOST + 1][:count - low], *flags]
    for balance in (9, 10, 11):
        yield ["treasury", "one", balance, 5, 7, 8]
        yield ["resource_budget_covered", "one", balance, 1, 2, 3, 4, 0]
        yield ["earn", "one", balance, 10]
    yield ["resource_cost", "one", 0, MOST - 1, 1, 0, 0, 0]
    yield ["resource_cost", "one", 0, MOST - 1, 1, 0, 0, 1]
    yield ["resource_budget_covered", "one", MOST, *[MOST] * 5]
    for flags in product((False, True), repeat=3):
        yield from (["certificate", "one", payment, *flags] for payment in (0, 1))
        yield from (["truth_boundary", *flags, last] for last in (False, True))


# Sums of floats show the order of the additions and how the rounding errors are made up for.
ROWS: tuple[tuple[Any, ...], ...] = (
    (0, 0, 0, 0, 0, 0), (1, 10, 100, 1000, 10**4, 10**5), (100, 1, 2, 3, 4, 90), (100, 1, 2, 3, 4, 91), (0.5, 1, 2.25, 3, 4.125, 5),
    (0.1, 0.2, 0.3, 0.4, 0.5, 0.6), (0.3, 0.1, 0.1, 0.1, 0, 0), (0.5, 0.1, 0.1, 0.1, 0.1, 0.1), (-0.0, -0.0, -0.0, -0.0, -0.0, -0.0),
    (1.0, 1e16, 1.0, -1e16, 1.0, 1e-9), (1.0, 1, 1e100, 1, -1e100, 0.5), (1e308, 1e308, 1e308, -1e308, -1e308, 1), (0.0, 1e308, -1e308, -1e308, 1e308, 1e308),
    (INFINITY, INFINITY, 1, 2, 3, 4), (1, 2, INFINITY, -INFINITY, 3, 4), (NAN, 1, 2, 3, 4, 5), (1, NAN, 2, 3, 4, 5), (1, 0.5, NAN, INFINITY, 4, 5),
    (2**63, 2**63 - 1, 1, 0.5, 1, 1), (2**70, 2**70, 2**70, 2**70, 2**70, 2**70), (2**70, 0.5, 2**63 - 1, 2**63, 0.25, 1), (2**53 + 1, 2**53 + 1, 0.5, 1, 1, 1),
    (0.5, 0.1, 0.1, 2**64, 0.1, 0.1), (0.5, 0.1, 0.1, -(2**63), 0.1, 0.1), (0.5, 0.1, 0.1, 0.1, 0.1, -(2**63) - 1), (0.1, 2**1024, 0.5, 1, 1, 1),
    (0.1, 0.5, 2**1024, 1, 1, 1), (2**1024, 2**1024, 2**1024, 0.5, 0, 0), (2**1024, 0.5, 0, 0, 0, 0), (2**1024, INFINITY, 0, 0, 0, 0), (2**1024, NAN, 0, 0, 0, 0),
    (-(2**1024), 0.5, 0, 0, 0, 0), (-(2**1024), -INFINITY, 0, 0, 0, 0), (2**53, 2.0**53, 0, 0, 0, 0), (2**53 + 1, 2.0**53, 0, 0, 0, 0), (2**53 - 1, 2.0**53, 0, 0, 0, 0),
    (2.0**53, 2**53 + 1, 0, 0, 0, 0), (-1, 0, 0, 0, 0, 0), (0.0, 0, 0, 0, 0, 0), (5e-324, 0, 0, 0, 0, 0), (1, 1e308, 1e308, 0, 0, 0), (0.0, -1e308, -1e308, 1e308, 1e308, 0.1),
    (0, 2**1023, 2**1023, 0.5, 1, 1),
    # What rounding lost is added back when an integer beyond 64 bits arrives, and nothing is made up for after it.
    (1e20, 8000.0, 8000.0, 2**64, -1e20, 1.0), (1e20, 2**64, 8000.0, 8000.0, -1e20, 1.0), (8000.0, 8000.0, 1e20, 2**63, -1e20, 1.0),
    (8000.0, 8000.0, 1e20, 2**63 - 1, -1e20, 1.0), (1e20, 8000.0, 8000.0, -(2**63), -1e20, 1.0), (1e20, 8000.0, 8000.0, -(2**63) - 1, -1e20, 1.0),
    # A half between two floats is rounded to the even one, and just above it up.
    (0, 2**54 + 2, 0.5, 0, 0, 0), (0, 2**54 + 3, 0.5, 0, 0, 0), (0, 2**54 + 6, 0.5, 0, 0, 0), (0, 2**80 + 2**27, 0.5, 0, 0, 0), (0, 2**80 + 2**27 + 1, 0.5, 0, 0, 0),
)


def _legacy_cases() -> Iterator[list[Any]]:
    for name, count in LEGACY.items():
        flags = [True, True, False] if name == "certificate_payable" else []
        for row in ROWS:
            yield [f"legacy_{name}", *row[:count], *flags]
            if name == "resource_cost":
                yield [f"legacy_{name}", 0, *row[:5]]
        atoms = [{"amount": 10**place} for place in range(count)]
        yield [f"legacy_{name}", *atoms, *flags]
        yield [f"legacy_{name}", *[{"amount": MOST}] * count, *flags]
        for place in range(count if count > 1 else 0):
            yield [f"legacy_{name}", *atoms[:place], 1, *atoms[place + 1:], *flags]
    for flags in product((False, True), repeat=3):
        yield from (["legacy_certificate_payable", payment, *flags] for payment in (0, 1, 0.5, -0.0, {"amount": 0}, {"amount": 1}))


def _random_number(rng: random.Random, kind: str) -> Any:
    if kind == "amount":
        return {"amount": rng.choice((0, rng.randrange(10), rng.randrange(2**126), rng.randint(0, MOST)))}
    if kind == "int":
        return rng.choice((rng.randint(-9, 9), rng.randint(-(2**65), 2**65), rng.choice((-1, 1)) * 2**rng.randrange(80) + rng.randint(-1, 1)))
    if kind == "float":
        return rng.choice((rng.random(), rng.uniform(-10, 10), rng.uniform(-1, 1) * 2.0**rng.randrange(-60, 120), rng.randint(-9, 9) / 10))
    if kind == "rounded":
        return rng.choice((1e20, -1e20, 8000.0, 8000.0, 5000.0, 1e16, 1.0, 1, 2**63 - 1, 2**63, 2**64))
    return rng.choice((INFINITY, -INFINITY, NAN, -0.0, 1e308, -1e308, 5e-324, 2**1023, 2**1024, -(2**1024), 0))


def random_call(rng: random.Random) -> list[Any]:
    flags = [rng.random() < 0.7, rng.random() < 0.7, rng.random() < 0.3]
    if rng.random() < 0.05:
        return ["mechanism.truth_boundary", *flags, rng.random() < 0.6]
    if rng.random() < 0.35:
        name, count = rng.choice(list(FIELDS.items()))
        top = rng.choice((3, 100, 2**64, 2**126, MOST))
        amounts = [rng.randint(0, top) for _ in range(count)]
        if rng.random() < 0.2:
            amounts[rng.randrange(count)] = rng.choice((-1, MOST, MOST + 1))
        return [f"mechanism.{name}", rng.choice(("one", "one", "one", "one", "one", "é", "")), *amounts, *(flags if name == "certificate" else [])]
    name, count = rng.choice(list(LEGACY.items()))
    kinds = rng.choice((("amount",), ("int",), ("float",), ("rounded",), ("int", "float"), ("int", "float", "rounded"), ("int", "float", "strange"), ("int", "float", "amount")))
    return [f"mechanism.legacy_{name}", *(_random_number(rng, rng.choice(kinds)) for _ in range(count)), *(flags if name == "certificate_payable" else [])]
