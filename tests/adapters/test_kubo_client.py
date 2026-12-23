"""The IPFS client, against a small stand-in that speaks a node's real wire format.

Set POPPERPAD_IPFS_API to also run the round trip against a node.
"""
from __future__ import annotations

import io
import json
import os
import re
import tarfile
import threading
from email.parser import BytesParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import parse_qs, unquote, urlsplit

import pytest

from popperpad.adapters import kubo
from popperpad.adapters.kubo import KuboClient
from popperpad.canonical import sha256_bytes
from popperpad.refs import ValidationError


class Node(ThreadingHTTPServer):
    """Keeps directories in memory. ``answers`` replaces the reply to a command; status None sends the bytes alone."""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.directories: dict[str, dict[str, bytes]] = {}
        self.pinned: set[str] = set()
        self.answers: dict[str, tuple[int, bytes]] = {}
        self.api = f"http://127.0.0.1:{self.server_address[1]}"

    def handle_error(self, request, client_address):
        pass  # a client that refuses a reply hangs up


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_args):
        pass

    def do_POST(self):
        url = urlsplit(self.path)
        command = url.path.removeprefix("/api/v0/")
        query = {name: values[0] for name, values in parse_qs(url.query).items()}
        body = self._body()
        status, reply = self.server.answers.get(command) or getattr(self, "do_" + command.replace("/", "_"))(query, body)
        if status is None:
            self.wfile.write(reply)
            self.close_connection = True
            return
        self.send_response(status)
        self.send_header("Content-Length", str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)

    def _body(self):
        if self.headers.get("Transfer-Encoding") != "chunked":
            return b""
        data = b""
        while size := int(self.rfile.readline() or b"0", 16):
            data += self.rfile.read(size)
            self.rfile.readline()
        self.rfile.readline()
        return data

    def do_add(self, query, body):
        assert query == {"cid-version": "1", "pin": "true", "progress": "false"}
        message = BytesParser().parsebytes(b"Content-Type: " + self.headers["Content-Type"].encode() + b"\r\n\r\n" + body)
        names = [part["Content-Disposition"] for part in message.get_payload()]
        assert all(re.fullmatch(r'form-data; name="file"; filename="[-.\w%~]+"', name, re.ASCII) for name in names)
        files = {unquote(part.get_filename()).removeprefix("bundle/"): part.get_payload(decode=True)
                 for part in message.get_payload()}
        cid = "bafy" + sha256_bytes(repr(sorted(files.items())).encode())[7:]
        self.server.directories[cid] = files
        self.server.pinned.add(cid)
        names = [f"bundle/{name}" for name in files] + ["bundle/objects", "bundle"]
        lines = [json.dumps({"Name": name, "Hash": cid if name == "bundle" else "bafyother", "Size": "1"}) for name in names]
        return 200, "\n".join(lines).encode() + b"\n"

    def do_pin_add(self, query, _body):
        self.server.pinned.add(query["arg"])
        return 200, json.dumps({"Pins": [query["arg"]]}).encode()

    def do_pin_ls(self, query, _body):
        cid = query["arg"]
        if cid in self.server.pinned:
            return 200, json.dumps({"Keys": {cid: {"Type": "recursive"}}}).encode()
        return 500, json.dumps({"Message": f"path '{cid}' is not pinned", "Code": 0, "Type": "error"}).encode()

    def do_get(self, query, _body):
        cid = query["arg"]
        if cid not in self.server.directories:
            return 500, json.dumps({"Message": "not found", "Code": 0, "Type": "error"}).encode()
        return 200, archive([(cid, None), *((f"{cid}/{name}", data) for name, data in self.server.directories[cid].items())])


def archive(entries, kind=None):
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w") as tar:
        for name, data in entries:
            info = tarfile.TarInfo(name)
            if data is None:
                info.type = tarfile.DIRTYPE
                tar.addfile(info)
            else:
                info.type, info.size = kind or tarfile.REGTYPE, len(data)
                tar.addfile(info, io.BytesIO(data))
    return out.getvalue()


@pytest.fixture
def node():
    server = Node()
    thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01})
    thread.start()
    yield server
    server.shutdown()
    thread.join()
    server.server_close()


