"""Bundles: what an export writes, what a check finds in a folder that anybody can have made, and what an import adds.

The steps are those of ``modules.cli``.
"""

from __future__ import annotations

import json
import random
import tempfile
from collections.abc import Iterator
from pathlib import Path
from typing import Any

from modules import cli
from modules.cli import FULL, OFFER, OPEN, SIGNERS, _dispute, _judge, _submit
from modules.market_book import START
from modules.market_events import ALICE, BOB, KEYS
from modules.pad import BASE, CONTEXT, DOMAIN, FLOATS, HYPOTHESES, OBJECTS, C, E, H, K, R, _commit, file_of, ref_of
from popperpad.adapters import Bundle, bundle_root, export_bundle, sign_bundle
from popperpad.adapters.flow import SignatureAlgorithm, bundle_signature_message, bundle_signer_ref
from popperpad.canonical import canonical_hash, canonical_json_bytes, sha256_bytes
from popperpad.keys import SigningKey

CALLS = {"run": cli.run}
LOST = ref_of("lost")
BLOB = b"blob\0"


def _do(*arguments: str, pad: str = "pad") -> list[Any]:
    return ["command", ["--pad", f"PAD/{pad}", "bundle", *arguments], ""]


def _export(*arguments: str, out: str = "PAD/out", pad: str = "pad") -> list[Any]:
    return _do("export", *arguments, "--out", out, pad=pad)


def _hex_key(signer: int) -> str:
    return SigningKey(KEYS[signer]).public_bytes.hex()


Files = dict[str, bytes]


def _files(objects: list[Any], blobs: list[bytes], signers: tuple[int, ...] = (), **fields: Any) -> tuple[str, Files]:
    """The files of a bundle, and its root."""
    payloads = {ref_of(value): canonical_json_bytes(value) for value in objects}
    others = {sha256_bytes(blob): blob for blob in blobs}
    names = tuple(sorted(payloads))
    bundle = Bundle(bundle_id="b", object_refs=names, blob_refs=tuple(sorted(others)), entry_refs=names[:1], **fields)
    for signer in signers:
        bundle = sign_bundle(bundle, SigningKey(KEYS[signer]), created_at="then")
    with tempfile.TemporaryDirectory() as folder:
        manifest = export_bundle(bundle, Path(folder), objects=payloads, blobs=others, created_at="then")
        return bundle_root(manifest), {str(path.relative_to(folder)): path.read_bytes() for path in sorted(Path(folder).rglob("*")) if path.is_file()}


def _written(files: Files, folder: str = "in") -> list[list[Any]]:
    return [["write", f"{folder}/{name}", data.hex()] for name, data in files.items()]


ROOT, SMALL = _files([DOMAIN, CONTEXT], [BLOB])
MANIFEST = json.loads(SMALL["manifest.json"])
SIGNED_ROOT, SIGNED = _files([DOMAIN], [], (ALICE, BOB))
SIGNATURES = json.loads(SIGNED["manifest.json"])["signatures"]
VERIFY, TRUST = _do("verify", "PAD/in"), ["--root", ROOT]


def _with_manifest(raw: bytes) -> Files:
    return {**SMALL, "manifest.json": raw}


def _changed(**fields: Any) -> Files:
    return _with_manifest(canonical_json_bytes({**MANIFEST, **fields}))


def _deep(levels: int) -> Any:
    value: Any = {}
    for _ in range(levels):
        value = {"a": value}
    return value


