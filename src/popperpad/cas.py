from __future__ import annotations

import json
import os
import tempfile
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .canonical import canonical_json_bytes, sha256_bytes
from .refs import REF_RE, require


@dataclass(frozen=True)
class CasPutResult:
    ref: str
    path: str
    bytes_written: int


def _sync_folder(folder: Path) -> bool:
    """Make the names in a folder survive a power cut. Best effort: a failure is reported, never raised."""

    try:
        descriptor = os.open(str(folder), os.O_DIRECTORY)
        try:
            os.fsync(descriptor)
        finally:
            os.close(descriptor)
    except Exception:
        return False
    return True


def _atomic_write_bytes(path: Path, data: bytes, *, mode: int = 0o600) -> Path:
    """Write, sync and rename one file. Return its folder, which the caller must still sync."""

    path = path.resolve()
    folder = path.parent
    if not folder.is_dir():
        folder.mkdir(parents=True, exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix=path.name + ".", suffix=".tmp", dir=str(folder))
    tmp_path = Path(tmp)
    try:
        os.fchmod(fd, int(mode))
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.replace(str(tmp_path), str(path))
        return folder
    finally:
        try:
            if tmp_path.exists():
                tmp_path.unlink()
        except Exception:
            pass


class ContentAddressedStore:
    """
    Content-addressed store for PopperPad objects and blobs.

    Layout:
      root/
        objects/
          sha256/
            ab/
              <rest_of_hex>

    An object survives a power cut once its file, its name in ``ab`` and the names of the folders
    above it, up to the store root, are all synced. Whoever returns a ref must have synced them, even when the object or
    the folder was already there: the process that made it may have been stopped before its own sync.
    """

    def __init__(self, *, root: Path):
        self.root = Path(root).resolve()
        self.obj_dir = self.root / "objects" / "sha256"
        self._above = (self.obj_dir, self.obj_dir.parent, self.root)
        # Folders whose own name this store has seen and then synced. Only saves repeated syncs.
        self._settled: set[Path] = set()

    def _path_for_ref(self, ref: str) -> Path:
        require(isinstance(ref, str) and bool(REF_RE.fullmatch(ref)), "invalid ref (expected sha256:<64hex>)")
        hex_ = ref.split(":", 1)[1]
        return self.obj_dir / hex_[:2] / hex_[2:]

    @contextmanager
    def batch(self) -> Iterator[Callable[[bytes], CasPutResult]]:
        """Yield a ``put_bytes`` whose objects are durable only once the ``with`` block has ended.

        Each folder is then synced once instead of once per object. This also happens when the
        block fails, so the objects stored before the failure are as durable as single puts.
        Do not call it after the block: nothing would sync the folder.
        """

        folders: dict[Path, None] = {}  # a dict keeps the order of the syncs fixed
        try:
            yield lambda data: self._put(data, folders)
        finally:
            if folders:
                self._sync_names(folders)

    def _put(self, data: bytes, folders: dict[Path, None]) -> CasPutResult:
        """Store one object and add the folders that must be synced before anything may rely on it."""

        ref = sha256_bytes(data)
        p = self._path_for_ref(ref)
        folder = p.parent
        if p.exists():
            cur = p.read_bytes()
            # Equal bytes need no second hash. bytes() copies no bytes object, and keeps any other == out of the check.
            require(cur == bytes(data) or sha256_bytes(cur) == ref, "CAS corruption: existing object hash mismatch")
            folders[folder] = None
            return CasPutResult(ref=ref, path=str(p), bytes_written=0)
        if not folder.is_dir():  # new, or removed by someone since this store synced its name
            self._settled.difference_update(path for path in (folder, *self._above) if not path.is_dir())
            folder.mkdir(parents=True, exist_ok=True)
        written_in = _atomic_write_bytes(p, data, mode=0o600)
        folders[folder] = folders[written_in] = None  # the same folder unless there is a symlink
        chk = p.read_bytes()
        require(sha256_bytes(chk) == ref, "CAS corruption: written object hash mismatch")
        return CasPutResult(ref=ref, path=str(p), bytes_written=len(data))

    def _sync_names(self, folders: dict[Path, None]) -> None:
        """Sync the given folders, then the parent of every folder on the way that is not settled yet."""

        unsettled = [folder for folder in (*folders, *self._above) if folder not in self._settled]
        synced = {
            folder
            for folder in dict.fromkeys((*folders, *(folder.parent for folder in unsettled)))
            if _sync_folder(folder)
        }
        self._settled.update(folder for folder in unsettled if folder.parent in synced)

    def put_bytes(self, data: bytes) -> CasPutResult:
        with self.batch() as put:
            return put(data)

    def get_bytes(self, ref: str) -> bytes:
        p = self._path_for_ref(ref)
        data = p.read_bytes()
        require(sha256_bytes(data) == ref, "CAS corruption: object hash mismatch on read")
        return data

    def holds(self, ref: str, data: bytes) -> bool:
        """True when the stored file for ``ref`` contains exactly ``data``.

        For a caller that kept bytes it already verified. False gives no reason: ``get_bytes`` does.
        """
        try:
            # The path of _path_for_ref as text: building Path objects takes longer than the read itself.
            with open(f"{self.obj_dir}/{ref[7:9]}/{ref[9:]}", "rb", buffering=0) as handle:
                return handle.read() == data
        except OSError:
            return False

    def put_json(self, obj: Any) -> CasPutResult:
        return self.put_bytes(canonical_json_bytes(obj))

    def get_json(self, ref: str) -> Any:
        return self.parse_json(self.get_bytes(ref))

    @staticmethod
    def parse_json(b: bytes) -> Any:
        obj = json.loads(b.decode("utf-8"))
        require(canonical_json_bytes(obj) == b, "CAS JSON is not canonical (integrity check failed)")
        return obj

