"""One check reads a blob once, however many objects use it, and still reports every use of a damaged one."""
from collections import Counter

import pytest

from popperpad.canonical import sha256_bytes
from popperpad.pad import PopperPad

SHARED = b"shared"
REF = sha256_bytes(SHARED)


@pytest.fixture
def pad(tmp_path):
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    artifact = {"schema": "popperpad/artifact/v1", "kind": "log", "blob_ref": REF, "media_type": "text/plain"}
    pad.commit_values(
        objects=[{**artifact, "name": name} for name in ("a", "b", "c")], blobs=[(SHARED, "text/plain")]
    )
    return pad


def test_a_shared_blob_is_read_once_per_check(pad, monkeypatch):
    reads = Counter()
    get_bytes = type(pad.cas).get_bytes

    def counted(self, ref):
        reads[ref] += 1
        return get_bytes(self, ref)

    monkeypatch.setattr(type(pad.cas), "get_bytes", counted)
    assert pad.doctor().ok
    assert reads[REF] == 1
    assert pad.doctor().ok
    assert reads[REF] == 2


def test_every_use_of_a_damaged_blob_is_reported_and_forgotten_after_the_check(pad):
    path = pad.cas._path_for_ref(REF)
    assert pad.doctor().ok
    path.write_bytes(b"changed")
    issues = pad.doctor(strict=False).issues
    assert [issue["kind"] for issue in issues] == ["blob", "blob_ref", "blob_ref", "blob_ref"]
    assert {issue["error"] for issue in issues} == {
        "ValidationError: CAS corruption: object hash mismatch on read"
    }
    path.unlink()
    issues = pad.doctor(strict=False).issues
    assert len(issues) == 4
    assert all(issue["error"].startswith("FileNotFoundError: ") for issue in issues)
    path.write_bytes(SHARED)
    assert pad.doctor().ok
