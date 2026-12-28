"""Bundles on an IPFS node: every byte that a command sends, and what it makes of any answer.

The steps are those of ``modules.cli`` and ``["ask_node", arguments, answers]``. Then ``HOST`` in the arguments stands
for a server that gives one answer to each connection, whatever it is asked.
"""

from __future__ import annotations

import io
import json
import random
import re
import socket
import tarfile
import threading
from collections.abc import Iterator
from contextlib import suppress
from pathlib import PurePosixPath
from typing import Any

import popperpad.cli_market
import popperpad.market_book
from modules import bundle, cli, pad
from modules.bundle import ROOT, SIGNED, SIGNED_ROOT, SMALL, Files, _hex_key, _written
from modules.market_events import ALICE, BOB
from modules.pad import DOMAIN, ref_of


class Node:
    """A server for one command. ``requests`` tells what it was asked."""

    def __init__(self, answers: list[bytes]) -> None:
        self.answers = answers
        self.requests: list[Any] = []
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.address = f"127.0.0.1:{self.listener.getsockname()[1]}"
        self.is_done = False
        self.thread = threading.Thread(target=self._serve)

    def __enter__(self) -> Node:
        self.thread.start()
        return self

    def __exit__(self, *_error: object) -> None:
        self.is_done = True
        socket.create_connection(self.listener.getsockname()).close()
        self.thread.join()
        self.listener.close()

    def _serve(self) -> None:
        while True:
            connection, _ = self.listener.accept()
            with connection:
                if self.is_done:
                    return
                self.requests.append(self._shown(_request(connection)))
                with suppress(OSError):  # The client can hang up.
                    connection.sendall(self.answers.pop(0) if self.answers else b"")

    def _shown(self, request: bytes) -> list[Any]:
        """The head, and the size and digest of the body. The address and the boundary differ from run to run."""
        request = request.replace(self.address.encode(), b"HOST")
        if boundary := re.search(rb"boundary=([0-9a-f]{32})\r\n", request):
            request = request.replace(boundary[1], b"BOUNDARY")
        head, _, body = request.partition(b"\r\n\r\n")
        return [head.decode("latin-1"), len(body), pad.hashlib.sha256(body).hexdigest()]


def _request(connection: socket.socket) -> bytes:
    data = b""
    while part := connection.recv(65_536):
        data += part
        if data.endswith(b"\r\n0\r\n\r\n" if b"\r\nTransfer-Encoding: chunked\r\n" in data else b"\r\n\r\n"):
            break
    return data


class Session(cli.Session):
    """The name of a temporary folder has eight letters that differ from run to run."""

    def ask_node(self, arguments: list[str], answers: list[list[Any]]) -> Any:
        with Node([_unpacked(answer) for answer in answers]) as node:
            shown = self.command([argument.replace("HOST", node.address) for argument in arguments], "")
        shown = json.loads(re.sub(r"(popperpad_ipfs_)\w{8}", r"\1", json.dumps(shown).replace(node.address, "HOST")))
        return [shown, node.requests]


def run(steps: list[list[Any]]) -> list[dict[str, Any]]:
    usual = popperpad.market_book.time, popperpad.cli_market.time
    try:
        return pad.run(steps, Session)
    finally:
        popperpad.market_book.time, popperpad.cli_market.time = usual


CALLS = {"run": run}


def _packed(data: bytes) -> list[Any]:
    """Bytes as hexadecimal digits. A number says how many of the same byte follow, which is the one before it."""
    parts: list[Any] = []
    for run_ in re.finditer(rb"((.)\2{31,})|((?:(?!(.)\4{31}).)+)", data, re.DOTALL):
        parts += [run_[2].hex(), len(run_[1]) - 1] if run_[1] else [run_[3].hex()]
    return parts


def _unpacked(parts: list[Any]) -> bytes:
    data = b""
    for part in parts:
        data += data[-1:] * part if isinstance(part, int) else bytes.fromhex(part)
    return data


def _answer(body: bytes, status: int = 200) -> bytes:
    return f"HTTP/1.1 {status} OK\r\nContent-Length: {len(body)}\r\n\r\n".encode() + body


def _json(value: Any, status: int = 200) -> bytes:
    return _answer(json.dumps(value).encode(), status)


