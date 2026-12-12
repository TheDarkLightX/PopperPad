"""Interoperation with the standard bundle adapter, native reader and atomic Pad log."""
import json
import os
import subprocess

import pytest
from test_peer_exchange import World

from popperpad.adapters.bundle import (
    MAX_MANIFEST_BYTES,
    MAX_TOTAL_PAYLOAD_BYTES,
    load_bundle_dir,
)
from popperpad.cli import main
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.peer_exchange import Deal, inspect_order
from popperpad.core.peer_reader import result_for
from popperpad.pad import PopperPad
from popperpad.peer.archive import archive, reopen
from popperpad.peer.client import science
from popperpad.peer.content import Bundle


def publication(squares=False):
    team = World()
    if squares:
        team.record = science(team.buyer, team.issuer, {"kind": "two-squares", "n": 65, "question": "65"})
    terms = inspect_order(team.post("gift", 0))
    answer = result_for(terms.problem, [1, 8] if squares else 2)
    deal = Deal(terms, 1, phase="complete", answer=canonical_json_bytes(answer))
    return Bundle.from_order(deal)


@pytest.mark.parametrize("squares", [False, True])
def test_archive_publishes_one_inert_artifact_and_rechecks_after_reopen(tmp_path, squares, capsys):
    bundle = publication(squares)
    directory = tmp_path / "export"
    pad_dir = tmp_path / "Pad"
    bundle.export(directory)
    assert Bundle.read(directory, bundle.citation.bundle) == bundle
    assert main(["peer", "verify", str(directory), bundle.citation.bundle, "--archive", str(pad_dir)]) == 0
    report = json.loads(capsys.readouterr().out)
    assert report["verified"] is True and report["citation"]["bundle"] == bundle.citation.bundle
    pad = PopperPad(root=pad_dir)
    pad.log.verify()
    assert len(list(pad.log.iter_raw_records())) == 1
    imported = list(pad.log.iter_records())
    assert {r["op"] for r in imported} == {"add_object", "add_blob"}
    artifact = report["artifact"]
    assert any(r.get("obj_ref") == artifact and r["authority_scope"] == "import_quarantined" for r in imported)
    assert reopen(pad_dir, artifact) == bundle
    assert main(["peer", "archived", str(pad_dir), artifact]) == 0
    assert json.loads(capsys.readouterr().out)["citation"] == report["citation"]
    with pytest.raises(ValueError, match="missing"):
        reopen(pad_dir, sha256_bytes(b"never saved"))
    assert pad.get_object(artifact)["blob_ref"] == sha256_bytes(canonical_json_bytes(bundle.parts()))
    (directory / "options.json").write_bytes(canonical_json_bytes({"offers": {}}))
    with pytest.raises(ValueError, match="options"):
        Bundle.read(directory, bundle.citation.bundle)
    assert reopen(pad_dir, artifact) == bundle


def test_invalid_export_or_mirror_never_enters_pad(tmp_path):
    bundle = publication()
    with pytest.raises(ValueError):
        archive(Bundle(bundle.manifest, bundle.science, b"{}\n", bundle.citation), tmp_path / "missing")
    assert not (tmp_path / "missing").exists()
    exported = tmp_path / "export"
    bundle.export(exported)
    with pytest.raises(FileExistsError):
        bundle.export(exported)
    with pytest.raises(ValueError, match="unrequested"):
        Bundle.read(exported, bundle.citation.claim)
    for amount in (0, False, MAX_MANIFEST_BYTES + 1, 16):
        with pytest.raises(ValueError, match="byte limit"):
            load_bundle_dir(exported / "bundle", max_manifest_bytes=amount)
    for amount in (False, 0, MAX_TOTAL_PAYLOAD_BYTES + 1, 8):
        with pytest.raises(ValueError, match="byte limit"):
            load_bundle_dir(exported / "bundle", max_total_payload_bytes=amount)


@pytest.mark.parametrize("squares", [False, True])
def test_native_check_dir(tmp_path, squares):
    binary = os.environ.get("POPPERPAD_BUNDLE_BIN")
    if not binary:
        pytest.skip("set POPPERPAD_BUNDLE_BIN to compare the native reader")
    bundle = publication(squares)
    directory = tmp_path / "export"
    bundle.export(directory)
    completed = subprocess.run([binary, "check-dir", str(directory / "bundle"), str(directory / "options.json")],
                               capture_output=True, timeout=120, check=True)
    report = json.loads(completed.stdout)
    assert report["citation"]["bundle_root"] == bundle.citation.bundle
    assert report["citation"]["content_root"] == bundle.citation.content
    assert report["claims"] == [{"claim_ref": bundle.citation.claim, "status": "exact",
                                 "reason": "replay_verified", "outcome": json.loads(bundle.answer)["output"]}]