def tree(root: Path) -> dict[str, bytes]:
    return {path.relative_to(root).as_posix(): path.read_bytes() for path in root.rglob("*") if path.is_file()}


@pytest.fixture
def bundle(tmp_path):
    root = tmp_path / "in"
    for name, data in {"manifest.json": b"{}", "objects/sha256/ab/sha256-ab.json": b"--x\r\n--", "blobs/empty": b"",
                       "blobs/big": bytes(range(256)) * 9000, "blobs/a b%20;\"é": b"odd name"}.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_bytes(data)
    return root


def round_trip(api, bundle, out):
    client = KuboClient(api)
    cid = client.add_dir(str(bundle))
    assert client.is_pinned(cid)
    client.pin(cid)
    out.mkdir()
    client.get(cid, str(out))
    assert [path.name for path in out.iterdir()] == [cid]
    assert tree(out / cid) == tree(bundle)
    return cid


def test_a_directory_comes_back_unchanged(node, bundle, tmp_path):
    cid = round_trip(node.api, bundle, tmp_path / "out")
    node.pinned.clear()
    assert not KuboClient(node.api).is_pinned(cid)


@pytest.mark.skipif("POPPERPAD_IPFS_API" not in os.environ, reason="needs an IPFS node")
def test_a_directory_comes_back_unchanged_from_a_real_node(bundle, tmp_path):
    cid = round_trip(os.environ["POPPERPAD_IPFS_API"], bundle, tmp_path / "out")
    assert cid.startswith("bafy")
    assert not KuboClient(os.environ["POPPERPAD_IPFS_API"]).is_pinned("bafkreigh2akiscaildcqabsyg3dfr6chu3fgpregiymsck7e7aqa4s52zy")


@pytest.mark.parametrize("name", ["../out", "/etc/x", "cid/../../x", "cid/a/../../../x"])
def test_an_archive_cannot_write_outside_its_directory(node, tmp_path, name):
    node.answers["get"] = 200, archive([("cid", None), (name, b"x")])
    out = tmp_path / "deep" / "out"
    out.mkdir(parents=True)
    with pytest.raises(ValidationError, match="unsafe path"):
        KuboClient(node.api).get("cid", str(out))
    assert tree(tmp_path) == {}


@pytest.mark.parametrize("kind", [tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.CHRTYPE, tarfile.FIFOTYPE, tarfile.GNUTYPE_SPARSE])
def test_an_archive_holds_only_files_and_folders(node, tmp_path, kind):
    node.answers["get"] = 200, archive([("cid", None), ("cid/x", b"")], kind=kind)
    with pytest.raises(ValidationError, match="unexpected kind"):
        KuboClient(node.api).get("cid", str(tmp_path))


def test_a_file_with_holes_is_refused(node, tmp_path):
    """Such an entry has the type of a plain file, but its size says nothing about what it holds."""

    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=tarfile.PAX_FORMAT) as tar:
        info = tarfile.TarInfo("cid/x")
        info.size = 1
        info.pax_headers = {"GNU.sparse.map": "5,1", "GNU.sparse.size": "6"}
        tar.addfile(info, io.BytesIO(b"x"))
    node.answers["get"] = 200, out.getvalue()
    with pytest.raises(ValidationError, match="unexpected kind"):
        KuboClient(node.api).get("cid", str(tmp_path))


def test_an_archive_cannot_replace_a_file_it_already_wrote(node, tmp_path):
    node.answers["get"] = 200, archive([("cid/x", b"1"), ("cid/x", b"2")])
    with pytest.raises(FileExistsError):
        KuboClient(node.api).get("cid", str(tmp_path))


@pytest.mark.parametrize("limit, value, message", [
    ("MAX_RETRIEVED_ENTRIES", 2, "too many entries"),
    ("MAX_RETRIEVED_BYTES", 7, "too large"),
    ("MAX_STREAM_BYTES", 2000, "too long"),
])
def test_an_archive_is_bounded(node, tmp_path, monkeypatch, limit, value, message):
    node.answers["get"] = 200, archive([("cid", None), ("cid/x", b"1234"), ("cid/y", b"5678")])
    monkeypatch.setattr(kubo, limit, value)
    with pytest.raises(ValidationError, match=message):
        KuboClient(node.api).get("cid", str(tmp_path))


