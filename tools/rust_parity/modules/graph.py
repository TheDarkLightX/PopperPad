"""Hypothesis status, its provenance and transfer paths, from snapshots and from stored objects."""

from __future__ import annotations

import random
from collections.abc import Iterator
from itertools import combinations, pairwise
from typing import Any

from one_change import MISSING, changed
from plain import plain
from popperpad import graph as objects_graph
from popperpad.core.graph import (
    EvidenceRecord,
    Obligation,
    RecipeRecord,
    SemanticEdge,
    StatusSnapshot,
    TransferSnapshot,
    TruthEdge,
    derive_status,
    find_transfer_paths,
)
from popperpad.core.provenance import ProvenanceResult, derive_provenance


def _status_snapshot(hypothesis, context, accepted, edges, evidence, recipes) -> StatusSnapshot:
    return StatusSnapshot(
        hypothesis_ref=hypothesis,
        context_ref=context,
        accepted_recipe_refs=frozenset(accepted),
        edges=tuple(TruthEdge(*fields, tuple(cited)) for *fields, cited in edges),
        evidence=_evidence(evidence),
        recipes=tuple(RecipeRecord(*fields) for fields in recipes),
    )


def _evidence(records) -> tuple[EvidenceRecord, ...]:
    return tuple(
        EvidenceRecord(ref, recipe, context, tuple(subjects), status)
        for ref, recipe, context, subjects, status in records
    )


def shown_provenance(result: ProvenanceResult) -> dict[str, Any]:
    shown = plain(result) | {"smallest_change": result.smallest_change}
    for side in (result.supports, result.refutes):
        # Derivations with one edge and one evidence record come out of a set. Only edges that share a ref have such.
        shown[side.side]["derivations"].sort(key=lambda one: tuple(one.values()))
        shown[side.side]["single_points_of_failure"] = [cut.kind for cut in side.single_points_of_failure]
        for cut in shown[side.side]["cuts"]:
            cut["size"] = side.cut(cut["kind"]).size
    return shown


def _paths(edges, evidence, from_ref, to_ref, max_depth, require_validated) -> Any:
    snapshot = TransferSnapshot(
        edges=tuple(
            SemanticEdge(ref, start, end, tag, tuple(Obligation(*needed) for needed in obligations), tuple(cited))
            for ref, start, end, tag, obligations, cited in edges
        ),
        evidence=_evidence(evidence),
    )
    return plain(find_transfer_paths(
        snapshot, from_ref=from_ref, to_ref=to_ref, max_depth=max_depth, require_validated=require_validated,
    ))


def _object_paths(edges, from_ref, to_ref, max_depth, require_validated, objects) -> dict[str, Any]:
    asked: list[str] = []

    def lookup(ref: str) -> Any:
        asked.append(ref)
        return objects[ref]  # an evidence object that cannot be read counts as missing

    paths = objects_graph.find_transfer_paths(
        edges, from_ref=from_ref, to_ref=to_ref, max_depth=max_depth, require_validated=require_validated,
        evidence_lookup=lookup,
    )
    return {"asked": asked, "paths": paths}


def _over_objects(derive):
    def call(edges, hypothesis, context, objects, accepted) -> Any:
        return derive(
            edges, hyp_ref=hypothesis, context_ref=context, objects=objects, accepted_recipe_refs=set(accepted),
        )
    return call


CALLS = {
    "status": lambda *snapshot: plain(derive_status(_status_snapshot(*snapshot))),
    "provenance": lambda *snapshot: shown_provenance(derive_provenance(_status_snapshot(*snapshot))),
    "paths": _paths,
    "object_snapshot": lambda *given: plain(_over_objects(objects_graph.status_snapshot)(*given)),
    "object_status": lambda *given: plain(_over_objects(objects_graph.compute_status)(*given)),
    "object_provenance": lambda *given: shown_provenance(_over_objects(objects_graph.compute_provenance)(*given)),
    "object_paths": _object_paths,
    "objects_by_schema": lambda records, objects, schema: plain(
        list(objects_graph.iter_objects_by_schema(records, objects.get, schema))
    ),
}