REFS = MANIFEST["object_refs"]
SIGNATURE = SIGNATURES[0]
# One change for every check of a manifest, in their order.
CHANGES: tuple[dict[str, Any], ...] = (
    {"more": 1}, {"schema": "x"}, {"schema": 1}, {"producer": []}, {"producer": None}, {"bundle_id": ""}, {"bundle_id": 1}, {"created_at": ""}, {"created_at": None},
    {"root_hash": "x"}, {"root_hash": LOST}, {"producer": {"a": [1, {"b": 1.5}]}}, {"producer": _deep(127)}, {"producer": _deep(128)}, {"producer": {}},
    *({name: value} for name in ("object_refs", "blob_refs", "entry_refs", "previous_bundle_refs") for value in (None, {}, "x", [1], ["x"], [LOST, LOST], [REFS[1], REFS[0]], [LOST], [])),
    {"blob_refs": sorted([*MANIFEST["blob_refs"], REFS[0]])}, {"signatures": None}, {"signatures": [1]}, {"signatures": [{}]},
    *({"signatures": [{**SIGNATURE, name: value}]} for name, value in (
        ("more", 1), ("algorithm", "x"), ("algorithm", 1), ("key_id", "x"), ("key_id", 1), ("signature_hex", 1), ("signature_hex", ""), ("signature_hex", "A" * 128), ("signature_hex", "g" * 128),
        ("signature_hex", "aa " * 42 + "aa"), ("signature_hex", " a" * 64), ("signature_hex", "é" * 128),
    )),
    {"signatures": SIGNATURES[::-1]}, {"signatures": [SIGNATURE, SIGNATURE]}, {"signatures": SIGNATURES}, {"storage_hints": {}}, {"storage_hints": [1]}, {"storage_hints": [{}, {"a": 1.5}]},
    {"storage_hints": [1.5]}, {"anchor_hints": "x"}, {"anchor_hints": [[]]}, {"anchor_hints": [{"a": 1}]}, {"object_refs": [], "entry_refs": [LOST]}, {"entry_refs": [], "blob_refs": [REFS[0]]},
)  # fmt: skip
RAW = SMALL["manifest.json"]
RAWS = (
    b"", b"{", b"\xff", b"[]", b"1", b"{}", b"{}\n", RAW[:-1], RAW + b" ", b" " + RAW, RAW.replace(b'"', b'"\\u0061', 1), b'{"a":1,"a":2}', b'{"a":{"b":1,"b":2}}', b'{"a":1,"a":2', b'{"a":1,"a":2} x',
    b'{"a":{"b":1,"b":2},', b'\xef\xbb\xbf{"a":1,"a":1}', RAW.decode().encode("utf-16"), RAW.decode().encode("utf-16-le"), RAW.decode().encode("utf-32"), b'{"a":NaN}\n',
    json.dumps(MANIFEST).encode(), b"9" * 5_000, b"\0" * 5,
)  # fmt: skip
ONE, OTHER, THIRD = (name for name in SMALL if name.startswith(("objects/", "blobs/")))


def cases() -> Iterator[list[Any]]:
    for story in _stories():
        yield ["bundle.run", story]


def _stories() -> Iterator[list[Any]]:
    yield [
        _do(), _do("export"), _do("export", "--all"), _export("--all"), _export("--all", pad="none"), *FULL, ["put_blob", BLOB.hex(), "a/b"], ["put_object", FLOATS],
        _export(), _export("--all", H[0]), _export("--all"), _export("--all"), _do("verify", "PAD/out"), _export(H[0], out="PAD/out"), _export("--all", out="PAD/deep/er/out/"),
        _export("--all", "--id", "", out="PAD/a"), _export("--all", "--id", "é", "--previous", LOST, "--previous", LOST, "--previous", C, out="PAD/b"), _export("--all", "--previous", "x", out="PAD/c"),
        _export(H[0], out="PAD/pad/log.jsonl/x"), _export(H[0], out="PAD"), _export(H[0], out="PAD/pad/.."), _export(H[0], out="PAD/x/../y"),
        _export("--all", "--key", "PAD/none", out="PAD/d"), _do("verify", "PAD/none"), _do("verify", "PAD/pad"), _do("verify", "PAD/pad/log.jsonl"), _do("verify", "PAD/pad/log.jsonl/x"), _do("verify"),
    ]  # fmt: skip
    # What belongs to an object.
    yield [
        *FULL, *(["put_blob", canonical_json_bytes(text).hex(), "a/b"] for text in ("out", "err")),
        *(_export(ref, out=f"PAD/{at}") for at, ref in enumerate((*H, *R[:2], *E, *K, C, LOST, "x", sha256_bytes(BLOB), ref_of("out")))), _export(H[1], H[0], H[1], out="PAD/two"),
    ]  # fmt: skip
    dispute = [*START, *SIGNERS, OPEN, _submit(ALICE), _submit(BOB), _judge("verify", "s1", "--accept"), _judge("verify", "s2", "--reject"), _dispute(BOB, "s1"), _judge("resolve", "c1", "--uphold")]
    yield [
        *dispute, _export(OFFER), _export("--all", out="PAD/all"), _export(H[0], out="PAD/claim"), _do("import", "PAD/out", "--root", LOST, pad="b"),
        *(_do(what, f"PAD/{name}") for name in ("out", "all", "claim") for what in ("verify", "import")),
    ]  # fmt: skip
    for damage in (["remove", file_of(H[0])], ["write", file_of(R[0]), "7b7d"], ["remove", file_of(K[0])], ["add_bytes", "pad/log.jsonl", "7b"], ["write", file_of(K[1]), "ff"]):
        yield [*FULL, damage, _export("--all"), _export(H[0]), _export(H[2]), _do("import", "PAD/in", "--root", LOST), *_written(SMALL), _do("import", "PAD/in", *TRUST)]
    yield from _checks()
    yield from _imports()