def _tar(entries: list[tuple[str, bytes | None]], kind: bytes | None = None, headers: dict[str, str] | None = None, form: int = tarfile.PAX_FORMAT) -> bytes:
    """As a node writes it: an extended header with the time, and with any long name, before each entry."""
    out = io.BytesIO()
    with tarfile.open(fileobj=out, mode="w", format=form) as tar:
        for name, data in entries:
            info = tarfile.TarInfo(name)
            info.mtime, info.pax_headers = 1.5, headers or {}
            info.type = kind or (tarfile.DIRTYPE if data is None else tarfile.REGTYPE)
            info.size = len(data or b"")
            tar.addfile(info, io.BytesIO(data or b""))
    return out.getvalue().rstrip(b"\0") + b"\0" * 1_024


def _folder(files: Files, cid: str = "cid") -> bytes:
    named: dict[str, bytes | None] = {f"{cid}/{name}": data for name, data in files.items()}
    folders = {str(folder): None for name in named for folder in PurePosixPath(name).parents if folder.name}
    return _tar(sorted((folders | named).items()))


ADDED = b'{"Name":"bundle/x","Hash":"a","Size":"1"}\n{"Name":"bundle","Hash":"cid","Size":"9"}\n'
PINNED, NOT_PINNED = _json({"Keys": {"cid": {}}}), _json({"Message": "path 'cid' is not pinned", "Code": 0}, 500)
NOT_FOUND = _json({"Message": "not found", "Code": 0, "Type": "error"}, 500)
RECEIPT = {
    "schema": "popperpad/adapter/storage-receipt/v1", "adapter": "ipfs-cid-v1", "network": "ipfs", "bundle_root": ROOT, "content_id": "cid",
    "retrieval": {"kind": "cid", "value": "cid"}, "created_at": "2026-01-01T00:00:00Z", "publisher_ref": "", "signature": "",
}  # fmt: skip


def _ask(*arguments: str, answers: tuple[bytes, ...] = (), at: str = "pad", api: str = "http://HOST") -> list[Any]:
    whole = ["--pad", f"PAD/{at}", "adapter", "ipfs", *arguments, "--api", api]
    return ["ask_node", whole, [_packed(answer) for answer in answers]]


def _receipt(**fields: Any) -> list[Any]:
    return _raw_receipt(json.dumps({**RECEIPT, **fields}).encode())


def _raw_receipt(data: bytes) -> list[Any]:
    return ["write", "r.json", data.hex()]


def _publish(*answers: bytes, receipt: str = "PAD/new.json", folder: str = "PAD/in", **more: str) -> list[Any]:
    return _ask("publish", folder, "--receipt", receipt, answers=answers, **more)


def _verify(*answers: bytes, **more: str) -> list[Any]:
    return _ask("verify", "PAD/r.json", answers=answers, **more)


def _import(*answers: bytes, trust: tuple[str, ...] = ("--root", ROOT), **more: str) -> list[Any]:
    return _ask("import", "PAD/r.json", *trust, answers=answers, **more)