H, X, S, T, E, F, R, Q, K, L, C, D = ("sha256:" + letter * 64 for letter in "123456789abc")
# One value of every kind that a check of a stored field tells apart.
VALUES = (MISSING, None, "", "x", "PASS", "refute", "neutral", "≅", R, 0, 7, False, True, 0.0, 1.5, [], [R, None, "x", F], {}, {"a": R})
EVIDENCE = ["e", "r", "c", ["h"], "pass"]
EDGE = ["k", "supports", "s", "h", "c", ["e"]]


def _snapshots() -> Iterator[list[Any]]:
    """Status snapshots: hypothesis, context, accepted recipes, edges, evidence and recipes."""
    contexts = (None, "c")
    for kind in ("supports", "refutes"):
        for verdict in ("support", "refute"):
            for asked in contexts:
                for on_edge in contexts:
                    for on_evidence in contexts:
                        yield ["h", asked, ["r"], [changed(changed(EDGE, (1,), kind), (4,), on_edge)],
                               [changed(EVIDENCE, (2,), on_evidence)], [["r", verdict]]]
    base = ["h", "c", ["r"], [EDGE], [EVIDENCE], [["r", "support"]]]
    for path, values in (
        ((0,), ("", "x")), ((1,), ("", "d")), ((2,), ([], ["x"], ["q", "r"])), ((3,), ([],)), ((4,), ([],)), ((5,), ([],)),
        ((3, 0, 0), ("",)), ((3, 0, 2), ("",)), ((3, 0, 3), ("", "x")), ((3, 0, 4), ("",)), ((3, 0, 5), ([], ["x"], ["x", "e", "e"])),
        ((4, 0, 0), ("", "x")), ((4, 0, 1), ("", "x")), ((4, 0, 2), ("",)), ((4, 0, 3), ([], ["x"], ["x", "h", "h"])),
        ((4, 0, 4), ("", "PASS", "Pass", "pAsS", "fail", "pass ", "pas\u017f")),
        ((5, 0, 0), ("", "x")), ((5, 0, 1), ("", "Support", "neutral")),
    ):
        for value in values:
            yield changed(base, path, value)
    # Of two empty texts in one record, the one that is checked first is told.
    for record, names in (((), (0, 1)), ((3, 0), (0, 2, 3, 4)), ((4, 0), (0, 1, 2, 4)), ((5, 0), (0, 1))):
        for first, second in combinations(names, 2):
            yield changed(changed(base, (*record, first), ""), (*record, second), "")
    # The last record of a ref counts, whatever it says. Edges that share a ref all count.
    for other in ((1, "x"), (4, "fail")):
        records = [EVIDENCE, changed(EVIDENCE, other[:1], other[1])]
        yield changed(base, (4,), records)
        yield changed(base, (4,), records[::-1])
    yield changed(base, (5,), [["r", "support"], ["r", "refute"]])
    yield changed(base, (5,), [["r", "refute"], ["r", "support"]])
    yield changed(base, (3,), [EDGE, changed(EDGE, (2,), "a"), EDGE])
    yield changed(base, (3,), [EDGE, changed(EDGE, (1,), "refutes")])
    # An edge that counts on both sides under one ref.
    for source in "st":
        yield ["h", None, ["q", "r"], [EDGE, ["k", "refutes", source, "h", "c", ["f"]]],
               [["e", "r", "c", ["h"], "pass"], ["f", "q", "c", ["h"], "pass"]], [["r", "support"], ["q", "refute"]]]
    # Two sides of up to three edges, listed backwards, that share sources, recipes or evidence in every way.
    recipes = [["r1", "support"], ["r2", "support"], ["q1", "refute"], ["q2", "refute"]]
    evidence = [[ref, recipe, None, ["h"], "pass"] for ref, recipe in
                (("e1", "r1"), ("e2", "r1"), ("e3", "r2"), ("f1", "q1"), ("f2", "q1"), ("f3", "q2"))]
    sides = ((), (("s1", "1"),), (("s1", "1"), ("s2", "1")), (("s1", "1"), ("s2", "2")), (("s1", "1"), ("s1", "3")), (("s2", "13"),),
             (("s2", "2"), ("s1", "31"), ("s3", "1")))
    for supports in sides:
        for refutes in sides:
            edges = [[f"k{number}", "supports", source, "h", None, ["e" + name for name in cited]]
                     for number, (source, cited) in enumerate(supports)]
            edges += [[f"j{number}", "refutes", source, "h", None, ["f" + name for name in cited]]
                      for number, (source, cited) in enumerate(refutes)]
            yield ["h", None, ["r1", "r2", "q1", "q2"], edges[::-1], evidence[::-1], recipes]