def _checks() -> Iterator[list[Any]]:
    yield [*_written(SMALL), VERIFY, ["link", "alias", "in"], _do("verify", "PAD/alias"), _do("verify", "PAD/in/"), _do("verify", "PAD/in/../in"), ["link", "a", "b"], ["link", "b", "a"], _do("verify", "PAD/a")]
    for files in (*(_changed(**change) for change in CHANGES), *(_with_manifest(raw) for raw in RAWS), _with_manifest(canonical_json_bytes({name: value for name, value in MANIFEST.items() if name != "producer"}))):
        yield [*_written({"manifest.json": files["manifest.json"], **SMALL, **files}), VERIFY]
    yield [*_written(_with_manifest(b"")), ["add_padding", "in/manifest.json", 1_048_576], VERIFY, ["add_padding", "in/manifest.json", 1], VERIFY]
    for name in SMALL:
        yield [
            *_written(SMALL), ["add_bytes", f"in/{name}", "20"], VERIFY, ["remove", f"in/{name}"], VERIFY, ["link", f"in/{name}", "elsewhere"], VERIFY, ["write", "elsewhere", SMALL[name].hex()], VERIFY,
            ["remove", f"in/{name}"], ["make_folder", f"in/{name}"], VERIFY,
        ]  # fmt: skip
    for folder in ("in/objects", "in/blobs/sha256", ONE.rpartition("/")[0], "in/indexes"):
        yield [*_written(SMALL), ["remove", folder], VERIFY, ["write", folder, ""], VERIFY, ["remove", folder], ["link", folder, "elsewhere"], VERIFY]
    for name in ("in/more", "in/objects/more", "in/objects/sha256/00/x", "in/.hidden", "in/indexes/refs.json.tmp"):
        yield [*_written(SMALL), ["write", name, ""], VERIFY, ["remove", name], ["make_folder", name], VERIFY]
    yield [*_written(SMALL), ["link", "in/more", "in/objects"], VERIFY, _do("import", "PAD/in", *TRUST)]


def _resigned(signer: int, message: bytes | None = None) -> dict[str, Any]:
    """The small bundle with one signature, for the right text or another one."""
    key = SigningKey(KEYS[signer])
    unsigned = canonical_hash("bundle-manifest-unsigned/v1", {**MANIFEST, "signatures": []})
    signature = key.sign(bundle_signature_message(unsigned) if message is None else message)
    key_id = bundle_signer_ref(algorithm=SignatureAlgorithm.ED25519, public_key=key.public_bytes)
    return {"algorithm": "ed25519", "key_id": key_id, "signature_hex": signature.hex()}


