"""A commit record must never outlive an object it names, and storing many objects must not sync a folder twice.

``Disk`` notes what a power cut cannot take away: the names a folder listed when it was last synced, and the files
that were synced. Everything else may or may not reach the disk, so a test only trusts what ``Disk`` has noted.
"""

from __future__ import annotations

import errno
import os
import re
import shutil
import tempfile
from collections.abc import Callable
from pathlib import Path

import pytest

from popperpad.canonical import sha256_bytes
from popperpad.cas import ContentAddressedStore
from popperpad.pad import PopperPad

BLOBS = tuple(b"blob %d" % i for i in range(40))


class Stopped(BaseException):
    """The process was killed: nothing it would still have done happens."""


class Disk:
    def __init__(self, monkeypatch: pytest.MonkeyPatch) -> None:
        self.names: dict[int, set[str]] = {}  # folder inode -> names that are safe
        self.files: set[int] = set()
        self.folder_syncs: list[int] = []
        self.missing_at_commit: list[str] = []
        self.commits = 0
        self.calls_left = -1
        self.failing: set[int] = set()
        self.files_until_full = -1
        self._real = (os.fsync, os.replace, tempfile.mkstemp)
        monkeypatch.setattr(os, "fsync", self._fsync)
        monkeypatch.setattr(os, "replace", self._replace)
        monkeypatch.setattr(tempfile, "mkstemp", self._mkstemp)

    def _step(self) -> None:
        if self.calls_left == 0:
            raise Stopped
        self.calls_left -= 1

    def _mkstemp(self, **kwargs: str) -> tuple[int, str]:
        self._step()
        return self._real[2](**kwargs)

    def _fsync(self, descriptor: int) -> None:
        self._step()
        inode = os.fstat(descriptor).st_ino
        if os.path.isdir(f"/dev/fd/{descriptor}"):
            self.folder_syncs.append(inode)
            if inode in self.failing:
                raise OSError("injected folder sync failure")
            self._real[0](descriptor)
            self.names[inode] = set(os.listdir(descriptor))
        else:
            if self.files_until_full == 0:
                raise OSError(errno.ENOSPC, "No space left on device")
            self.files_until_full -= 1
            self._real[0](descriptor)
            self.files.add(inode)

    def _replace(self, source: str, target: str) -> None:
        self._step()
        if target.endswith("log.jsonl"):
            self.commits += 1
            store = Path(target).parent / "cas" / "objects" / "sha256"
            for digest in set(re.findall("sha256:([0-9a-f]{64})", Path(source).read_text(encoding="utf-8"))):
                path = store / digest[:2] / digest[2:]
                if path.exists() and not self.holds(path, top=Path(target).parent):
                    self.missing_at_commit.append(digest)
        self._real[1](source, target)

    def holds(self, path: Path, *, top: Path) -> bool:
        """Whether the object is certain to be there after a power cut, up to the folder ``top``."""
        if path.stat().st_ino not in self.files:
            return False
        while path != top:
            if path.name not in self.names.get(path.parent.stat().st_ino, ()):
                return False
            path = path.parent
        return True


@pytest.fixture
def disk(monkeypatch: pytest.MonkeyPatch) -> Disk:
    return Disk(monkeypatch)


def _commit(root: Path, *payloads: bytes) -> PopperPad:
    pad = PopperPad(root=root)
    pad.init()
    pad.commit_values(blobs=tuple((payload, "text/plain") for payload in payloads))
    return pad


def _files(root: Path) -> dict[str, tuple[int, bytes]]:
    return {
        str(path.relative_to(root)): (path.stat().st_mode, path.read_bytes())
        for path in sorted(root.rglob("*"))
        if path.is_file()
    }


def test_first_commit_syncs_the_new_folders_before_the_log_names_the_objects(tmp_path: Path, disk: Disk) -> None:
    _commit(tmp_path / "pad", *BLOBS)
    assert disk.commits == 1
    assert disk.missing_at_commit == []


@pytest.mark.parametrize("second", [BLOBS[:1], BLOBS[:2], BLOBS[1:3]])
def test_commit_is_safe_after_another_writer_was_stopped_at_any_call(
    tmp_path: Path, disk: Disk, second: tuple[bytes, ...]
) -> None:
    calls = 0
    finished = False
    while not finished:
        root = tmp_path / str(calls)
        disk.calls_left = calls
        try:
            _commit(root, *BLOBS[:2])
            finished = True
        except Stopped:
            pass
        disk.calls_left = -1
        before = disk.commits
        _commit(root, *second)
        assert disk.commits == before + 1
        assert disk.missing_at_commit == [], f"first writer stopped after {calls} calls"
        calls += 1
    assert calls > 10