def _edges(ways: str) -> list[list[Any]]:
    """``"sa a=t"``: an edge from s to a, and one between a and t that leads both ways."""
    return [[f"{number:02}", way[0], way[-1], "≅" if "=" in way else "↦", [], []] for number, way in enumerate(ways.split())]


def _searches() -> Iterator[list[Any]]:
    """Path searches: edges, evidence, both ends, the longest length and whether every check must have passed."""
    kinds = ("", "{0}{1}", "{1}{0}", "{0}={1}")
    for first in kinds:
        for second in kinds:
            for third in kinds:
                ways = " ".join((first.format("s", "a"), second.format("t", "a"), third.format("t", "s")))
                for depth in (1, 2):
                    yield [_edges(ways), [], "s", "t", depth, False]
    chain = _edges("sa ab bc cd de ef fg gh hi ij jk kt")
    for depth in (-(2**70), -1, 0, 1, 11, 12, 13, 2**70):
        yield [chain, [], "s", "t", depth, False]
    yield [chain, [], "s", "s", 1, True]
    yield [_edges("ss st"), [], "s", "t", 3, False]
    yield [_edges("sa"), [], "s", "t", 3, False]
    # A longer way around a visited node, just within the limit and just beyond it.
    for ways, depth in (("sc ct c=a a=b bt", 4), ("sc ct c=a a=b bt", 3), ("sv vt vc ca cb bt av", 5),
                        ("sv vt vn nr np pq qx rx xv xy yz zt", 7), ("sa sb sc a=b b=c c=a at bt ct", 4)):
        yield [_edges(ways)[::-1], [], "s", "t", depth, False]
    passed = [["x", "x", None, [], "PASS"], ["y", "y", "c", ["h"], "pass"], ["z", "z", None, [], "fail"], ["w", "x", None, [], "pass"]]

    def proved(ref: str, start: str, end: str, needs: str, has: str, tag: str = "↦") -> list[Any]:
        return [ref, start, end, tag, [[f"need-{recipe}", recipe] for recipe in needs], list(has)]

    for needs, has in (("x", ""), ("x", "x"), ("x", "w"), ("x", "y"), ("x", "ayx"), ("z", "z"), ("xzy", "yx"), ("xyx", ""), ("", "x")):
        for strict in (False, True):
            yield [[proved("2", "s", "a", needs, has), proved("1", "a", "t", "y", "y")], passed, "s", "t", 2, strict]
    detour = [proved("1", "s", "t", "z", "z", "≅"), proved("2", "s", "a", "", ""), proved("3", "t", "a", "y", "y", "≅")]
    # Edges with one ref lead to different places, but the last one says what is open.
    twins = [proved("1", "s", "t", "xz", "x"), proved("1", "s", "a", "x", "yx"), proved("2", "a", "t", "", "")]
    for edges in (detour, twins, [twins[1], twins[0], twins[2]]):
        for strict in (False, True):
            yield [edges, passed, "s", "t", 3, strict]
    yield [[proved("1", "s", "t", "x", "x")], [*passed, ["x", "x", None, [], "fail"]], "s", "t", 1, True]
    search = [[proved("1", "s", "t", "x", "x")], passed[:1], "s", "t", 1, True]
    for path in ((0, 0, 0), (0, 0, 1), (0, 0, 2), (0, 0, 3), (0, 0, 4, 0, 0), (0, 0, 4, 0, 1), (1, 0, 0), (1, 0, 1), (1, 0, 2), (1, 0, 4)):
        yield changed(search, path, "")
    for record, names in (((0, 0), (0, 1, 2, 3)), ((0, 0, 4, 0), (0, 1))):
        for first, second in combinations(names, 2):
            yield changed(changed(search, (*record, first), ""), (*record, second), "")


def _truth_objects() -> tuple[dict[str, Any], dict[str, Any], dict[str, Any]]:
    edge = {"schema": "popperpad/edge/v1", "edge_type": "supports", "from_ref": S, "to_ref": H, "context_ref": C, "evidence_refs": [E]}
    evidence = {"schema": "popperpad/evidence/v1", "recipe_ref": R, "context_ref": C, "subject_refs": [H], "result": {"status": "PASS"}}
    recipe = {"schema": "popperpad/recipe/v1", "verdict_on_pass": "support"}
    return edge, evidence, recipe


