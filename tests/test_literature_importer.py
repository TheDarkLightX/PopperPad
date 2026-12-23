from __future__ import annotations

import hashlib
import json
from pathlib import Path

from popperpad import literature_importer
from popperpad.literature_importer import RECEIPT_SCHEMA, run
from popperpad.pad import PopperPad


def mosaic_export() -> bytes:
    return json.dumps(
        {
            "status": "ok",
            "query": "checked abstraction",
            "count": 1,
            "papers": [
                {
                    "uid": "doi:10.1234/adapter",
                    "title": "Checked abstraction",
                    "authors": ["A. Author"],
                    "year": 2026,
                    "doi": "10.1234/adapter",
                    "source": "OpenAlex",
                    "is_open_access": True,
                    "relevance_score": 0.9,
                }
            ],
            "errors": [],
        },
        separators=(",", ":"),
    ).encode()


def args(tmp_path: Path, artifact: Path, digest: str) -> list[str]:
    return [
        "--pad", str(tmp_path / "pad"),
        "--artifact", str(artifact),
        "--artifact-sha256", digest,
        "--provider", "mosaic",
        "--receipt", str(tmp_path / "receipt.json"),
        "--import-id", "mosaic-broad",
        "--importer-id", "popperpad",
    ]


def test_importer_binds_export_and_commits_triage_objects(tmp_path: Path) -> None:
    artifact = tmp_path / "export.json"
    raw = mosaic_export()
    artifact.write_bytes(raw)
    digest = "sha256:" + hashlib.sha256(raw).hexdigest()

    assert run(args(tmp_path, artifact, digest)) == 0
    receipt = json.loads((tmp_path / "receipt.json").read_text())
    assert receipt["schema"] == RECEIPT_SCHEMA
    assert receipt["status"] == "PASS"
    assert receipt["authority"] == "triage_only"
    assert receipt["artifact_sha256"] == digest
    assert receipt["external_refs"]
    assert PopperPad(root=tmp_path / "pad").doctor(strict=True).ok


def test_importer_takes_paths_that_begin_with_a_dash(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.chdir(tmp_path)
    data = b'{"status": "ok", "papers": []}'
    Path("-export.json").write_bytes(data)
    code = run([
        "--pad=-pad", "--artifact=-export.json", "--artifact-sha256", literature_importer.sha_ref(data), "--provider", "mosaic",
        "--receipt=-receipt.json", "--import-id", "a", "--importer-id", "b",
    ])
    assert (code, json.loads(Path("-receipt.json").read_text())["status"]) == (0, "PASS")
    assert Path("-pad/log.jsonl").exists()


def test_importer_rejects_digest_mismatch_without_pad_records(tmp_path: Path) -> None:
    artifact = tmp_path / "export.json"
    artifact.write_bytes(mosaic_export())

    assert run(args(tmp_path, artifact, "sha256:" + "0" * 64)) == 2
    receipt = json.loads((tmp_path / "receipt.json").read_text())
    assert receipt["status"] == "FAIL"
    assert receipt["external_refs"] == []
    assert not (tmp_path / "pad").exists()


def test_importer_refuses_a_receipt_for_an_export_it_did_not_import(tmp_path: Path, monkeypatch) -> None:
    artifact = tmp_path / "export.json"
    raw = mosaic_export()
    artifact.write_bytes(raw)
    real_main = literature_importer.popperpad_main

    def swap_during_import(argv):
        # The file changes for exactly as long as the import reads it.
        artifact.write_bytes(raw.replace(b"Checked", b"Swapped"))
        try:
            return real_main(argv)
        finally:
            artifact.write_bytes(raw)

    monkeypatch.setattr(literature_importer, "popperpad_main", swap_during_import)
    digest = "sha256:" + hashlib.sha256(raw).hexdigest()
    assert run(args(tmp_path, artifact, digest)) == 2
    receipt = json.loads((tmp_path / "receipt.json").read_text())
    assert (receipt["status"], receipt["external_refs"]) == ("FAIL", [])
