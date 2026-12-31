"""The leaderboard of score events."""

from __future__ import annotations

import random
from collections.abc import Iterator
from itertools import pairwise
from typing import Any

from one_change import MISSING, changed
from popperpad.gamification import aggregate_score_events
from popperpad.schemas import SCHEMA_GAMIFICATION_SCORE_EVENT_V1


def _aggregate(events, point_kind, domain_ref, event_kinds, strict) -> Any:
    return aggregate_score_events(
        events, point_kind=point_kind, domain_ref=domain_ref,
        event_kinds=None if event_kinds is None else set(event_kinds), strict=strict,
    )


CALLS = {"aggregate": _aggregate}


A, B, D, E, S = ("sha256:" + letter * 64 for letter in "12345")
EVENT = {
    "schema": SCHEMA_GAMIFICATION_SCORE_EVENT_V1, "event_id": "one", "agent_ref": "ann", "event_kind": "proof_accepted", "point_kind": "xp",
    "point_delta": 5, "subject_ref": S, "domain_ref": D, "evidence_refs": [E], "token_reward": "none",
    "anti_abuse": {"verifier_required": True, "sybil_risk": 0.5}, "truth_boundary": "gamification_only",
}
VALUES = (MISSING, None, "", "x", A, "sha256:" + "A" * 64, "badge", "boundary_found", 0, -1, 2**70, 1.0, -0.5, float("nan"), True, [], [A], [A, "x"], {}, {"a": 1})


def _event(agent: str = "ann", points: int = 5, **more: Any) -> dict[str, Any]:
    return EVENT | {"agent_ref": agent, "point_delta": points} | more


def cases() -> Iterator[list[Any]]:
    for events, *question in _boards():
        yield ["gamification.aggregate", events, *question]
    fine = _event("bob", 1)
    for path in (*((name,) for name in EVENT), ("evidence_refs", 0), ("anti_abuse", "verifier_required"), ("anti_abuse", "sybil_risk")):
        for value in VALUES:
            if value is MISSING and path[-1] == 0:
                value = 7
            damaged = changed(EVENT, path, value)
            yield ["gamification.aggregate", [damaged], None, None, None, True]
            if value is None or value == 7:
                yield ["gamification.aggregate", [fine, damaged, fine], None, None, None, False]
    # Of two faults, the one that is checked first is told.
    for first, second in pairwise(ORDER):
        broken = changed(changed(EVENT, first, WRONG), second, WRONG)
        yield ["gamification.aggregate", [broken], None, None, None, True]


WRONG: Any = 1.5
ORDER = (
    ("schema",), ("event_id",), ("agent_ref",), ("event_kind",), ("point_kind",), ("point_delta",), ("subject_ref",), ("domain_ref",), ("evidence_refs",),
    ("token_reward",), ("anti_abuse", "verifier_required"), ("truth_boundary",),
)


def _boards() -> Iterator[list[Any]]:
    """Events, the point kind, domain and event kinds asked for, and whether an invalid event is an error."""
    kinds = ("artifact_preserved", "boundary_found", "counterexample_verified", "curation_used", "proof_accepted", "quest_completed",
             "recipe_maintained", "reproduction_completed")
    every = [_event(agent, points, event_kind=kind, point_kind=points_of)
             for (agent, points), kind in zip((("bob", 1), ("ann", 2), ("ann", -2), ("cat", 2**70), ("cat", 1), ("ann", 0), ("bob", 1), ("dan", 2)), kinds)
             for points_of in ("badge", "reputation", "season_score", "streak", "xp")]
    yield [[], None, None, None, True]
    yield [every, None, None, None, True]
    for kind in ("badge", "xp", "none", ""):
        yield [every, kind, None, None, True]
    # Rows of equal points are ordered by agent, kind of points and domain. No domain counts as the text "None".
    ties = [_event(agent, 3, point_kind=kind, domain_ref=domain) for agent in ("bob", "ann") for kind in ("xp", "badge") for domain in (D, None, B)]
    ties.append({key: value for key, value in _event("ann", 0).items() if key != "domain_ref"})
    for domain in (None, B, D, A):
        yield [ties, None, domain, None, True]
    for asked in ([], ["proof_accepted"], ["quest_completed", "boundary_found"], ["none"]):
        yield [every, None, None, asked, False]
    yield [[*every, *ties], "xp", D, ["proof_accepted", "quest_completed"], True]
    yield [[{}, _event()], None, None, None, False]
    yield [[_event(), {}], None, None, None, True]


def random_call(rng: random.Random) -> list[Any]:
    events = []
    for _ in range(rng.randrange(9)):
        event = _event(rng.choice(("ann", "bob", "Bob", "", "é")), rng.choice((0, 1, 1, 2, -1, rng.randint(-(2**66), 2**66))),
                       event_kind=rng.choice(("proof_accepted", "curation_used", "boundary_found")), point_kind=rng.choice(("xp", "badge")),
                       domain_ref=rng.choice((None, A, B)))
        if rng.random() < 0.08:
            path = rng.choice((*((name,) for name in event), ("evidence_refs", 0), ("anti_abuse", "verifier_required"), ("anti_abuse", "sybil_risk")))
            value = rng.choice(VALUES)
            event = changed(event, path, None if value is MISSING and path[-1] == 0 else value)
        events.append(event)
    filters = [rng.choice(asked) if rng.random() < 0.3 else None for asked in (
        ("xp", "badge", "x"), (A, B, D), ([], ["proof_accepted"], ["curation_used", "boundary_found"]),
    )]
    return ["gamification.aggregate", events, *filters, rng.random() < 0.7]