def _semantic_edge() -> dict[str, Any]:
    needed = {"obligation_id": "proof", "recipe_ref": R}
    return {"edge_type": "semantic", "from_ref": S, "to_ref": T, "tag": "↦", "obligations": [needed], "evidence_refs": [E]}


def _object_cases() -> Iterator[list[Any]]:
    edge, evidence, recipe = _truth_objects()
    whole = [[[K, edge]], H, C, {E: evidence, R: recipe}, [R]]
    for call in ("object_status", "object_provenance", "object_snapshot"):
        yield [call, *whole]
        for place, value in ((1, "x"), (2, "x"), (2, None), (3, {}), (3, {E: None, R: [recipe]}), (4, []), (4, [Q, R])):
            yield [call, *changed(whole, (place,), value)]
        yield [call, [[K, edge | {"edge_type": "refutes"}]], H, C, {E: evidence, R: recipe | {"verdict_on_pass": "refute"}}, [R]]
    # Of two faults, the one that is checked first is told.
    no_status, neutral = evidence | {"result": {}}, recipe | {"verdict_on_pass": "neutral"}
    yield ["object_snapshot", whole[0], "x", "x", *whole[3:]]
    yield ["object_snapshot", *whole[:3], {E: no_status, R: neutral}, [R]]
    yield ["object_snapshot", [["", edge]], *whole[1:3], {E: no_status, R: neutral}, [R]]
    # Edges stay in the order given. Evidence and recipes are read in the order of their refs.
    refs = ["sha256:" + digit * 64 for digit in "7315986240"]
    many = [[K, edge | {"evidence_refs": refs[:6]}], [L, edge | {"evidence_refs": refs[4:]}]]
    yield ["object_snapshot", many, H, None, dict.fromkeys(refs[::-1], evidence) | dict.fromkeys((R, Q, D, L), recipe), [L, D, Q, R]]
    twice = [[L, edge | {"evidence_refs": [F, E, F]}], [K, edge]]
    yield ["object_snapshot", twice, H, None, {F: evidence | {"context_ref": None}, E: evidence, R: recipe, Q: recipe}, [Q, R]]
    yield ["object_snapshot", [["", edge]], H, None, {}, []]
    yield ["object_snapshot", [], H, None, {"": recipe, "r": recipe}, ["r", ""]]
    for value in VALUES:
        for name in edge:
            yield ["object_snapshot", [[K, changed(edge, (name,), value)]], H, None, {}, []]
        for path in (*((name,) for name in evidence), ("result", "status")):
            yield ["object_snapshot", [[K, edge]], H, None, {E: changed(evidence, path, value)}, []]
        for name in recipe:
            yield ["object_snapshot", [], H, None, {R: changed(recipe, (name,), value)}, [R]]

    semantic = _semantic_edge()
    search = [[[K, semantic]], S, T, 2, True, {E: evidence}]
    yield ["object_paths", *search]
    for place, value in ((1, "x"), (2, "x"), (3, 0), (3, 13), (4, False), (5, {}), (5, {E: None})):
        yield ["object_paths", *changed(search, (place,), value)]
    yield ["object_paths", *changed(changed(search, (1,), "x"), (3,), 0)]
    nameless = [[K, semantic | {"obligations": [{"recipe_ref": R}]}]]
    yield from (["object_paths", nameless, S, T, depth, True, {}] for depth in (0, 1))
    # What is no obligation is passed over, and the obligation beside it stays open.
    beside = [[K, semantic | {"obligations": [None, {"obligation_id": "o", "recipe_ref": R}], "evidence_refs": []}]]
    yield from (["object_paths", beside, S, T, 2, validated, {}] for validated in (True, False))
    for damaged in ({}, evidence | {"recipe_ref": None}, evidence | {"result": {"status": "fail"}}):
        yield ["object_paths", *changed(search, (5,), {E: damaged})]
    nodes = ["sha256:" + digit * 64 for digit in "0123456789abc"]
    chain = [[near, semantic | {"from_ref": near, "to_ref": far, "obligations": []}] for near, far in pairwise(nodes)]
    for depth in (-1, 0, 1, 11, 12, 13):
        yield ["object_paths", chain, nodes[0], nodes[min(max(depth, 1), 12)], depth, True, {}]
    several = [[L, semantic | {"evidence_refs": [F, E, F]}], [K, semantic]]
    yield ["object_paths", several, S, T, 1, False, {}]
    for value in VALUES:
        for path in (*((name,) for name in semantic), ("obligations", 0), ("obligations", 0, "obligation_id"), ("obligations", 0, "recipe_ref")):
            yield ["object_paths", [[K, changed(semantic, path, value)]], S, T, 1, False, {}]

    record = {"op": "add_object", "obj_ref": K, "obj_schema": "popperpad/edge/v1"}
    stored = {K: edge, L: recipe, S: None, T: [edge], "x": edge, "None": edge}  # the last two are under no ref
    records = [record, *(record | {"obj_ref": ref} for ref in (T, S, F, L, K, "x", None)), {}, record | {"op": "add_blob"},
               record | {"obj_schema": "popperpad/recipe/v1"}, record | {"obj_schema": None}]
    for schema in ("popperpad/edge/v1", "popperpad/recipe/v1", "x"):
        yield ["objects_by_schema", records, stored, schema]