def test_single_put_is_durable_when_it_returns_even_if_the_object_was_there(tmp_path: Path, disk: Disk) -> None:
    store = ContentAddressedStore(root=tmp_path / "cas")
    path = Path(store.put_bytes(b"first").path)
    assert disk.holds(path, top=tmp_path)

    digest = sha256_bytes(b"left behind").split(":")[1]
    left = store.obj_dir / digest[:2] / digest[2:]
    left.parent.mkdir()
    left.write_bytes(b"left behind")
    disk.files.add(left.stat().st_ino)  # writers sync a file before they rename it
    for other in (store, ContentAddressedStore(root=tmp_path / "cas")):
        result = other.put_bytes(b"left behind")
        assert (result.path, result.bytes_written) == (str(left), 0)
        assert disk.holds(left, top=tmp_path)


def test_a_commit_syncs_each_folder_once_and_later_puts_do_not_repeat_the_parents(tmp_path: Path, disk: Disk) -> None:
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    payloads = tuple((b"many %d" % i, "text/plain") for i in range(900))
    pad.commit_values(blobs=payloads)
    folders = {path.parent.stat().st_ino for path in pad.cas.obj_dir.glob("*/*")}
    parents = [pad.cas.obj_dir, pad.cas.obj_dir.parent, pad.cas.root, pad.root]
    in_store = disk.folder_syncs[:-1]  # the last one belongs to the log
    assert len(in_store) == len(set(in_store)) == len(folders) + len(parents)
    assert set(in_store) == folders | {parent.stat().st_ino for parent in parents}

    known = next(b"again %d" % i for i in range(10_000) if (
        pad.cas.obj_dir / sha256_bytes(b"again %d" % i).split(":")[1][:2]).exists())
    disk.folder_syncs.clear()
    pad.cas.put_bytes(known)
    assert len(disk.folder_syncs) == 1  # only the object's own folder
    assert disk.missing_at_commit == []


def test_a_failed_parent_sync_is_tried_again(tmp_path: Path, disk: Disk) -> None:
    pad = _commit(tmp_path / "pad", b"a")
    folder = next(pad.cas.obj_dir.iterdir())
    fresh = ContentAddressedStore(root=pad.cas.root)
    disk.failing = {pad.cas.obj_dir.stat().st_ino}
    fresh.put_bytes(b"a")  # a folder sync is best effort, so this does not raise
    disk.failing = set()
    disk.names.clear()
    fresh.put_bytes(b"a")
    assert folder.name in disk.names[pad.cas.obj_dir.stat().st_ino]


def test_a_store_that_was_removed_is_synced_again(tmp_path: Path, disk: Disk) -> None:
    pad = _commit(tmp_path / "pad", b"a", b"b")
    shutil.rmtree(pad.root)
    disk.names.clear()
    disk.files.clear()
    pad.init()
    pad.commit_values(blobs=((b"a", "text/plain"), (b"b", "text/plain")))
    assert disk.commits == 2
    assert disk.missing_at_commit == []


def _one_by_one(store: ContentAddressedStore, payloads: tuple[bytes, ...]) -> list[tuple[str, str, int]]:
    """The reference: every object complete before the next one starts."""
    return [(r.ref, r.path, r.bytes_written) for r in map(store.put_bytes, payloads)]


def _together(store: ContentAddressedStore, payloads: tuple[bytes, ...]) -> list[tuple[str, str, int]]:
    with store.batch() as put:
        return [(r.ref, r.path, r.bytes_written) for r in map(put, payloads)]


