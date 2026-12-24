"""Transfer paths: the search must return exactly what trying every simple path returns, without the dead ends."""

from __future__ import annotations

from collections import deque
from itertools import combinations, product

import pytest

from popperpad.core import graph
from popperpad.core.graph import (
    EvidenceRecord,
    Obligation,
    SemanticEdge,
    TransferPath,
    TransferSnapshot,
    find_transfer_paths,
)


def edge(
    ref: str, from_ref: str, to_ref: str, tag: str = "↦", *, needs: str = "", has: str = ""
) -> SemanticEdge:
    """An edge that needs one check per letter of ``needs`` and cites one evidence record per letter of ``has``."""
    obligations = tuple(Obligation(f"check-{recipe}", recipe) for recipe in needs)
    return SemanticEdge(ref, from_ref, to_ref, tag, obligations, tuple(f"evidence-{name}" for name in has))


def snapshot(*edges: SemanticEdge) -> TransferSnapshot:
    passed = tuple(EvidenceRecord(f"evidence-{name}", name, None, (), "pass") for name in "xy")
    return TransferSnapshot(edges=edges, evidence=passed)


def search(
    value: TransferSnapshot, *, to_ref: str = "t", max_depth: int = 4, require_validated: bool = False
) -> tuple[TransferPath, ...]:
    return find_transfer_paths(
        value, from_ref="s", to_ref=to_ref, max_depth=max_depth, require_validated=require_validated
    )


def refs(paths: tuple[TransferPath, ...]) -> list[tuple[str, ...]]:
    return [path.edge_refs for path in paths]


def every_simple_path(edges: tuple[SemanticEdge, ...], max_depth: int) -> list[tuple[str, ...]]:
    """The plain definition: extend every partial path until it repeats a node, ends or grows too long."""
    found, queue = [], deque([("s", (), ("s",))])
    while queue:
        node, path, visited = queue.popleft()
        if node == "t":
            found.append(path)
        elif len(path) < max_depth:
            for item in edges:
                ends = [(item.from_ref, item.to_ref)]
                if item.tag == "≅":
                    ends.append((item.to_ref, item.from_ref))
                for near, far in ends:
                    if near == node and far not in visited:
                        queue.append((far, (*path, item.ref), (*visited, far)))
    return sorted(found)


def test_every_graph_on_four_nodes_gives_the_plain_answer() -> None:
    pairs = tuple(combinations(("s", "a", "b", "t"), 2))
    tags = {"forward": "↦", "both": "≅"}
    for kinds in product(("none", "forward", "backward", "both"), repeat=len(pairs)):
        edges = tuple(
            edge(near + far, far, near) if kind == "backward" else edge(near + far, near, far, tags[kind])
            for (near, far), kind in zip(pairs, kinds)
            if kind != "none"
        )
        value = snapshot(*edges)
        for max_depth in (1, 2, 3, 4):
            expected = every_simple_path(edges, max_depth)
            assert refs(search(value, max_depth=max_depth)) == expected, (kinds, max_depth)


def test_a_longer_way_around_a_visited_node_is_kept_up_to_the_exact_limit() -> None:
    # From c the target is one step away, so a and b look nearest through c. The way over them is longer but free.
    edges = (
        edge("1", "s", "c"),
        edge("2", "c", "t"),
        edge("3", "c", "a", "≅"),
        edge("4", "a", "b", "≅"),
        edge("5", "b", "t"),
    )
    assert refs(search(snapshot(*edges), max_depth=4)) == [("1", "2"), ("1", "3", "4", "5")]
    assert refs(search(snapshot(*edges), max_depth=3)) == [("1", "2")]


@pytest.mark.parametrize(
    ("ways", "max_depth", "answers"),
    [
        # From c two ways lead on. Only the second is free, because a leads back to v.
        ("sv vt vc ca cb bt av", 5, [("0", "1"), ("0", "2", "4", "5")]),
        # x is reached by a long and a short way. Only the short one leaves room to finish.
        ("sv vt vn nr np pq qx rx xv xy yz zt", 7, [("0", "1"), ("0", "2", "3", "7", "9", "a", "b")]),
    ],
)
def test_a_way_around_is_found_through_any_branch(
    ways: str, max_depth: int, answers: list[tuple[str, ...]]
) -> None:
    edges = tuple(edge("0123456789ab"[index], *ends) for index, ends in enumerate(ways.split()))
    assert refs(search(snapshot(*edges), max_depth=max_depth)) == answers == every_simple_path(edges, max_depth)