def test_an_archive_at_the_limits_is_accepted(node, tmp_path, monkeypatch):
    data = archive([("cid", None), ("cid/x", b"1234"), ("cid/y", b"5678")])
    node.answers["get"] = 200, data
    monkeypatch.setattr(kubo, "MAX_RETRIEVED_ENTRIES", 3)
    monkeypatch.setattr(kubo, "MAX_RETRIEVED_BYTES", 8)
    monkeypatch.setattr(kubo, "MAX_STREAM_BYTES", len(data))
    KuboClient(node.api).get("cid", str(tmp_path))
    assert tree(tmp_path) == {"cid/x": b"1234", "cid/y": b"5678"}


def test_the_largest_manifest_fits_the_entry_limit():
    refs = kubo.MAX_MANIFEST_BYTES // len('"sha256:' + "0" * 64 + '",')
    assert 2 * refs + 16 <= kubo.MAX_RETRIEVED_ENTRIES


@pytest.mark.parametrize("reply", [b"", b"not a tar", archive([("cid/x", b"1" * 5000)])[:3000]])
def test_a_damaged_archive_is_an_error(node, tmp_path, reply):
    node.answers["get"] = 200, reply
    with pytest.raises(RuntimeError, match="IPFS get failed"):
        KuboClient(node.api).get("cid", str(tmp_path))


def test_the_node_says_what_went_wrong(node, bundle, tmp_path):
    client = KuboClient(node.api)
    with pytest.raises(RuntimeError, match="IPFS get failed: not found"):
        client.get("missing", str(tmp_path / "out"))
    node.answers["pin/add"] = 500, b"plain words"
    with pytest.raises(RuntimeError, match="IPFS pin/add failed: plain words"):
        client.pin("cid")
    node.answers["pin/ls"] = 500, b'{"Message": "something else"}'
    with pytest.raises(ValidationError, match="something else"):
        client.is_pinned("cid")
    node.answers["add"] = 200, b'{"Name": "bundle/x", "Hash": "a"}\n{"Message": "disk full", "Type": "error"}\n'
    with pytest.raises(RuntimeError, match="disk full"):
        client.add_dir(str(bundle))


@pytest.mark.parametrize("reply", [
    b"", b'{"Name": "bundle/x", "Hash": "a"}', b'{"Name": "bundle", "Hash": 5}', b'{"Name": "bundle"}', b"[1]",
    b'{"Name": "bundle", "Hash": "a"}\n{"Name": "bundle", "Hash": "b"}',
])
def test_an_add_that_names_no_single_directory_is_refused(node, bundle, reply):
    node.answers["add"] = 200, reply
    with pytest.raises(ValidationError):
        KuboClient(node.api).add_dir(str(bundle))


def test_a_reply_is_bounded(node, monkeypatch):
    node.answers["pin/add"] = 200, b"x" * 11
    monkeypatch.setattr(kubo, "MAX_REPLY_BYTES", 10)
    with pytest.raises(ValidationError, match="too long"):
        KuboClient(node.api).pin("cid")


@pytest.mark.parametrize("reply", [b"", b"junk\r\n\r\n", b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort",
                                   b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n9\r\nshort"])
def test_a_broken_reply_is_an_error(node, reply):
    node.answers["pin/add"] = None, reply
    with pytest.raises((RuntimeError, OSError), match="IPFS pin/add failed: (BadStatusLine|IncompleteRead)|closed connection"):
        KuboClient(node.api).pin("cid")


def test_a_symlink_is_not_followed_when_adding(node, bundle, tmp_path):
    (tmp_path / "secret").write_bytes(b"secret")
    (bundle / "link").symlink_to(tmp_path / "secret")
    with pytest.raises(ValidationError, match="symlink"):
        KuboClient(node.api).add_dir(str(bundle))
    assert node.directories == {}


@pytest.mark.parametrize("api", ["", "127.0.0.1:5001", "ftp://127.0.0.1", "http://", "http://h:port", "http://h/api",
                                 "http://h?x=1", "http://h#x", "http://user@h"])
def test_an_unusable_address_is_refused(api):
    with pytest.raises(ValidationError, match="IPFS API address"):
        KuboClient(api)
