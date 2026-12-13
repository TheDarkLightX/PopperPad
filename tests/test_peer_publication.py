"""Anyone with the evidence can check it, even if no market ever existed."""
import json
import os
import socket
import subprocess

import pytest
from test_peer_archive import publication

from popperpad.cli import main
from popperpad.core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import decode, digest
from popperpad.core.peer_reader import envelope
from popperpad.peer import cli
from popperpad.peer.content import Bundle
from popperpad.peer.publication import MAX_PACKET, PUBLIC_SCOPE, check


@pytest.fixture
def offline(tmp_path, monkeypatch, capsys):
    def unexpected(*args, **kwargs):
        pytest.fail("offline reader attempted to use a private capability")

    for name in ("initialize", "identity", "load_key", "service_key", "Client", "Endpoint", "Requests",
                 "archive", "work", "Controls"):
        monkeypatch.setattr(cli, name, unexpected)
    monkeypatch.setattr(socket, "socket", unexpected)
    monkeypatch.setattr(subprocess, "Popen", unexpected)
    home = tmp_path / "reader"
    monkeypatch.chdir(tmp_path)

    def run(*args, success=True):
        status = main(["peer", "--home", str(home), *map(str, args)])
        data = capsys.readouterr()
        assert not home.exists() and not (tmp_path / "popperpad_data").exists()
        if success:
            assert status == 0 and not data.err, data.err
            return json.loads(data.out)
        assert status == 1 and not data.out and "error" in json.loads(data.err)

    return run


@pytest.mark.parametrize(("arguments", "answer"), [
    ("--squares 65 --pair 1 8", [1, 8]),
    ("--squares 65 --pair 4 7", [4, 7]),
    ("--mod 7 6 --start 7 --stop 20 --rank 13", 13),
    ("--equals 0 --stop 1 --rank 0", 0),
    ("--equals 10 --stop 10 --empty", None),
])
def test_no_order_no_roster_no_reader_key(tmp_path, offline, monkeypatch, arguments, answer):
    path = tmp_path / "public.json"
    report = offline("share", path, *arguments.split())
    assert report["verified"] is True and report["output"] == {"witness": answer}
    raw = path.read_bytes()
    parts = decode(raw)
    assert set(parts) == {"manifest", "science", "answer"}
    assert parts["science"]["scope"] == PUBLIC_SCOPE
    assert {**report["statement"], "question": report["question"]} == parts["science"]["spec"]
    root = report["citation"]["bundle"]
    # Readers cannot sign even a transient claim. A public signature is only data.
    monkeypatch.setattr(cli.offline, "Ed25519PrivateKey", None)
    assert offline("check", path, root) == report
    assert offline("check", path, root, "--export", "native") == report
    assert offline("verify", "native", root, "--share", "copy.json")["citation"] == report["citation"]
    assert (tmp_path / "copy.json").read_bytes() == raw == path.read_bytes()
    assert {p.name for p in tmp_path.iterdir()} == {"native", "copy.json", "public.json"}


@pytest.mark.parametrize("arguments", [
    "--squares 65 --pair 8 1", "--squares 65 --pair 1 7", "--squares 7 --empty",
    "--equals 1 --stop 3 --pair 1 1", "--equals 1 --stop 3 --empty",
    "--mod 5 1 --stop 8 --rank 6", "--equals 0 --stop 0 --empty",
])
def test_incorrect_publication_never_creates_output(offline, tmp_path, arguments):
    path = tmp_path / "refused"
    offline("share", path, *arguments.split(), success=False)
    assert not path.exists()


@pytest.mark.parametrize("squares", [True, False])
def test_team_publication_goes_offline_without_receipts(tmp_path, offline, squares):
    bundle = publication(squares)
    directory = tmp_path / "saved"
    bundle.export(directory)
    root = bundle.citation.bundle
    path = tmp_path / "share"
    offline("verify", directory, root, "--share", path)
    assert check(path, root) == bundle
    assert path.read_bytes() == canonical_json_bytes(bundle.parts())
    offline("verify", directory, root, "--share", path, success=False)
    offline("share", path, "--squares", 1, "--pair", 0, 1, success=False)
    assert check(path, root) == bundle
    offline("check", path, sha256_bytes(b"wrong"), success=False)
    parts = bundle.parts()
    parts["answer"]["output"]["witness"] = [0, 1] if squares else 3
    parts["answer"]["output_hash"] = digest(parts["answer"]["output"])
    parts["manifest"] = envelope(bundle.citation.claim, digest(parts["answer"]), "fresh", "today")
    path.write_bytes(canonical_json_bytes(parts))
    # Even a matching replacement root and output digest cannot certify wrong mathematics.
    offline("check", path, canonical_hash("bundle-manifest/v1", parts["manifest"]), success=False)


def test_only_exact_bounded_publications_can_be_exported(tmp_path, offline):
    path = tmp_path / "packet"
    root = offline("share", path, "--squares", 1, "--pair", 0, 1)["citation"]["bundle"]
    raw = path.read_bytes()
    for damaged in (raw + b" ", b"x" * (MAX_PACKET + 1),
                    canonical_json_bytes({**decode(raw), "verified": True}),
                    canonical_json_bytes({**decode(raw), "credits": 10})):
        path.write_bytes(damaged)
        offline("check", path, root, "--export", "out", success=False)
    path.write_bytes(raw)
    alias = tmp_path / "other"
    alias.symlink_to(path)
    offline("check", alias, root, "--export", "out", success=False)
    assert not (tmp_path / "out").exists()


@pytest.mark.parametrize("arguments", ["--squares 65 --pair 1 8", "--mod 7 2 --stop 9 --rank 2",
                                        "--equals 11 --stop 9 --empty"])
def test_public_export_matches_independent_reader(tmp_path, capsys, arguments):
    binary = os.getenv("POPPERPAD_BUNDLE_BIN")
    if not binary:
        pytest.skip("native bundle reader required")
    path, directory = tmp_path / "public", tmp_path / "native"
    assert main(["peer", "share", str(path), *arguments.split()]) == 0
    report = json.loads(capsys.readouterr().out)
    root = report["citation"]["bundle"]
    checked = check(path, root)
    checked.export(directory)
    assert Bundle.read(directory, root) == checked
    native = json.loads(subprocess.check_output(
        [binary, "check-dir", directory / "bundle", directory / "options.json"], timeout=30))
    assert native["citation"]["bundle_root"] == root
    assert native["claims"] == [{"claim_ref": report["citation"]["claim"], "status": "exact",
                                 "reason": "replay_verified", "outcome": report["output"]}]