def _damage(path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(b"damaged")


def _block(path: Path) -> None:
    path.parent.parent.mkdir(parents=True, exist_ok=True)
    path.parent.write_bytes(b"a file where the folder should be")


@pytest.mark.parametrize("bad", [None, 0, 3, len(BLOBS) - 1])
@pytest.mark.parametrize("harm", [_damage, _block])
def test_batch_leaves_the_same_files_and_the_same_error_as_single_puts(
    tmp_path: Path, disk: Disk, bad: int | None, harm: Callable[[Path], None]
) -> None:
    seen = []
    for store_all in (_one_by_one, _together):
        root = tmp_path / "cas"
        store = ContentAddressedStore(root=root)
        store.put_bytes(BLOBS[1])  # one object is there already
        if bad is not None:
            harm(store._path_for_ref(sha256_bytes(BLOBS[bad])))
        try:
            outcome: object = store_all(store, BLOBS)
        except (OSError, ValueError) as error:
            outcome = (type(error), str(error))
        seen.append((outcome, _files(root)))
        for name in seen[-1][1]:  # after an error too, what was stored is as durable as before
            path = root / name
            if path.read_bytes() in BLOBS:
                assert disk.holds(path, top=tmp_path)
        shutil.rmtree(root)
        disk.names.clear()
        disk.files.clear()
    assert seen[0] == seen[1]
    if bad is None:
        assert isinstance(outcome, list) and len(seen[1][1]) == len(BLOBS)
    else:
        assert isinstance(outcome, tuple)
        assert len(seen[1][1]) == len({*BLOBS[:bad], BLOBS[1]}) + 1  # and no temporary file


@pytest.mark.parametrize("store_all", [_one_by_one, _together])
def test_full_disk_keeps_the_earlier_objects_and_leaves_no_temporary_file(
    tmp_path: Path, disk: Disk, store_all: Callable[..., object]
) -> None:
    store = ContentAddressedStore(root=tmp_path / "cas")
    disk.files_until_full = 5
    with pytest.raises(OSError, match="No space left on device"):
        store_all(store, BLOBS)
    left = [path for path in store.root.rglob("*") if path.is_file()]
    assert sorted(path.read_bytes() for path in left) == sorted(BLOBS[:5])
    assert all(disk.holds(path, top=tmp_path) for path in left)


@pytest.mark.parametrize("store_all", [_one_by_one, _together])
def test_object_damaged_while_it_was_written_is_reported_and_its_name_is_still_synced(
    tmp_path: Path, disk: Disk, monkeypatch: pytest.MonkeyPatch, store_all: Callable[..., object]
) -> None:
    store = ContentAddressedStore(root=tmp_path / "cas")
    rename = os.replace

    def rename_and_damage(source: str, target: str) -> None:
        rename(source, target)
        Path(target).write_bytes(b"damaged")

    monkeypatch.setattr(os, "replace", rename_and_damage)
    with pytest.raises(ValueError, match="CAS corruption: written object hash mismatch"):
        store_all(store, BLOBS)
    (left,) = [path for path in store.root.rglob("*") if path.is_file()]
    assert disk.holds(left, top=tmp_path)


class _EqualToAll(bytes):
    __hash__ = bytes.__hash__

    def __eq__(self, other: object) -> bool:
        return True


@pytest.mark.parametrize(
    "data", [b"payload", _EqualToAll(b"payload"), bytearray(b"payload"), memoryview(b"\1\0\0\0\2\0\0\0").cast("i")]
)
def test_damaged_object_is_reported_for_every_kind_of_bytes(tmp_path: Path, data: bytes) -> None:
    store = ContentAddressedStore(root=tmp_path / "cas")
    path = Path(store.put_bytes(data).path)
    assert store.put_bytes(data).bytes_written == 0
    path.write_bytes(b"\1\2")  # equal to the last one, compared number by number
    with pytest.raises(ValueError, match="CAS corruption: existing object hash mismatch"):
        store.put_bytes(data)


def test_object_written_through_a_dangling_link_is_synced_where_it_lands(tmp_path: Path, disk: Disk) -> None:
    store = ContentAddressedStore(root=tmp_path / "cas")
    path = store._path_for_ref(sha256_bytes(b"linked"))
    path.parent.mkdir(parents=True)
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    path.symlink_to(elsewhere / "landed")
    assert store.put_bytes(b"linked").bytes_written == len(b"linked")
    assert (elsewhere / "landed").read_bytes() == b"linked"
    assert "landed" in disk.names[elsewhere.stat().st_ino]
    assert path.name in disk.names[path.parent.stat().st_ino]


def test_wrong_planned_ref_stops_the_commit_after_that_object(tmp_path: Path, disk: Disk) -> None:
    from types import SimpleNamespace

    pad = PopperPad(root=tmp_path / "pad")
    items = [SimpleNamespace(payload=payload, ref=sha256_bytes(payload)) for payload in BLOBS[:4]]
    items[2].ref = sha256_bytes(b"something else")
    with pytest.raises(ValueError, match="planned blob ref differs from staged CAS ref"):
        pad._stage_commit_payloads(SimpleNamespace(objects=items[:1], blobs=items[1:]))  # type: ignore[arg-type]
    stored = [pad.cas._path_for_ref(sha256_bytes(payload)) for payload in BLOBS[:4]]
    assert [path.exists() for path in stored] == [True, True, True, False]
    assert all(disk.holds(path, top=pad.root) for path in stored[:3])
