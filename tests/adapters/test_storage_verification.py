"""Storage verification reports hostile or damaged input instead of raising, and cleans up after itself."""
from __future__ import annotations

import tempfile

import pytest

from popperpad.adapters import LocalStorageAdapter
from popperpad.adapters.base import StorageReceipt
from popperpad.adapters.ipfs import IpfsStorageAdapter
from popperpad.adapters.registry import default_registry

from .test_ipfs_and_chain import FakeEvmClient, FakeIpfsClient, _make_bundle


def _receipt(content_id):
    return StorageReceipt(
        adapter="ipfs-cid-v1", network="ipfs", bundle_root="sha256:" + "a" * 64, content_id=content_id,
        retrieval={"kind": "cid", "value": content_id}, created_at="2026-01-01T00:00:00Z",
    )


@pytest.fixture
def temporary(tmp_path, monkeypatch):
    path = tmp_path / "tmp"
    path.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(path))
    return path


@pytest.mark.parametrize("damage", ["manifest", "payload", "gone"])
def test_local_verification_reports_a_damaged_bundle(tmp_path, damage):
    bundle_dir, prepared, _ = _make_bundle(tmp_path)
    adapter = LocalStorageAdapter()
    receipt = adapter.publish(prepared, bundle_dir, config={"root": tmp_path / "store"})
    assert adapter.verify(receipt, config={}).ok
    stored = tmp_path / "store" / prepared.bundle_root
    payload = next(path for path in (stored / "objects").rglob("*") if path.is_file())
    if damage == "manifest":
        (stored / "manifest.json").write_bytes(b"{")
    elif damage == "payload":
        payload.write_bytes(b"{}\n")
    else:
        payload.unlink()
    report = adapter.verify(receipt, config={})
    assert not report.ok
    assert [check.name for check in report.checks if check.status == "fail"] == ["bundle_load"]


def test_ipfs_verification_leaves_no_temporary_directory(tmp_path, temporary):
    bundle_dir, prepared, _ = _make_bundle(tmp_path)
    client = FakeIpfsClient(tmp_path / "ipfs")
    adapter = IpfsStorageAdapter(client=client)
    receipt = adapter.publish(prepared, bundle_dir, config={})
    assert adapter.verify(receipt, config={}).ok
    (client._store / receipt.content_id / "manifest.json").write_bytes(b"{")
    assert not adapter.verify(receipt, config={}).ok
    assert list(temporary.iterdir()) == []


def test_a_failed_ipfs_retrieval_leaves_no_temporary_directory(tmp_path, temporary):
    adapter = IpfsStorageAdapter(client=FakeIpfsClient(tmp_path / "ipfs"))
    with pytest.raises(FileNotFoundError):
        adapter.retrieve(_receipt("QmMissing"), config={})
    assert list(temporary.iterdir()) == []


def test_ipfs_verification_reports_a_client_that_cannot_answer(tmp_path):
    client = FakeIpfsClient(tmp_path / "ipfs")

    def unreachable(cid):
        raise ConnectionError("node is down")

    client.is_pinned = unreachable
    report = IpfsStorageAdapter(client=client).verify(_receipt("Qm"), config={})
    assert not report.ok
    assert [(check.name, check.detail) for check in report.checks] == [("pinned", "node is down")]


def test_every_registered_adapter_carries_the_id_it_is_registered_under():
    registry = default_registry()
    for entry in registry.all_entries():
        assert registry.adapter(entry.adapter_id).adapter_id == entry.adapter_id


def test_an_evm_receipt_leads_back_to_the_adapter_that_wrote_it():
    registry = default_registry()
    for chain in ("base-mainnet", "arbitrum-one"):
        adapter = registry.adapter(f"evm-anchor-{chain}")
        receipt = adapter.anchor(_receipt("Qm"), anchor_ref="sha256:" + "c" * 64, config={"client": FakeEvmClient()})
        assert registry.adapter(receipt.adapter) is adapter
