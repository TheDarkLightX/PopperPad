"""An anchor report may only pass when the anchor was really recorded where the verifier looks."""
from __future__ import annotations

import json
from dataclasses import replace

import pytest

from popperpad.adapters import (
    EVM_FAMILIES,
    EvmAnchorAdapter,
    LocalAnchorAdapter,
    StorageReceipt,
    TauNetAnchorAdapter,
    TauPolicyInputs,
)
from popperpad.canonical import canonical_json_bytes, stable_sha256
from popperpad.refs import ValidationError

ROOT = "sha256:" + "a" * 64
OTHER = "sha256:" + "b" * 64
ANCHOR = "sha256:" + "c" * 64


def _storage_receipt(bundle_root=ROOT):
    return StorageReceipt(
        adapter="local-fs-v1", network="local", bundle_root=bundle_root, content_id=bundle_root,
        retrieval={"kind": "path", "value": "store"}, created_at="2026-01-01T00:00:00Z",
    )


@pytest.fixture
def anchored(tmp_path):
    adapter, config = LocalAnchorAdapter(), {"log_path": tmp_path / "anchors.jsonl"}
    first = adapter.anchor(_storage_receipt(), anchor_ref=ANCHOR, config=config)
    second = adapter.anchor(_storage_receipt(OTHER), anchor_ref=ANCHOR, config=config)
    return adapter, config, first, second


def _failed(report):
    return [check.name for check in report.checks if check.status == "fail"]


def test_every_recorded_anchor_verifies(anchored):
    adapter, config, first, second = anchored
    assert first.tx_ref != second.tx_ref
    assert adapter.verify(first, config=config).ok
    assert adapter.verify(second, config=config).ok


def test_the_same_bundle_can_be_anchored_twice(anchored):
    adapter, config, first, _ = anchored
    again = adapter.anchor(_storage_receipt(), anchor_ref=ANCHOR, config=config)
    assert again.tx_ref != first.tx_ref
    assert adapter.verify(first, config=config).ok and adapter.verify(again, config=config).ok


@pytest.mark.parametrize("change", [{"tx_ref": "sha256:" + "0" * 64}, {"tx_ref": ""}])
def test_an_anchor_that_was_never_recorded_fails(anchored, change):
    adapter, config, first, _ = anchored
    report = adapter.verify(replace(first, **change), config=config)
    assert not report.ok and "anchor_recorded" in _failed(report)


@pytest.mark.parametrize("field", ["bundle_root", "anchor_ref", "storage_receipt_ref"])
def test_a_receipt_that_disagrees_with_the_record_fails(anchored, field):
    adapter, config, first, _ = anchored
    report = adapter.verify(replace(first, **{field: OTHER}), config=config)
    assert not report.ok and _failed(report) == ["anchor_matches_bundle"]


def test_a_receipt_checked_against_an_empty_or_missing_log_fails(anchored, tmp_path):
    adapter, _, first, _ = anchored
    assert not adapter.verify(first, config={"log_path": tmp_path / "elsewhere.jsonl"}).ok


def test_a_rewritten_anchor_log_fails(anchored):
    adapter, config, first, second = anchored
    lines = config["log_path"].read_bytes().splitlines(keepends=True)
    forged = json.loads(lines[0])
    forged["anchor"]["bundle_root"] = OTHER
    config["log_path"].write_bytes(canonical_json_bytes(forged) + lines[1])
    for receipt in (first, second):
        report = adapter.verify(receipt, config=config)
        assert not report.ok and "anchor_log_intact" in _failed(report)
    config["log_path"].write_bytes(lines[1])
    assert "anchor_log_intact" in _failed(adapter.verify(second, config=config))


def test_a_log_from_before_anchors_were_recorded_is_refused(tmp_path):
    path = tmp_path / "anchors.jsonl"
    path.write_text("popperpad/chain_anchor/v1\n")
    with pytest.raises(ValueError):
        LocalAnchorAdapter().anchor(_storage_receipt(), anchor_ref=ANCHOR, config={"log_path": path})
    assert path.read_text() == "popperpad/chain_anchor/v1\n"


FACTS = {"bundle_root_matches": True, "required_signatures_present": True}


@pytest.mark.parametrize("facts", [None, {}, {"bundle_root_matches": True}, {"required_signatures_present": True}])
def test_tau_anchoring_is_denied_unless_the_host_states_both_facts(facts):
    config = {} if facts is None else {"policy_inputs": TauPolicyInputs(**facts)}
    with pytest.raises(ValidationError, match="tau policy denies anchor"):
        TauNetAnchorAdapter().anchor(_storage_receipt(), anchor_ref=ANCHOR, config=config)


def test_tau_policy_facts_must_have_the_exact_type():
    with pytest.raises(ValidationError, match="policy_inputs"):
        TauNetAnchorAdapter().anchor(_storage_receipt(), anchor_ref=ANCHOR, config={"policy_inputs": FACTS})


def test_a_tau_anchor_does_not_verify_while_nothing_can_look_it_up():
    adapter = TauNetAnchorAdapter()
    receipt = adapter.anchor(_storage_receipt(), anchor_ref=ANCHOR, config={"policy_inputs": TauPolicyInputs(**FACTS)})
    report = adapter.verify(receipt, config={})
    assert not report.ok and _failed(report) == ["tau_anchor_recorded"]


def test_every_anchor_commits_to_the_whole_storage_receipt(tmp_path):
    """A content ID is not a sha256 ref, and it says nothing about the rest of the receipt."""

    class Client:
        def submit_anchor(self, *, contract_address, bundle_root, storage_receipt_ref):
            sent.append(storage_receipt_ref)
            return {"tx_ref": "0x1", "block_ref": "0x2"}

    sent = []
    stored = replace(_storage_receipt(), content_id="bafy-example", retrieval={"kind": "cid", "value": "bafy-example"})
    allowed = TauPolicyInputs(bundle_root_matches=True, required_signatures_present=True)
    receipts = [
        LocalAnchorAdapter().anchor(stored, anchor_ref=ANCHOR, config={"log_path": tmp_path / "anchors.jsonl"}),
        EvmAnchorAdapter(EVM_FAMILIES["base-mainnet"], client=Client()).anchor(stored, anchor_ref=ANCHOR, config={}),
        TauNetAnchorAdapter().anchor(stored, anchor_ref=ANCHOR, config={"policy_inputs": allowed}),
    ]
    assert {receipt.storage_receipt_ref for receipt in receipts} == {stable_sha256(stored.as_dict())} == set(sent)