SENT = _answer(_folder(SMALL))
# What a server can say in place of an HTTP reply or in the course of one.
BROKEN = (
    b"", b"\r\n", b"junk\r\n\r\n", b"HTTP/1.1\r\n\r\n", b"HTTP/1.1 \r\n\r\n", b"HTTP/1.1 x\r\n\r\n", b"HTTP/1.1 99 x\r\n\r\n", b"HTTP/1.1 1000 x\r\n\r\n", b"HTTP/1.1 +200 x\r\n\r\n", b"HTTP/1.1 200", b"HTTP/1.1 200\r\n",
    b"HTTP/2 200 OK\r\n\r\n", b"HTTP/0.9 200 OK\r\n\r\nx", b"HTTP/1.7 200 OK\r\n\r\nx", b"http/1.1 200 OK\r\n\r\n", b"HTTP/ 200 OK\r\n\r\n", b"\xff\r\n\r\n", b" HTTP/1.1 200 OK\r\n\r\n", b"HTTP/1.0 200 OK\n\nx",
    b"HTTP/1.1 204 No\r\nContent-Length: 5\r\n\r\nhello", b"HTTP/1.1 304 No\r\n\r\nhello", b"HTTP/1.1 100 Continue\r\nX: y\r\n\r\n" + _json({"Message": "later"}, 500), b"HTTP/1.1 100 Continue\r\n\r\n", b"HTTP/1.1 101 x\r\n\r\nhello",
    b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort", b"HTTP/1.1 500 OK\r\nContent-Length: 3\r\n\r\nlonger", b"HTTP/1.1 500 OK\r\nContent-Length: -3\r\n\r\nlonger", b"HTTP/1.1 500 OK\r\nContent-Length: x\r\n\r\nlonger",
    b"HTTP/1.1 500 OK\r\ncontent-LENGTH:3\r\n\r\nlonger", b"HTTP/1.1 500 OK\r\nContent-Length: 99999999999999999999999\r\n\r\nlonger", b"HTTP/1.1 500 OK\r\nContent-Length:\r\n\r\nlonger", b"HTTP/1.1 500 OK\r\nContent-Length: 0\r\n\r\nlonger",
    b"HTTP/1.1 200 OK\r\nA: " + b"x" * 65_531 + b"\r\n\r\n", b"HTTP/1.1 200 OK\r\nA: " + b"x" * 65_532 + b"\r\n\r\n", b"HTTP/1.1 200 " + b"x" * 65_536 + b"\r\n\r\n", b"HTTP/1.1 200 OK\r\n" + b"A: b\r\n" * 99 + b"\r\n",
    b"HTTP/1.1 200 OK\r\n" + b"A: b\r\n" * 100 + b"\r\n", b"HTTP/1.1 200 OK\r\n" + b"A: b\r\n" * 101 + b"\r\n",
)  # fmt: skip
CHUNKED = b"HTTP/1.1 500 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
CHUNKS = (
    b"5\r\nhello\r\n0\r\n\r\n", b"5;x=y\r\nhello\r\n0\r\nMore: x\r\n\r\n", b"3\r\nhel\r\n2\r\nlo\r\n0\r\n", b"A\r\n0123456789\r\n00\r\n\r\n", b"5\r\nhello", b"5\r\nhel", b"5\r\nhello\r", b"5\r\nhello\r\n",
    b"", b"x\r\n", b"\r\n\r\n", b"5\r\nhelloXX0\r\n\r\n", b"5\r\nhello\r\nx\r\n", b"5" * 70_000, b"fffffffffffffffff\r\nx",
    b"5\nhello\r\n0\n\n",
)  # fmt: skip
# Only the newer releases of each Python refuse these, so no answer to them is recorded.
STRICT = (
    *(f"HTTP/1.1 500 OK\r\nContent-Length: {length}\r\n\r\n0123456789abc".encode() for length in ("+3", "1_0", "3, 3", "3,4", "3\r\nContent-Length: 4", "3\r\nContent-Length: 3")),
    *(CHUNKED + size + b"\r\n0123456789abcdef\r\n0\r\n\r\n" for size in (b" 10 ", b"-1", b"0x10", b"+10", b"1_0")),
)  # fmt: skip
WIRE = (*BROKEN, *(CHUNKED + chunks for chunks in CHUNKS), CHUNKED.replace(b"chunked", b"Chunked") + CHUNKS[0], CHUNKED.replace(b"chunked", b"gzip, chunked") + CHUNKS[0], CHUNKED.replace(b"\r\n\r\n", b"\r\nContent-Length: 2\r\n\r\n") + CHUNKS[0])  # fmt: skip
MESSAGES = (
    b"", b"plain words", b" \xff\xc3\xa9\n", b"x" * 300, json.dumps({"Message": "x" * 70_000}).encode(), json.dumps({"Message": "x" * 65_000}).encode(), b'{"Message": null}', b'{"Message": [1, 2.50, {"a": true}]}', b'{"Message": ""}',
    b'{"Message": "a", "Message": "b"}', b"[1]", b'"x"', b"5", b"null", b"{}", '{"Message": "é"}'.encode("utf-16"), b'{"Message": NaN}', b"\xa0x\xa0", b"\x1f x \x85",
)  # fmt: skip
ADDS = (
    b"", b"\n", b"{}", b"[1]", b"5", b"null", b"x", b'{"Name":"bundle","Hash":"a"} ', b'{"Name":"bundle","Hash":"a"}\n\n', b'{"Name":"bundle","Hash":"a"}{}', b'{"Name":"bundle","Hash":5}', b'{"Name":"bundle"}', b'{"Name":"bundle","Hash":""}', ADDED * 2,
    ADDED[:42], b'{"Type":"error"}', b'{"Name":"bundle","Hash":"a"}\n{"Message":"disk full","Type":"error"}\n[]', b'{"Message":{"a":1.50},"Type":"error"}', b'{"Name":"bundle","Hash":"a","x":"' + b"y" * 65_536 + b'"}', ADDED.replace(b"cid", "é &=/".encode()),
    b'{"Name":"bundle","Hash":"a","Name":"x"}', b'\xef\xbb\xbf{"Name":"bundle","Hash":"a"}', ADDED.replace(b"\n", b"\r\n"), ADDED.replace(b"\n", b"\r"),
)  # fmt: skip
CID: tuple[str, None] = ("cid", None)
NAMES = (
    "../out", "/etc/x", "cid/../../x", "cid//x", "cid/.x", "cid\\x", "cid/c:x", "cid/x\n", "cid/é", ".", "/", "", "cid/1/2/3/4/5", "cid/1/2/3/4", "x" * 5_000, "cid/" + "x" * 120, "cid/" + "x" * 400, "cid/x/", "cid/x//", "other/x", "x", "cid/a b", "cid/x\0y",
)  # fmt: skip
KINDS = (tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.CHRTYPE, tarfile.FIFOTYPE, tarfile.GNUTYPE_SPARSE, tarfile.XGLTYPE, tarfile.GNUTYPE_LONGNAME, tarfile.XHDTYPE, tarfile.AREGTYPE, tarfile.CONTTYPE)  # fmt: skip
HEADERS: tuple[dict[str, str], ...] = (
    {"GNU.sparse.map": "5,1", "GNU.sparse.size": "6"}, {"size": "9"}, {"mtime": "1" * 600}, {"mtime": "1" * 480}, {"atime": "x", "ctime": ""}, {"path": "cid/other"}, {"path": ""}, {"path": "a\rb"}, {"path": "a\nb"}, {"path": "9 path=x\n9 path=y"},
    {"path": "é"}, {"atime": "\n"}, {"xtime": "1"}, {"path": "a\x0bb"}, {"path": "a\u2028b"}, {"path": "a\x1cb"}, {"path": "a\u0085b"},
)  # fmt: skip
PLAIN = _tar([CID, ("cid/x", b"1234"), ("cid/y", b""), ("cid/z", None), ("cid/z/a", b"5" * 1_024)])