def _imports() -> Iterator[list[Any]]:
    trusted = [option for signer in (ALICE, BOB) for option in ("--trust-key", _hex_key(signer))]
    import_ = lambda *more, **pad: _do("import", "PAD/in", *more, **pad)  # noqa: E731
    yield [
        *_written(SMALL), import_(), import_("--root", "x"), import_("--root", LOST), import_("--root", ROOT.upper()), import_("--trust-key", "x"), import_("--trust-key", _hex_key(ALICE).upper()),
        import_("--trust-key", "0" * 64), import_("--trust-key", _hex_key(ALICE)), import_(*TRUST, "--trust-key", _hex_key(ALICE)), import_("--root="), import_("--trust-key="), import_(*TRUST), import_(*TRUST), ["records"], ["verify"],
        import_("--root", LOST, "--trust-key", "x"), ["visitor", "00"], import_(*TRUST), import_(*TRUST, pad="in"), import_(*TRUST, pad="in/manifest.json"),
    ]  # fmt: skip
    yield [
        *_written(SIGNED), VERIFY, import_("--root", SIGNED_ROOT), import_(*trusted[:2]), import_("--root", LOST, *trusted), import_(*trusted, *trusted), import_("--root", SIGNED_ROOT, *trusted, pad="b"),
        import_(*trusted, "--trust-key", _hex_key(2), pad="c"), ["records"],
    ]  # fmt: skip
    for signature in (_resigned(ALICE), _resigned(ALICE, b"x"), {**_resigned(ALICE), "key_id": LOST}, {**_resigned(ALICE), "key_id": _resigned(BOB)["key_id"]}):
        files = _changed(signatures=[signature])
        root = canonical_hash("bundle-manifest/v1", json.loads(files["manifest.json"]))
        yield [*_written(files), import_(*trusted), import_("--root", root), import_("--root", root, *trusted, pad="b")]
    unread = {"schema": "popperpad/market/event/v1", "x": 1}
    for objects, blobs in (([FLOATS, *OBJECTS], []), ([{**DOMAIN, "more": 1}], []), ([{"schema": "x"}], []), ([{}], []), ([[1]], []), (["x"], []), ([unread], []), ([DOMAIN], [canonical_json_bytes(CONTEXT)])):
        root, files = _files(objects, blobs)
        yield [*_written(files), VERIFY, import_("--root", root), ["records"], _do("export", "--all", "--out", "PAD/again"), ["doctor", False]]
    dispute = [*START, *SIGNERS, OPEN, _submit(ALICE), _submit(BOB)]
    yield [*dispute, _export("--all"), *_written(SMALL, "small"), ["add_bytes", "pad/log.jsonl", "7b0a"], _do("import", "PAD/small", *TRUST), _do("import", "PAD/small", *TRUST, pad="b")]
    yield [*_written(SMALL), *FULL, ["write", file_of(OFFER), "7b"], import_(*TRUST), _commit(HYPOTHESES[0]), import_(*TRUST)]


def _random_manifest(rng: random.Random) -> list[Any]:
    changed = {name: value for _ in range(rng.choice((1, 1, 2, 3))) for name, value in rng.choice(CHANGES).items()}
    return ["write", "in/manifest.json", canonical_json_bytes({**MANIFEST, **changed}).hex()]


def _random_step(rng: random.Random, known: tuple[str, ...], is_damaged: bool) -> list[Any]:
    refs = (*H, *R[:2], *E[:2], *K[:3], C, OFFER, LOST)
    # Which of several refs is refused first differs from run to run in Python.
    roots = [rng.choice(refs)] if is_damaged else rng.choices(known, k=rng.randrange(1, 4))
    damage = ["remove", file_of(rng.choice(refs))] if is_damaged else VERIFY
    name = rng.choice((*SMALL, "more", "objects/x"))
    return rng.choice((
        _export(*roots, out=f"PAD/{rng.choice('abc')}"), _export("--all", out=f"PAD/{rng.choice('abc')}"), _do("verify", f"PAD/{rng.choice(('a', 'b', 'c', 'in'))}"),
        _do("import", "PAD/in", "--root", rng.choice((ROOT, ROOT, LOST)), pad=rng.choice(("pad", "other"))), _do("import", "PAD/in", "--trust-key", _hex_key(rng.randrange(3)), pad="other"), VERIFY,
        ["write", f"in/{name}", rng.choice(("", "7b7d", SMALL[ONE].hex()))], ["remove", f"in/{name}"], _submit(rng.choice((ALICE, BOB))), damage, _random_manifest(rng), _random_manifest(rng),
        ["put_object", rng.choice(BASE)], ["open"],
    ))  # fmt: skip


def random_call(rng: random.Random) -> list[Any]:
    start, known = rng.choice((([*START, *SIGNERS, OPEN], (OFFER,)), (FULL, (*H, *R[:2], *E, *K, C))))
    is_damaged = rng.random() < 0.5
    return ["bundle.run", [*start, *_written(SMALL), *(_random_step(rng, known, is_damaged) for _ in range(rng.randrange(3, 10)))]]
