"""A small client for the RPC API of an IPFS (Kubo) node, using only the standard library.

What the node returns is untrusted: its size and its time are bounded here, and the caller checks it by hash.
"""
from __future__ import annotations

import http.client
import io
import json
import re
import secrets
import socket
import threading
from collections.abc import Iterator
from contextlib import contextmanager, suppress
from pathlib import Path
from typing import IO, Any
from urllib.parse import quote, urlencode, urlsplit

from ..refs import ValidationError, require
from .bundle import MAX_MANIFEST_BYTES, MAX_TOTAL_PAYLOAD_BYTES


DEFAULT_API = "http://127.0.0.1:5001"
DEFAULT_TIMEOUT = 600
MAX_TIMEOUT = 604_800  # a week
# The node may be silent for this many seconds.
_SILENCE = 120
# One line for each file and folder that was added.
MAX_REPLY_BYTES = 16_777_216
_MAX_LINE_BYTES = 65_536
# Besides its payloads a bundle holds its manifest and an index that repeats the refs in it.
MAX_RETRIEVED_BYTES = MAX_TOTAL_PAYLOAD_BYTES + 2 * MAX_MANIFEST_BYTES
# The largest manifest names fewer than 14,200 payloads. Each is one file in at most one folder of its own.
MAX_RETRIEVED_ENTRIES = 32_768
# The deepest file in a bundle is objects/sha256/ab/sha256-....json, in the folder named after the content id.
_ENTRY_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]*(?:/[A-Za-z0-9][A-Za-z0-9._-]*){0,4}/?", re.ASCII)
_CHUNK = 1_048_576
_TAR_BLOCK = 512


class KuboClient:
    """Talks to one node. It follows no redirect, uses no proxy, and spends at most ``timeout`` seconds on a request."""

    def __init__(self, api: str = DEFAULT_API, *, timeout: float = DEFAULT_TIMEOUT):
        problem = f"the IPFS API address must look like {DEFAULT_API}"
        try:
            parts = urlsplit(api)
            self._port = parts.port
        except ValueError as exc:
            raise ValidationError(problem) from exc
        require(parts.scheme in ("http", "https") and bool(parts.hostname), problem)
        require(parts.path in ("", "/") and not (parts.query or parts.fragment or parts.username), problem)
        require(1 <= timeout <= MAX_TIMEOUT, f"the time limit must be between 1 and {MAX_TIMEOUT} seconds")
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
                raise RuntimeError(f"IPFS get failed: {_error_message(response.read(_MAX_LINE_BYTES))}")
            _extract(response, Path(out_dir))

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
        connection = kind(self._host, self._port, timeout=min(self._timeout, _SILENCE))
        too_late = threading.Event()
        try:
            connection.connect()
            # The connection's own limit starts again with every byte, so a slow node would never reach it.
            timer = threading.Timer(self._timeout, _hang_up, (connection.sock, too_late))
            timer.daemon = True
            timer.start()
            try:
                yield connection
            finally:
                timer.cancel()
            require(not too_late.is_set(), "the reply may be cut off")
        except (http.client.HTTPException, OSError, ValueError) as exc:
            if too_late.is_set():
                raise RuntimeError(f"IPFS {command} took more than {self._timeout:g} seconds") from exc
            if isinstance(exc, http.client.HTTPException):
                raise RuntimeError(f"IPFS {command} failed: {type(exc).__name__}: {exc}") from exc
            raise
        finally:
            connection.close()


def _hang_up(connected: socket.socket, too_late: threading.Event) -> None:
    too_late.set()
    with suppress(OSError):
        connected.shutdown(socket.SHUT_RDWR)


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


def _extract(reply: IO[bytes], out_dir: Path) -> None:
    """Unpack plain files and folders below ``out_dir``. Each folder needs an entry of its own, before what it holds."""

    entries = total = 0
    while entry := _next_entry(reply):
        name, size, is_folder = entry
        entries, total = entries + 1, total + size
        require(entries <= MAX_RETRIEVED_ENTRIES, "the retrieved directory has too many entries")
        require(total <= MAX_RETRIEVED_BYTES, "the retrieved directory is too large")
        target = out_dir / name
        if is_folder:
            target.mkdir()
            continue
        with target.open("xb") as handle:
            for start in range(0, size, _CHUNK):
                handle.write(_exactly(reply, min(_CHUNK, size - start)))
        _exactly(reply, -size % _TAR_BLOCK)


def _next_entry(reply: IO[bytes]) -> tuple[str, int, bool] | None:
    """The next name, its size and whether it is a folder, or None at the end of the tar stream.

    This reads the one form that a node writes: an extended header with the time and any long name, then the entry.
    """

    header = _exactly(reply, _TAR_BLOCK)
    if not any(header):
        return None
    kind, size = _kind_and_size(header)
    long_name = None
    if kind == b"x":
        require(size <= _TAR_BLOCK, "an extended header in the retrieved directory is too long")
        for record in _exactly(reply, _TAR_BLOCK)[:size].splitlines():
            field = re.fullmatch(rb"[0-9]+ (?:path=(.*)|[acm]time=.*)", record)
            require(field is not None, "unexpected extended header in the retrieved directory")
            assert field is not None
            long_name = field[1] or long_name
        header = _exactly(reply, _TAR_BLOCK)
        kind, size = _kind_and_size(header)
    name = (long_name or header[:100].split(b"\0")[0]).decode("utf-8", "replace")
    require(kind in (b"0", b"5"), f"unexpected kind of entry in the retrieved directory: {name}")
    require(_ENTRY_NAME.fullmatch(name) is not None, f"unexpected name in the retrieved directory: {name}")
    return name, size, kind == b"5"


def _kind_and_size(header: bytes) -> tuple[bytes, int]:
    size = re.fullmatch(rb"([0-7]{11})[ \0]", header[124:136])
    require(size is not None and header[257:263] == b"ustar\0", "the retrieved directory is not a tar stream")
    assert size is not None
    return header[156:157], int(size[1], 8)


def _exactly(reply: IO[bytes], size: int) -> bytes:
    data = reply.read(size)
    require(len(data) == size, "the retrieved directory was cut off")
    return data


def _json_lines(reply: bytes) -> Iterator[dict[str, Any]]:
    lines = io.BytesIO(reply)
    while line := lines.readline(_MAX_LINE_BYTES):
        entry = json.loads(line)
        require(isinstance(entry, dict), "the IPFS node's reply is malformed")
        if entry.get("Type") == "error":
            raise RuntimeError(f"IPFS failed: {entry.get('Message')}")
        yield entry


def _error_message(reply: bytes) -> str:
    try:
        message = json.loads(reply[:_MAX_LINE_BYTES])["Message"]
    except (KeyError, TypeError, ValueError):
        message = reply[:200].decode("utf-8", "replace").strip()
    return str(message)