def _tars() -> Iterator[bytes]:
    yield from (_tar([CID, (name, b"x")]) for name in NAMES)
    yield from (_tar([CID, (name, None)]) for name in ("cid/a/b", "cid", "cid/a/", "x"))
    yield from (_tar([CID, ("cid/x", b"")], kind=kind) for kind in KINDS)
    yield from (_tar([("cid/x", b"")], kind=kind)[1_024:] for kind in KINDS)
    yield from (_tar([("x", b"x")], headers=headers) for headers in HEADERS)
    yield from (_tar([CID, *entries]) for entries in ([("cid/x", b"1"), ("cid/x", b"2")], [("cid", b"")], [("cid", None)], [("cid/x", b""), ("cid/x/y", b"")]))
    yield from (PLAIN[:size] for size in (0, 1, 511, 512, 1_024, 1_536, 3_072, 3_073, 3_584, 4_608, len(PLAIN) - 1_024, len(PLAIN) - 513, len(PLAIN) - 512, len(PLAIN) - 1))
    yield _tar([CID], form=tarfile.GNU_FORMAT)
    yield _tar([CID], form=tarfile.USTAR_FORMAT)
    yield PLAIN.replace(b"cid/\0", b"cid\0\0")
    yield from (_with_size(size) for size in (b"77777777777\0", b"00000000000\0", b"00000000004 ", b"0000000004\0 ", b"00000000008\0", b" 0000000004\0", b"\x80" + b"\0" * 10 + b"\4", b"00000000004x"))
    yield b"\1" * 1_024


def _with_size(size: bytes) -> bytes:
    """The archive whose first file says that it has this size. A node's header has a sum too, which nobody checks."""
    at = PLAIN.index(b"cid/x\0") + 124
    return PLAIN[:at] + size + PLAIN[at + 12 :]


def _receipts() -> Iterator[bytes]:
    yield from (b"", b"[]", b"5", b"\xff", b"{}", b'{"a":1,"a":2}', b"\xef\xbb\xbf{}", json.dumps(RECEIPT).encode("utf-16"), json.dumps(RECEIPT).encode() + b"x")
    for name, value in RECEIPT.items():
        yield from (json.dumps({**RECEIPT, name: bad}).encode() for bad in (None, 5, [], 1.5, {}, "", "é"))
        yield json.dumps({key: kept for key, kept in RECEIPT.items() if key != name}).encode()
        yield json.dumps({**RECEIPT, name: value})[:-1].encode() + f',"{name}":{json.dumps(value)}}}'.encode()
    yield from (json.dumps({**RECEIPT, **more}).encode() for more in ({"extra": 1}, {"bundle_root": "sha256:x"}, {"retrieval": {"x": 1.5}}, {"retrieval": {"x": [2**70]}}, {"content_id": "a b&c=é/\n?"}))