def test_edges_too_far_from_the_target_are_not_followed(monkeypatch: pytest.MonkeyPatch) -> None:
    # Six layers of six refs lead away from the target. The last one leads back, but beyond the limit.
    layers = [[f"{depth}{index}" for index in range(6)] for depth in range(6)]
    away = [edge(f"s{far}", "s", far) for far in layers[0]]
    away += [
        edge(near + far, near, far) for layer, farther in zip(layers, layers[1:]) for near in layer for far in farther
    ]
    back = [edge(f"{near}t", near, "t") for near in layers[-1]]
    followed: list[str] = []
    look = graph._open_edge_obligations
    monkeypatch.setattr(
        graph, "_open_edge_obligations", lambda item, evidence: followed.append(item.ref) or look(item, evidence)
    )
    assert refs(search(snapshot(edge("1", "s", "t"), *away, *back), max_depth=6)) == [("1",)]
    assert set(followed) == {"1"}


def test_required_validation_uses_the_last_edge_with_a_shared_ref() -> None:
    unproved, proved = edge("1", "s", "t", needs="xz", has="x"), edge("1", "s", "a", needs="x", has="yx")
    assert refs(search(snapshot(unproved, proved), require_validated=True)) == [("1",)]
    assert refs(search(snapshot(proved, unproved), require_validated=True)) == []
    (path,) = search(snapshot(proved, unproved))
    assert [item.obligation_id for item in path.obligations_open] == ["check-z"]
    assert search(snapshot(unproved, proved))[0].obligations_open == ()


def test_an_unproved_edge_does_not_hide_a_proved_longer_way() -> None:
    value = snapshot(
        edge("1", "s", "a"),
        edge("2", "a", "t", needs="z"),
        edge("3", "a", "b", needs="y", has="y"),
        edge("4", "b", "t"),
    )
    assert refs(search(value, max_depth=3)) == [("1", "2"), ("1", "3", "4")]
    assert refs(search(value, max_depth=3, require_validated=True)) == [("1", "3", "4")]
    assert search(value, max_depth=2, require_validated=True) == ()


def test_open_obligations_follow_the_path_and_then_each_edge() -> None:
    value = snapshot(edge("9", "s", "a", needs="zxw", has="x"), edge("1", "a", "t", "≅", needs="yv"))
    (path,) = search(value)
    listed = [(item.edge_ref, item.recipe_ref) for item in path.obligations_open]
    assert listed == [("9", "z"), ("9", "w"), ("1", "y"), ("1", "v")]


def test_repeated_edges_repeat_their_path_and_answers_are_sorted_by_edges() -> None:
    twice = edge("1", "s", "t")
    value = snapshot(edge("3", "s", "t", "≅"), edge("2", "a", "t"), twice, twice, edge("1", "s", "a"))
    assert refs(search(value)) == [("1",), ("1",), ("1", "2"), ("3",)]


@pytest.mark.parametrize("max_depth", [0, -1, 13])
def test_limit_is_checked_before_anything_else(max_depth: int) -> None:
    with pytest.raises(ValueError, match="^max_depth out of bounds$"):
        search(snapshot(), to_ref="s", max_depth=max_depth)


def test_start_equal_to_target_is_the_empty_path_even_when_unknown() -> None:
    loop = snapshot(edge("1", "s", "a", "≅"), edge("2", "s", "s", "≅"))
    for value in (snapshot(), loop):
        assert search(value, to_ref="s", require_validated=True) == (TransferPath((), ()),)


def test_unknown_or_malformed_ends_have_no_path() -> None:
    value = snapshot(edge("1", "s", "a"), edge("2", "a", "a", "≅"))
    for to_ref in ("nowhere", "", None, 5, ["a"]):
        assert search(value, to_ref=to_ref) == ()  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="unhashable"):
        find_transfer_paths(value, from_ref=["s"], to_ref="a", max_depth=2, require_validated=False)  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="unhashable"):
        find_transfer_paths(value, from_ref=["s"], to_ref=["s"], max_depth=2, require_validated=False)  # type: ignore[arg-type]


def test_a_fractional_limit_rounds_up() -> None:
    chain = snapshot(edge("1", "s", "a"), edge("2", "a", "b"), edge("3", "b", "t"))
    assert refs(search(chain, max_depth=2.5)) == [("1", "2", "3")]  # type: ignore[arg-type]
    assert search(chain, max_depth=2) == ()
