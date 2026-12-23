"""The in-memory index: records and questions in any order."""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from popperpad.index import PadIndex


def _ask(edges: dict[str, Any], question) -> dict[str, Any]:
    """A question's answer, and the edges it read. Sets are shown sorted, and so are the lists made from them."""
    asked: list[str] = []

    def lookup(ref: str) -> Any:
        asked.append(ref)
        return edges.get(ref)

    answer = question(lookup)
    return {"asked": sorted(asked), "answer": answer}


def _run(named: dict[str, Any], steps: list[list[str]]) -> list[Any]:
    """What each question answers. Steps name the log records, the logs and the stores of edges that they use."""
    index, shown = PadIndex(), []
    for step, *given in steps:
        if step == "insert":
            index.on_record(named[given[0]])
        elif step == "rebuild":
            index.rebuild_from_log(named[given[0]])
        elif step == "schema":
            shown.append(sorted(index.refs_by_schema(*given)))
        elif step == "targets":
            target, store = given
            shown.append(_ask(named[store], lambda look, to=target: sorted(index.edges_by_target(to, object_lookup=look))))
        else:
            shown.append(_ask(named[given[0]], lambda look: {
                ref: sorted(map(list, ways)) for ref, ways in index.semantic_adjacency(object_lookup=look).items()
            }))
    return shown


CALLS = {"run": _run}


A, B, K, L = ("sha256:" + letter * 64 for letter in "1289")
EDGE, RECIPE = "popperpad/edge/v1", "popperpad/recipe/v1"


def _record(ref: Any, schema: Any = EDGE, **more: Any) -> dict[str, Any]:
    return {"op": "add_object", "obj_ref": ref, "obj_schema": schema, **more}


def _edge(from_ref: Any, to_ref: Any, tag: Any = "↦", kind: Any = "semantic") -> dict[str, Any]:
    return {"edge_type": kind, "from_ref": from_ref, "to_ref": to_ref, "tag": tag}


NAMED = {
    "empty log": [],
    "log": [_record(L), _record(K, authority_scope="import_quarantined")],
    "K": _record(K),
    "L": _record(L),
    "quarantined K": _record(K, authority_scope="import_quarantined"),
    "recipe K": _record(K, RECIPE),
    "old": {K: _edge(A, B, "≅"), L: _edge(A, B)},
    "new": {K: _edge(B, A), L: None},
}
# These questions tell all states of the index apart that any later steps can tell apart.
QUESTIONS = [["schema", EDGE], ["schema", RECIPE], ["targets", B, "new"], ["adjacency", "new"]]
ACTIONS = [
    *(["insert", record] for record in ("K", "L", "quarantined K", "recipe K")),
    *(["rebuild", log] for log in ("empty log", "log")),
    *(question for store in ("old", "new") for question in (["targets", B, store], ["adjacency", store])),
]


def _every_action_in_every_state() -> Iterator[list[Any]]:
    """Reach each state once, by the shortest steps, and show what it answers after each action."""
    ways: list[list[Any]] = [[]]
    seen = [_run(NAMED, QUESTIONS)]
    for way in ways:
        steps = []
        for action in ACTIONS:
            steps += [["rebuild", "empty log"], *way, action, *QUESTIONS]
            state = _run(NAMED, [*way, action, *QUESTIONS])[-len(QUESTIONS):]
            if state not in seen:
                seen.append(state)
                ways.append([*way, action])
        yield [NAMED, steps]


# One value of every kind that a check of a field tells apart.
VALUES = (None, "", "x", A, EDGE, "add_object", "import_quarantined", "semantic", "≅", 0, 1.5, True, [], [A], {}, {"a": A})


def _without(value: dict[str, Any], name: str) -> dict[str, Any]:
    return {key: child for key, child in value.items() if key != name}


def _damaged_fields() -> Iterator[list[Any]]:
    whole = {"insert": _record(K, authority_scope="local"), "edge": _edge(A, B, "≅")}
    for kind, fields in whole.items():
        for name in fields:
            for changed in (_without(fields, name), *(fields | {name: value} for value in VALUES)):
                record = changed if kind == "insert" else _record(K)
                named = {"record": record, "K": _record(K), "store": {K: changed if kind == "edge" else _edge(A, B)}}
                schemas = [["schema", schema] for schema in (EDGE, "None" if None in changed.values() else str(changed.get("obj_schema", "")))]
                questions = [["targets", B, "store"], ["adjacency", "store"]]
                yield [named, [["insert", "record"], *questions, *schemas]]


def cases() -> Iterator[list[Any]]:
    for arguments in (*_every_action_in_every_state(), *_damaged_fields()):
        yield ["index.run", *arguments]
    loops = {"K": _record(K), "L": _record(L), "store": {K: _edge(A, A, "≅"), L: _edge(A, A)}}
    yield ["index.run", loops, [["insert", "K"], ["insert", "L"], ["targets", A, "store"], ["adjacency", "store"], ["targets", B, "store"]]]
    # A stored edge can be any JSON value.
    for edge in ([], [A], 0, 1.5, True, "", A, None, {}):
        for question in (["targets", B, "store"], ["adjacency", "store"]):
            yield ["index.run", {"K": _record(K), "store": {K: edge}}, [["insert", "K"], question]]


def _random_record(rng: random.Random, refs: list[str]) -> dict[str, Any]:
    record = _record(rng.choice(refs), rng.choice((EDGE, EDGE, EDGE, RECIPE, "x")))
    if rng.random() < 0.4:
        record["authority_scope"] = rng.choice(("local", "import_quarantined"))
    return _randomly_damaged(rng, record, 0.2)


def _randomly_damaged(rng: random.Random, fields: dict[str, Any], chance: float) -> dict[str, Any]:
    if rng.random() >= chance:
        return fields
    name = rng.choice(list(fields))
    return _without(fields, name) if rng.random() < 0.2 else fields | {name: rng.choice(VALUES)}


def random_call(rng: random.Random) -> list[Any]:
    refs = ["sha256:" + letter * 64 for letter in "12345678"[:rng.randint(2, 8)]]
    records = {f"record {number}": _random_record(rng, refs) for number in range(rng.randint(1, 8))}
    logs = {"log": rng.sample(list(records.values()), rng.randrange(len(records) + 1))}
    stores = {
        name: {ref: _randomly_damaged(rng, _edge(rng.choice(refs[:3]), rng.choice(refs[:3]), rng.choice(("↦", "≅")), rng.choice(("semantic", "semantic", "supports"))), 0.2)
               for ref in refs if rng.random() < 0.9}
        for name in ("old", "new")
    }
    if rng.random() < 0.1:  # One at most, because the reference reads the edges in no fixed order.
        stores[rng.choice(("old", "new"))][rng.choice(refs)] = rng.choice(VALUES)
    steps = []
    for _ in range(rng.randint(1, 14)):
        store = rng.choice(("old", "new"))
        steps.append(rng.choice((
            ["insert", rng.choice(list(records))], ["insert", rng.choice(list(records))], ["insert", rng.choice(list(records))],
            ["targets", rng.choice(refs[:3]), store], ["adjacency", store], ["schema", rng.choice((EDGE, RECIPE, "x", "None", ""))],
            ["rebuild", "log"] if rng.random() < 0.3 else ["insert", rng.choice(list(records))],
        )))
    return ["index.run", records | logs | stores, [*steps, *QUESTIONS]]
