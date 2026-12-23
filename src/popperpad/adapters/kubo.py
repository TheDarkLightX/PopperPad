"""A small client for the RPC API of an IPFS (Kubo) node, using only the standard library.

What the node returns is untrusted: it is bounded here and checked by hash by the caller.
"""
from __future__ import annotations

import http.client
import json
import secrets
import tarfile
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path, PurePosixPath
from typing import IO, Any
from urllib.parse import quote, urlencode, urlsplit

from ..refs import ValidationError, require
from .bundle import MAX_MANIFEST_BYTES, MAX_TOTAL_PAYLOAD_BYTES


DEFAULT_API = "http://127.0.0.1:5001"
MAX_REPLY_BYTES = 67_108_864
# Besides its payloads a bundle holds its manifest and an index that repeats the refs in it.
MAX_RETRIEVED_BYTES = MAX_TOTAL_PAYLOAD_BYTES + 2 * MAX_MANIFEST_BYTES
# The largest manifest names fewer than 14,200 payloads. Each is one file in at most one folder of its own.
MAX_RETRIEVED_ENTRIES = 32_768
MAX_STREAM_BYTES = MAX_RETRIEVED_BYTES + 2_048 * MAX_RETRIEVED_ENTRIES
_CHUNK = 1_048_576


class KuboClient:
    """Talks to one node. It follows no redirect and uses no proxy."""

    def __init__(self, api: str = DEFAULT_API, *, timeout: float = 120.0):
        problem = f"the IPFS API address must look like {DEFAULT_API}"
        try:
            parts = urlsplit(api)
            self._port = parts.port
        except ValueError as exc:
            raise ValidationError(problem) from exc
        require(parts.scheme in ("http", "https") and bool(parts.hostname), problem)
        require(parts.path in ("", "/") and not (parts.query or parts.fragment or parts.username), problem)
        self._https = parts.scheme == "https"
        self._host = str(parts.hostname)
        self._timeout = timeout

    def add_dir(self, path: str) -> str:
        """Add and pin a directory. Returns the content id of its root."""

        root = Path(path)
        boundary = secrets.token_hex(16)
        reply = self._call(
            "add",
            {"cid-version": "1", "pin": "true", "progress": "false"},
            body=_multipart(root, boundary),
            headers={"Content-Type": f"multipart/form-data; boundary={boundary}"},
        )
        cids = [entry.get("Hash") for entry in _json_lines(reply) if entry.get("Name") == "bundle"]
        require(len(cids) == 1 and isinstance(cids[0], str), "the IPFS node did not report the added directory")
        return str(cids[0])

    def pin(self, cid: str) -> None:
        self._call("pin/add", {"arg": cid})

    def is_pinned(self, cid: str) -> bool:
        status, reply = self._read("pin/ls", {"arg": cid, "type": "recursive"})
        if status == 200:
            return True
        message = _error_message(reply)
        require("is not pinned" in message, f"IPFS pin/ls failed: {message}")
        return False

    def get(self, cid: str, out_dir: str) -> None:
        """Write the directory ``cid`` to ``out_dir/cid``, refusing anything too large for a bundle."""

        with self._connection("get") as connection:
            connection.request("POST", _path("get", {"arg": cid}))
            response = connection.getresponse()
            if response.status != 200:
                raise RuntimeError(f"IPFS get failed: {_error_message(response.read(_CHUNK))}")
            _extract(_Bounded(response), Path(out_dir))

    def _call(self, command: str, query: dict[str, str], **request: Any) -> bytes:
        status, reply = self._read(command, query, **request)
        if status != 200:
            raise RuntimeError(f"IPFS {command} failed: {_error_message(reply)}")
        return reply

    def _read(self, command: str, query: dict[str, str], **request: Any) -> tuple[int, bytes]:
        with self._connection(command) as connection:
            connection.request("POST", _path(command, query), **request)
            response = connection.getresponse()
            reply = response.read(MAX_REPLY_BYTES + 1)
            require(len(reply) <= MAX_REPLY_BYTES, f"the IPFS node's reply to {command} is too long")
            if response.length:  # A read with a limit does not report a reply that was cut off.
                raise http.client.IncompleteRead(reply, response.length)
            return response.status, reply

    @contextmanager
    def _connection(self, command: str) -> Iterator[http.client.HTTPConnection]:
        kind = http.client.HTTPSConnection if self._https else http.client.HTTPConnection
        connection = kind(self._host, self._port, timeout=self._timeout)
        try:
            yield connection
        except (http.client.HTTPException, tarfile.TarError) as exc:
            raise RuntimeError(f"IPFS {command} failed: {type(exc).__name__}: {exc}") from exc
        finally:
            connection.close()


class _Bounded:
    """A reply that may not be longer than any bundle needs."""

    def __init__(self, reply: IO[bytes]):
        self._reply = reply
        self._left = MAX_STREAM_BYTES

    def read(self, size: int) -> bytes:
        data = self._reply.read(min(size, self._left + 1))
        self._left -= len(data)
        require(self._left >= 0, "the IPFS node's reply to get is too long")
        return data


def _path(command: str, query: dict[str, str]) -> str:
    return f"/api/v0/{command}?{urlencode(query)}"


def _multipart(root: Path, boundary: str) -> Iterator[bytes]:
    for path in sorted(root.rglob("*")):
        require(not path.is_symlink(), f"a bundle must not contain symlinks: {path}")
        if not path.is_file():
            continue
        name = quote(f"bundle/{path.relative_to(root).as_posix()}", safe="")
        yield (
            f'--{boundary}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\n'
            "Content-Type: application/octet-stream\r\n\r\n"
        ).encode("ascii")
        with path.open("rb") as handle:
            while chunk := handle.read(_CHUNK):
                yield chunk
        yield b"\r\n"
    yield f"--{boundary}--\r\n".encode("ascii")


def _extract(stream: _Bounded, out_dir: Path) -> None:
    """Unpack a tar stream of plain files and folders that stay below ``out_dir``."""

    entries = total = 0
    with tarfile.open(fileobj=stream, mode="r|") as archive:  # type: ignore[call-overload]
        for member in archive:
            entries += 1
            require(entries <= MAX_RETRIEVED_ENTRIES, "the retrieved directory has too many entries")
            plain = member.type in (tarfile.REGTYPE, tarfile.DIRTYPE) and not member.issparse()
            require(plain, f"unexpected kind of entry in the retrieved directory: {member.name}")
            parts = PurePosixPath(member.name).parts
            require(bool(parts) and parts[0] != "/" and ".." not in parts, f"unsafe path in the retrieved directory: {member.name}")
            target = out_dir.joinpath(*parts)
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            total += member.size
            require(total <= MAX_RETRIEVED_BYTES, "the retrieved directory is too large")
            source = archive.extractfile(member)
            require(source is not None, f"unreadable entry in the retrieved directory: {member.name}")
            assert source is not None
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as handle:
                while chunk := source.read(_CHUNK):
                    handle.write(chunk)


def _json_lines(reply: bytes) -> list[dict[str, Any]]:
    entries = [json.loads(line) for line in reply.splitlines() if line.strip()]
    for entry in entries:
        require(isinstance(entry, dict), "the IPFS node's reply is malformed")
        if entry.get("Type") == "error":
            raise RuntimeError(f"IPFS failed: {entry.get('Message')}")
    return entries


def _error_message(reply: bytes) -> str:
    try:
        message = json.loads(reply)["Message"]
    except (KeyError, TypeError, ValueError):
        message = reply[:200].decode("utf-8", "replace").strip()
    return str(message)