# No good address in brackets: what a computer says about one that nobody answers at depends on whether it has IPv6.
# `rust/popperpad/tests/network.rs` tries one.
APIS = (
    "", "HOST", "127.0.0.1:5001", "ftp://HOST", "http://", "http:///", "http://h:port", "http://h:65536", "http://h:-1", "http://HOST/api", "http://HOST/", "HTTP://HOST", "http://HOST?x=1", "http://HOST?", "http://HOST#x", "http://HOST#", "http://user@HOST",
    "http://@HOST", "http://:p@HOST", "http://user:p@HOST", "http://127.0.0.1:1", "http://[::1", "http://[x]", "http://[127.0.0.1]:1", " http://HOST", "http://a b:1", "http://a\x7fb:1", "http://HOST:", "http://127.0.0.1:٣", "http:HOST", "http://HOST;x", "http://localhost:1",
)  # fmt: skip


def cases() -> Iterator[list[Any]]:
    for story in _stories():
        yield ["ipfs.run", story]


def _stories() -> Iterator[list[Any]]:
    here, trusted = _written(SMALL), [option for signer in (ALICE, BOB) for option in ("--trust-key", _hex_key(signer))]
    receipt = _receipt()
    yield [
        *here, _publish(_answer(ADDED), PINNED), _publish(), ["remove", "new.json"], _publish(_answer(ADDED), PINNED, at="b", api="http://HOST/"), _publish(_answer(ADDED), receipt="PAD/none/r.json"),
        _publish(_answer(ADDED), PINNED, receipt="PAD/in/r.json"), ["remove", "in/r.json"], _publish(_answer(ADDED), folder="PAD/none", receipt="PAD/a.json"), _publish(_answer(ADDED), folder="PAD/new.json", receipt="PAD/a.json"),
        ["link", "alias.json", "nowhere.json"], _publish(_answer(ADDED), PINNED, receipt="PAD/alias.json"), ["write", "in/more", ""], _publish(_answer(ADDED), receipt="PAD/a.json"), _publish(receipt="PAD"), _ask(), _ask("publish"), _ask("publish", "PAD/in"),
    ]  # fmt: skip
    yield [*here, *(_publish(_answer(ADDED), answer, receipt="PAD/a.json") for answer in (NOT_FOUND, _answer(b"no room", 500), b""))]
    yield [*_written(SIGNED), _publish(_answer(ADDED.replace(b"cid", b"bafy")), PINNED), ["replace", "in/manifest.json", "then", "later"], _publish(_answer(ADDED), PINNED, receipt="PAD/a.json")]
    yield [*here, *(_publish(_answer(adds), PINNED, receipt=f"PAD/{at}.json") for at, adds in enumerate(ADDS))]
    yield [*here, *(_publish(wire, receipt=f"PAD/{at}.json") for at, wire in enumerate(WIRE)), *(_publish(_answer(ADDED), wire, receipt=f"PAD/{at}.b") for at, wire in enumerate(WIRE))]
    yield [*here, *(_publish(_answer(message, 500)) for message in MESSAGES), *(_publish(_answer(ADDED), _answer(message, 302)) for message in MESSAGES)]
    yield [*_written({**SMALL, "indexes/refs.json": b"x" * 10}), _publish(_answer(ADDED))]
    yield [
        receipt, _verify(PINNED, SENT), _verify(NOT_PINNED, SENT), _verify(NOT_FOUND, SENT), _verify(PINNED, NOT_FOUND), _verify(PINNED), _verify(), _import(SENT), _import(SENT), ["records"], _import(NOT_FOUND, at="b"), _import(at="c"), ["doctor", True],
        _import(SENT, trust=()), _import(SENT, trust=("--root", "x")), _import(SENT, trust=("--root", SIGNED_ROOT)), _import(SENT, trust=("--trust-key", "x")), _import(SENT, trust=("--trust-key", _hex_key(ALICE)), at="d"),
        ["remove", "r.json"], _verify(PINNED, SENT), _import(SENT), _import(SENT, trust=()),
    ]  # fmt: skip
    signed = _answer(_folder(SIGNED))
    yield [_receipt(bundle_root=SIGNED_ROOT), _verify(PINNED, signed), _verify(PINNED, SENT), _import(SENT, trust=(*trusted,)), _import(signed, trust=(*trusted[:2],)), _import(signed, trust=(*trusted,)), _import(signed, trust=("--root", SIGNED_ROOT, *trusted), at="b")]
    changes: tuple[Files, ...] = ({"more": b""}, {"objects/x": b"1"}, {"manifest.json": SMALL["manifest.json"] + b" "}, {bundle.ONE: b"{}"}, {bundle.ONE: SMALL[bundle.ONE] + b" "}, {"manifest.json": b"{}"}, {"indexes/refs.json": b"{}"})
    yield [receipt, *(ask(*pinned, _answer(_folder({**SMALL, **change}))) for change in changes for ask, pinned in ((_verify, (PINNED,)), (_import, ()))), *(_verify(PINNED, _answer(_folder({name: data for name, data in SMALL.items() if name != lost}))) for lost in SMALL)]
    for archive in _tars():
        yield [receipt, _import(_answer(archive))]
    yield [receipt, *(_verify(PINNED, _answer(archive)) for archive in (PLAIN, PLAIN[:512], _tar([CID, ("cid/a/b", None)]), b"\1" * 512))]
    yield [receipt, _import(_answer(_tar([CID, ("other", None)]))), _import(_answer(_tar([("x", b"")]))), _import(_answer(_tar([])))]
    for wire in WIRE:
        yield [receipt, _verify(wire), _verify(PINNED, wire), _import(wire)]
    for message in MESSAGES:
        yield [receipt, _verify(_answer(message, 500)), _verify(PINNED, _answer(message, 404))]
    for data in _receipts():
        yield [_raw_receipt(data), _verify(PINNED), _import()]
    yield [receipt, *here, *(step for api in APIS for step in (_verify(PINNED, api=api), _publish(api=api)))]
    yield [receipt, *here, *(_ask("verify", "PAD/r.json", "--timeout", time, answers=(PINNED,)) for time in ("0", "1", "604800", "604801", "-1", "9" * 400, "x", "1.5", " 7 "))]


