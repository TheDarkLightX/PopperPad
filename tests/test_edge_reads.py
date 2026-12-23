from __future__ import annotations

import json
from itertools import product
from pathlib import Path
from typing import Any, Callable

import pytest

from popperpad.canonical import canonical_json_bytes
from popperpad.cas import ContentAddressedStore
from popperpad.pad import PopperPad
from popperpad.schemas import SCHEMA_EDGE_V1, SCHEMA_HYPOTHESIS_V1


A, B = "sha256:" + "a" * 64, "sha256:" + "b" * 64


class _VerifiesEveryRead(PopperPad):
    """The reference: every edge is read, hashed, parsed and checked again each time it is asked for."""

    def _edge_object(self, ref: str) -> Any:
        return self.get_object(ref)


def _hypothesis(pad: PopperPad, name: str) -> str:
    return pad.put_object({"schema": SCHEMA_HYPOTHESIS_V1, "hypothesis_id": name, "title": "T",
                           "statement": {"lang": "en", "body": name}, "check_recipe_refs": [A]}).obj_ref


def _supports(hyp_ref: str, from_ref: str = A) -> dict[str, Any]:
    return {"schema": SCHEMA_EDGE_V1, "edge_type": "supports", "from_ref": from_ref, "to_ref": hyp_ref, "evidence_refs": []}


def _semantic(from_ref: str, to_ref: str, tag: str) -> dict[str, Any]:
    return {"schema": SCHEMA_EDGE_V1, "edge_type": "semantic", "from_ref": from_ref, "to_ref": to_ref, "tag": tag,
            "obligations": [], "evidence_refs": []}


def _outcome(ask: Callable[[], Any]) -> Any:
    try:
        return "answer", ask()
    except Exception as exc:
        return type(exc).__name__, str(exc)


@pytest.fixture
def pad(tmp_path: Path) -> PopperPad:
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    return pad


@pytest.mark.parametrize("next_edge", ["added", "quarantined import"])
@pytest.mark.parametrize("damage", ["changed byte", "missing", "bytes of another edge"])
def test_damaged_known_edge_is_reported_after_the_next_edge(pad: PopperPad, damage: str, next_edge: str) -> None:
    """Also when the damaged edge belongs to another hypothesis than the one asked about."""
    asked, other = _hypothesis(pad, "asked"), _hypothesis(pad, "other")
    known = pad.put_object(_supports(other)).obj_ref
    assert pad.status(asked, context_ref=None).state == "unknown"  # reads the edge of the other hypothesis too

    path = pad.cas._path_for_ref(known)
    good = path.read_bytes()
    if damage == "missing":
        path.unlink()
    else:
        path.write_bytes(good[:-1] + b" " if damage == "changed byte" else canonical_json_bytes(_supports(asked, B)))
    if next_edge == "added":
        pad.put_object(_supports(asked))
    else:
        pad.commit_prevalidated_values(objects=((canonical_json_bytes(_supports(asked)), SCHEMA_EDGE_V1),))

    expected = _outcome(lambda: pad.get_object(known))
    assert expected[0] != "answer"
    for _ in range(2):  # no half-built index is left behind by the first failure
        assert _outcome(lambda: pad.status(asked, context_ref=None)) == expected
        assert _outcome(lambda: pad.transfer_paths(from_ref=A, to_ref=B)) == expected
    path.write_bytes(good)
    assert len(pad._status_inputs(asked, None)["edges"]) == (next_edge == "added")


def test_bytes_that_failed_a_check_are_never_trusted(pad: PopperPad) -> None:
    hyp_ref = _hypothesis(pad, "h")
    pad.status(hyp_ref, context_ref=None)
    spaced = pad.cas.put_bytes(json.dumps(_supports(hyp_ref)).encode()).ref  # right hash, not canonical
    pad._index.on_record({"op": "add_object", "obj_ref": spaced, "obj_schema": SCHEMA_EDGE_V1})
    for _ in range(3):
        with pytest.raises(ValueError, match="CAS JSON is not canonical"):
            pad.status(hyp_ref, context_ref=None)


