from itertools import combinations_with_replacement, permutations, product

import pytest

from popperpad.doctor import _find_cycle
from popperpad.pad import PopperPad


@pytest.fixture
def pad(tmp_path):
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    pad.put_blob(b"one")
    pad.put_blob(b"two")
    return pad


@pytest.mark.parametrize("line", [b"{not json}\n", b"[]\n", b"7\n", b"null\n", b"[" * 100_000 + b"\n"])
def test_an_unreadable_line_is_reported_instead_of_raised(pad, line):
    pad.log.path.write_bytes(pad.log.path.read_bytes() + line)
    report = pad.doctor(strict=False)
    assert not report.ok
    assert [issue["kind"] for issue in report.issues] == ["log"]
    # The records before the bad line are still checked and counted.
    assert report.stats["blobs"] == 2
    assert report.stats["event_count"] == 2


def test_bytes_that_are_not_text_are_reported_instead_of_raised(pad):
    # Text is decoded in blocks, so records shortly before the bad byte may be unreadable too.
    pad.log.path.write_bytes(pad.log.path.read_bytes() + b"\xff\n")
    report = pad.doctor(strict=False)
    assert {issue["kind"] for issue in report.issues} == {"log"}


def test_strict_mode_raises_the_report(pad):
    pad.log.path.write_bytes(pad.log.path.read_bytes() + b"[]\n")
    with pytest.raises(ValueError, match='"ok": false'):
        pad.doctor(strict=True)


def _recursive_find_cycle(graph):
    """The direct depth-first search, as a reference for the version without recursion."""
    visited, stack = set(), []

    def visit(node):
        visited.add(node)
        stack.append(node)
        for target in graph.get(node, []):
            if target in stack:
                return stack[stack.index(target):] + [target]
            if target not in visited and (found := visit(target)):
                return found
        stack.pop()
        return None

    for start in list(graph):
        if start not in visited and (found := visit(start)):
            return found
    return None


def test_cycle_search_matches_the_recursive_one_on_every_small_graph():
    choices = [list(p) for size in range(3) for c in combinations_with_replacement("abc", size) for p in set(permutations(c))]
    found = 0
    for targets in product(choices, repeat=3):
        for order in permutations("abc"):
            graph = {node: targets["abc".index(node)] for node in order if targets["abc".index(node)]}
            expected = _recursive_find_cycle(graph)
            assert _find_cycle(graph) == expected
            found += expected is not None
    assert found


def test_a_long_supersedes_chain_does_not_exhaust_the_stack():
    chain = {str(i): [str(i + 1)] for i in range(20_000)}
    assert _find_cycle(chain) is None
    assert _find_cycle({**chain, "20000": ["19999"]}) == ["19999", "20000", "19999"]