def cases() -> Iterator[list[Any]]:
    for snapshot in _snapshots():
        yield ["graph.status", *snapshot]
        yield ["graph.provenance", *snapshot]
    for search in _searches():
        yield ["graph.paths", *search]
    for name, *arguments in _object_cases():
        yield [f"graph.{name}", *arguments]


def _some(rng: random.Random, items, most: int) -> list[Any]:
    return [rng.choice(items) for _ in range(rng.randrange(most + 1))]


def _random_snapshot(rng: random.Random) -> list[Any]:
    contexts = rng.choice(((None,), (None,), ("c",), (None, "c", "d")))
    recipes = [[f"r{number}", rng.choice(("support", "refute"))] for number in range(rng.randint(1, 4))]
    evidence = [[f"e{rng.choice((number, number, number, 0))}", rng.choice(recipes)[0], rng.choice(contexts),
                 rng.choice((["h"], ["h"], ["x", "h"], ["x"])), rng.choice(("pass", "pass", "PASS", "fail"))]
                for number in range(rng.randrange(7))]
    edges = [_random_edge(rng, number, contexts, evidence, dict(recipes)) for number in range(rng.randrange(8))]
    for items in (recipes, evidence, edges):
        rng.shuffle(items)
    accepted = sorted({ref for ref, _ in recipes if rng.random() < 0.9} | set(_some(rng, ("x",), 1)))
    return ["h", rng.choice((None, *contexts)), accepted, edges, evidence, recipes]


def _random_edge(rng: random.Random, number: int, contexts, evidence, verdicts: dict[str, str]) -> list[Any]:
    kind, cited = rng.choice(("supports", "refutes")), _some(rng, [f"e{one}" for one in range(6)], 5)
    if evidence and rng.random() < 0.7:  # cite one record that the edge can count on
        ref, recipe, *_ = rng.choice(evidence)
        kind = verdicts[recipe] + "s"
        cited.append(ref)
    return [f"k{rng.choice((number, number, number, 0))}", kind, f"s{rng.randrange(3)}", rng.choice(("h", "h", "h", "h", "x")),
            rng.choice(contexts), cited]


def _random_search(rng: random.Random) -> list[Any]:
    nodes, recipes = "stabcdef"[:rng.randint(2, 8)], "xyz"
    edges = [[f"{rng.choice((number, number, number, 0)):02}", rng.choice(nodes), rng.choice(nodes), rng.choice(("↦", "↦", "≅")),
              [[f"n{recipe}", recipe] for recipe in _some(rng, recipes, rng.choice((0, 0, 2)))], _some(rng, recipes + "w", 3)]
             for number in range(rng.randrange(13))]
    evidence = [[ref, rng.choice(ref + "xyz"), None, [], rng.choice(("pass", "Pass", "fail"))] for ref in "xyz"]
    rng.shuffle(edges)
    depth = rng.choice((1, 2, 3, 3, 4, 5, 6, 12, rng.randint(-1, 14)))
    return [edges, evidence, "s", rng.choice(("t", "t", "t", "t", nodes[-1])), depth, rng.random() < 0.5]


