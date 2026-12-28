import json

import pytest

from popperpad.cli import main
from popperpad.pad import PopperPad
from popperpad.schemas import SCHEMA_CONTEXT_V1
from test_atomic_check_results import _hypothesis, _recipe


def make_checked_pad(root, *, context_keys=()):
    pad = PopperPad(root=root)
    pad.init()
    contexts = tuple(pad.put_object({"schema": SCHEMA_CONTEXT_V1, "context_key": key}).obj_ref
                     for key in context_keys)
    recipe = _recipe(pad, recipe_id="pass", verdict="support", script="print('ok')",
                     expect={"exit_code": 0, "stdout_contains": "ok"})
    hypothesis = _hypothesis(pad, [recipe])
    run = pad.run_hypothesis(hypothesis, context_ref=contexts[0] if contexts else None, mode="prove")
    assert run.verdict == "PASS"
    (evidence_ref,) = run.evidence_refs
    (edge_ref,) = run.edge_refs
    return pad, hypothesis, recipe, evidence_ref, edge_ref, contexts


def test_coalesce_shared_receipt_only_within_one_query(tmp_path, monkeypatch, capsys):
    pad, hypothesis, recipe, receipt, edge, _ = make_checked_pad(tmp_path / "pad")
    pad.put_object(dict(pad.get_object(edge), evidence_refs=[receipt, receipt]))
    baseline = pad.provenance(hypothesis, context_ref=None)
    assert baseline.supports.cut("edge").size == 2
    assert baseline.supports.cut("evidence").items == (receipt,)
    assert baseline.supports.cut("recipe").items == (recipe,)
    before = list(pad.log.iter_raw_records())
    command = ["provenance", "--pad", str(pad.root), hypothesis]
    assert main(command) == 0
    ordinary_report = json.loads(capsys.readouterr().out)

    get_object = pad.get_object
    reads = []

    def track(ref):
        reads.append(ref)
        return get_object(ref)

    monkeypatch.setattr(pad, "get_object", track)
    assert pad.provenance(hypothesis, context_ref=None, coalesce_receipt_reads=True) == baseline
    assert reads.count(receipt) == 1

    stored = pad.cas._path_for_ref(receipt)
    unavailable = stored.with_name(stored.name + ".moved")
    stored.rename(unavailable)
    try:
        fast = pad.provenance(hypothesis, context_ref=None, coalesce_receipt_reads=True)
        assert fast == pad.provenance(hypothesis, context_ref=None)
        assert (fast.state, fast.supports.derivations) == ("unknown", ())
    finally:
        unavailable.rename(stored)
    assert main([*command, "--coalesce-receipt-reads"]) == 0
    assert json.loads(capsys.readouterr().out) == ordinary_report
    assert list(pad.log.iter_raw_records()) == before


@pytest.mark.parametrize("order", ["valid-first", "other-first"])
def test_coalesced_provenance_matches_receipt_and_edge_context(tmp_path, order):
    pad, hypothesis, _, receipt, original, (a, b) = make_checked_pad(
        tmp_path / "pad", context_keys=("first", "second")
    )
    other_edge = pad.put_object(dict(pad.get_object(original), context_ref=b)).obj_ref

    def query(context):
        result = pad.provenance(hypothesis, context_ref=context, coalesce_receipt_reads=True)
        assert result == pad.provenance(hypothesis, context_ref=context)
        return result

    sequence = [(a, "supported"), (b, "unknown"), (a, "supported")]
    if order == "other-first":
        sequence = [(b, "unknown"), (a, "supported"), (b, "unknown")]
    for context, state in [*sequence, (None, "supported")]:
        actual = query(context)
        assert actual.state == state
        assert tuple((d.edge_ref, d.evidence_ref) for d in actual.supports.derivations) == (
            ((original, receipt),) if state == "supported" else ()
        )
        assert other_edge not in actual.supports.cut("edge").items


@pytest.mark.parametrize("missing", ["receipt", "recipe"])
def test_a_failed_read_is_retried_on_the_next_reference(tmp_path, monkeypatch, missing):
    pad, hypothesis, recipe, receipt, edge, _ = make_checked_pad(tmp_path / "pad")
    pad.put_object(dict(pad.get_object(edge), evidence_refs=[receipt, receipt]))
    get_object = pad.get_object
    missing_ref = receipt if missing == "receipt" else recipe
    attempts = 0

    def temporarily_missing(ref):
        nonlocal attempts
        if ref == missing_ref:
            attempts += 1
            if attempts == 1:
                raise FileNotFoundError(ref)
        return get_object(ref)

    monkeypatch.setattr(pad, "get_object", temporarily_missing)
    result = pad.provenance(hypothesis, context_ref=None, coalesce_receipt_reads=True)
    assert result.state == "supported"
    assert result.supports.cut("evidence").items == (receipt,)
    assert attempts == 2