def random_call(rng: random.Random) -> list[Any]:
    def damaged(data: bytes) -> bytes:
        for _ in range(rng.choice((0, 1, 1, 2))):
            at = rng.randrange(len(data) + 1)
            data = rng.choice((data[:at], data[:at] + bytes([rng.randrange(256)]) + data[at + 1 :], data[:at] + data[at + rng.randrange(40) :], data[:at] + rng.choice((b"\r\n", b"\0", b"0", b" ", b":")) + data[at:]))
        return data

    folder = rng.choice((_folder(SMALL), _folder(SIGNED), PLAIN, _tar([(rng.choice(NAMES[:14]), rng.choice((None, b"x"))) for _ in range(rng.randrange(4))])))
    sent = _answer(damaged(folder)) if rng.random() < 0.7 else damaged(_answer(folder))
    answer = rng.choice((PINNED, NOT_PINNED, _answer(rng.choice(MESSAGES), rng.choice((200, 404, 500))), CHUNKED + rng.choice(CHUNKS), rng.choice((*BROKEN, *STRICT))))
    if rng.random() < 0.5:
        body = rng.choice((ADDED, ADDED, rng.choice(ADDS)))
        cut = sorted(rng.randrange(len(body) + 1) for _ in range(2))
        chunks = b"".join(b"%x\r\n%s\r\n" % (len(part), part) for part in (body[: cut[0]], body[cut[0] : cut[1]], body[cut[1] :]) if part) + b"0\r\n\r\n"
        added = rng.choice((_answer(body), CHUNKED.replace(b"500", b"200") + chunks, b"HTTP/1.0 200 OK\r\n\r\n" + body))
    else:
        added = _answer(ADDED)
    receipt = _receipt(bundle_root=rng.choice((ROOT, SIGNED_ROOT, ref_of(DOMAIN))), content_id=rng.choice(("cid", "é", "a/b?c")))
    steps = [
        _verify(damaged(answer), sent), _verify(PINNED, sent), _import(sent), _import(sent, trust=("--trust-key", _hex_key(ALICE), "--trust-key", _hex_key(BOB))),
        _publish(damaged(added), damaged(answer)), _publish(added, answer, receipt="PAD/b.json"),
    ]  # fmt: skip
    return ["ipfs.run", [receipt, *_written(rng.choice((SMALL, SIGNED))), *rng.sample(steps, k=3)]]