def _blanked(rng: random.Random, value: list[Any]) -> list[Any]:
    """The same arguments with one text of the snapshot made empty. An edge's side stays one of the two."""
    path: tuple[Any, ...] = ()
    here: Any = value
    while isinstance(here, list):
        if not here:
            return value
        at = rng.randrange(len(here))
        path, here = (*path, at), here[at]
    is_side = here in ("supports", "refutes")
    return value if is_side or not isinstance(here, str) else changed(value, path, "")


NAMES = {name: "sha256:" + format(number, "064x") for number, name in enumerate(
    ["h", "c", "d", *(letter + str(number) for letter in "resk" for number in range(8))], 1)}


def _stored(value: Any) -> Any:
    """Short names as real refs."""
    if isinstance(value, list):
        return [_stored(child) for child in value]
    return NAMES.get(value, value)


def _damaged(rng: random.Random, stored: dict[str, Any]) -> dict[str, Any]:
    """An object with another value at a random place, or without it."""
    path: tuple[Any, ...] = ()
    here: Any = stored
    while isinstance(here, (dict, list)) and here and (not path or rng.random() < 0.7):
        key = rng.choice(list(here)) if isinstance(here, dict) else rng.randrange(len(here))
        path, here = (*path, key), here[key]
    return changed(stored, path, rng.choice(VALUES))


def _random_objects(rng: random.Random) -> list[Any]:
    hypothesis, context, accepted, edges, evidence, recipes = _stored(_random_snapshot(rng))
    stored_edges = [[ref, {"schema": "popperpad/edge/v1", "edge_type": kind, "from_ref": start, "to_ref": end, "context_ref": on, "evidence_refs": cited}]
                    for ref, kind, start, end, on, cited in edges]
    objects = {ref: {"schema": "popperpad/evidence/v1", "recipe_ref": recipe, "context_ref": on, "subject_refs": subjects, "result": {"status": status}}
               for ref, recipe, on, subjects, status in evidence}
    objects |= {ref: {"schema": "popperpad/recipe/v1", "verdict_on_pass": verdict} for ref, verdict in recipes}
    if rng.random() < 0.5 and stored_edges:
        edge = rng.choice(stored_edges)
        edge[1] = _damaged(rng, edge[1])
    if rng.random() < 0.5:
        ref = rng.choice(list(objects))
        objects[ref] = rng.choice((None, [])) if rng.random() < 0.1 else _damaged(rng, objects[ref])
    if rng.random() < 0.03:
        hypothesis = "h"
    if rng.random() < 0.03:
        context = "c"
    return [stored_edges, hypothesis, context, objects, accepted]


def _random_object_search(rng: random.Random) -> list[Any]:
    node = {name: "sha256:" + name.encode().hex().zfill(64) for name in "stabcdefxyzw"}
    edges, evidence, start, end, depth, strict = _random_search(rng)
    stored_edges = [[f"sha256:{ref:0>64}", {
        "edge_type": "semantic", "from_ref": node[near], "to_ref": node[far], "tag": tag,
        "obligations": [{"obligation_id": name, "recipe_ref": node[recipe]} for name, recipe in needed], "evidence_refs": [node[one] for one in cited],
    }] for ref, near, far, tag, needed, cited in edges]
    objects = {node[ref]: {"schema": "popperpad/evidence/v1", "recipe_ref": node[recipe], "subject_refs": [], "result": {"status": status}}
               for ref, recipe, _on, _subjects, status in evidence}
    if rng.random() < 0.4 and stored_edges:
        edge = rng.choice(stored_edges)
        edge[1] = _damaged(rng, edge[1])
    if rng.random() < 0.4:
        ref = rng.choice(list(objects))
        objects[ref] = _damaged(rng, objects[ref])
    ends = [node[start], node[end]] if rng.random() < 0.97 else [node[start], end]
    return [stored_edges, *ends, depth, strict, objects]


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.choice(("status", "provenance", "paths", "object_snapshot", "object_provenance", "object_status", "object_paths"))
    if kind in ("status", "provenance", "paths"):
        arguments = _random_search(rng) if kind == "paths" else _random_snapshot(rng)
        if rng.random() < 0.1:
            arguments = _blanked(rng, arguments)
    else:
        arguments = _random_object_search(rng) if kind == "object_paths" else _random_objects(rng)
    return [f"graph.{kind}", *arguments]