def test_every_short_history_matches_verifying_every_read(pad: PopperPad) -> None:
    """All histories of up to three steps on two edges, then both questions, against the reference on the same files."""
    hyp_ref = _hypothesis(pad, "h")
    edges = (_semantic(A, B, "≅"), _semantic(B, hyp_ref, "↦"))
    refs = [pad.cas.put_json(edge).ref for edge in edges]
    paths = [pad.cas._path_for_ref(ref) for ref in refs]
    good = [path.read_bytes() for path in paths]
    on_disk: list[bytes | None] = list(good)

    def store(which: int, data: bytes | None) -> None:
        if on_disk[which] == data:
            return
        paths[which].unlink() if data is None else paths[which].write_bytes(data)
        on_disk[which] = data

    questions = {
        "status": lambda p: p._status_inputs(hyp_ref, None)["edges"],
        "transfer": lambda p: p.transfer_paths(from_ref=B, to_ref=A),
    }
    steps = [*product(("admit", "quarantine", "damage", "remove", "repair"), (0, 1)), ("ask", "status"), ("ask", "transfer")]
    failures = 0
    for length in range(4):
        for history in product(steps, repeat=length):
            changed, reference = PopperPad(root=pad.root), _VerifiesEveryRead(root=pad.root)
            changed._ensure_index(), reference._ensure_index()
            store(0, good[0]), store(1, good[1])
            for action, which in (*history, ("ask", "status"), ("ask", "transfer")):
                if action == "ask":
                    results = [_outcome(lambda p=p: questions[which](p)) for p in (changed, reference)]
                    assert results[0] == results[1], history
                    failures += results[0][0] != "answer"
                elif action in ("admit", "quarantine"):
                    record = {"op": "add_object", "obj_ref": refs[which], "obj_schema": SCHEMA_EDGE_V1}
                    if action == "quarantine":
                        record["authority_scope"] = "import_quarantined"
                    changed._index.on_record(record), reference._index.on_record(record)
                else:
                    store(which, {"damage": good[which][::-1], "remove": None, "repair": good[which]}[action])
    assert failures > 100  # the histories do reach damaged edges


def test_an_unchanged_edge_is_verified_once(pad: PopperPad, monkeypatch: pytest.MonkeyPatch) -> None:
    hyp_ref = _hypothesis(pad, "h")
    for index in range(12):
        pad.put_object(_supports(hyp_ref, "sha256:" + f"{index:064x}"))
    pad.status(hyp_ref, context_ref=None)

    verified = []
    parse = ContentAddressedStore.parse_json
    monkeypatch.setattr(ContentAddressedStore, "parse_json", staticmethod(lambda data: verified.append(data) or parse(data)))
    pad.put_object(_semantic(A, B, "↦"))
    pad.status(hyp_ref, context_ref=None)
    assert [json.loads(data)["schema"] for data in verified] == [SCHEMA_HYPOTHESIS_V1, SCHEMA_EDGE_V1]


def test_changing_a_returned_edge_changes_no_later_answer(pad: PopperPad) -> None:
    hyp_ref = _hypothesis(pad, "h")
    edge_ref = pad.put_object(_supports(hyp_ref)).obj_ref
    for _ in range(3):
        edge = pad._edge_object(edge_ref)
        assert edge == _supports(hyp_ref)
        edge.clear()


def test_cas_holds_only_the_exact_bytes(tmp_path: Path) -> None:
    cas = ContentAddressedStore(root=tmp_path)
    ref = cas.put_bytes(b"exact").ref
    assert cas.holds(ref, b"exact")
    assert not cas.holds(ref, b"exacT")
    assert not cas.holds(ref, b"exact ")
    assert not cas.holds(ref, b"exac")
    path = cas._path_for_ref(ref)
    path.unlink()
    assert not cas.holds(ref, b"exact")
    path.mkdir()
    assert not cas.holds(ref, b"exact")
