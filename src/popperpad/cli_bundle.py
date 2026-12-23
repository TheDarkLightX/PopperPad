"""The ``popperpad bundle`` and ``popperpad adapter`` commands."""
from __future__ import annotations

import argparse
import json
import shutil
import sys
from dataclasses import replace
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING, Any

from .keys import SigningKey
from .log import utc_now_iso
from .market_book import Market
from .pad import PopperPad
from .refs import ValidationError, is_ref, require

if TYPE_CHECKING:
    from .adapters import TrustPolicy, VerificationReport


def configure_bundle(p: argparse.ArgumentParser) -> None:
    sub = p.add_subparsers(dest="bundle_cmd", required=True)
    export = _command(sub, "export", "Write objects, and what is needed to check them, to a directory")
    export.add_argument("refs", nargs="*", help="Object refs to export with everything they refer to")
    export.add_argument("--all", action="store_true", help="Export the whole pad")
    export.add_argument("--out", required=True, help="Directory to create")
    export.add_argument("--key", default=None, help="Sign with this Ed25519 private key (PEM)")
    export.add_argument("--id", default="popperpad-export", help="A name for the bundle")
    export.add_argument("--previous", action="append", default=[], help="Root of an earlier bundle this one follows")
    _command(sub, "verify", "Check every hash in a bundle").add_argument("dir", help="Bundle directory")
    importing = _command(sub, "import", "Add a bundle's contents to this pad")
    importing.add_argument("dir", help="Bundle directory")
    _add_trust(importing)


def configure_adapter(p: argparse.ArgumentParser) -> None:
    kinds = p.add_subparsers(dest="adapter", required=True)
    ipfs = kinds.add_parser("ipfs", help="Share bundles through an IPFS node")
    sub = ipfs.add_subparsers(dest="ipfs_cmd", required=True)
    publish = _command(sub, "publish", "Add and pin a bundle, and write a receipt that says where it is")
    publish.add_argument("dir", help="Bundle directory")
    publish.add_argument("--receipt", required=True, help="File to create")
    verify = _command(sub, "verify", "Check that the node has a bundle pinned and returns it unchanged")
    importing = _command(sub, "import", "Fetch a bundle and add its contents to this pad")
    _add_trust(importing)
    for parser in (verify, importing):
        parser.add_argument("receipt", help="Receipt written by publish")
    for parser in (publish, verify, importing):
        parser.add_argument("--api", default="http://127.0.0.1:5001", help="The node's RPC address")
        parser.add_argument(
            "--timeout", type=int, default=600, help="Seconds each request to the node may take (default: 600)"
        )


def _command(sub: Any, name: str, help_: str) -> argparse.ArgumentParser:
    parser = sub.add_parser(name, help=help_, description=help_)
    parser.add_argument("--pad", default=argparse.SUPPRESS, help="Pad directory (default: popperpad_data)")
    assert isinstance(parser, argparse.ArgumentParser)
    return parser


def _add_trust(p: argparse.ArgumentParser) -> None:
    p.add_argument("--root", default=None, help="The bundle root you expect, learned from someone you trust")
    p.add_argument(
        "--trust-key", action="append", default=[], metavar="HEX",
        help="Public key of a signer you trust; repeatable. Every signature on the bundle must be from one of them",
    )


def run_bundle(pad: PopperPad, ns: argparse.Namespace) -> int:
    run = {"export": _export, "verify": _verify, "import": _import}[ns.bundle_cmd]
    return _finish(run, pad, ns)


def run_adapter(pad: PopperPad, ns: argparse.Namespace) -> int:
    run = {"publish": _ipfs_publish, "verify": _ipfs_verify, "import": _ipfs_import}[ns.ipfs_cmd]
    return _finish(run, pad, ns)


def _finish(run: Any, pad: PopperPad, ns: argparse.Namespace) -> int:
    try:
        result = run(pad, ns)
    except (ValueError, OSError, RuntimeError) as exc:
        result = {"ok": False, "error": str(exc)}
    sys.stdout.write(json.dumps(result, sort_keys=True, indent=2) + "\n")
    return 0 if result["ok"] else 1


def _export(pad: PopperPad, ns: argparse.Namespace) -> dict[str, Any]:
    from .adapters import (
        bundle_root, export_bundle, gather_from_pad, related_refs, sign_bundle, verify_bundle, whole_pad,
    )

    require(bool(ns.refs) != ns.all, "name the objects to export, or use --all")
    out = Path(ns.out)
    require(not out.exists(), f"{out} already exists")
    require(pad.log.path.exists(), f"there is no pad at {pad.root}")
    chosen = whole_pad(pad) if ns.all else related_refs(pad, ns.refs)
    bundle, objects, blob_bytes = gather_from_pad(
        pad, object_refs=chosen.object_refs, blob_refs=chosen.blob_refs, entry_refs=ns.refs or chosen.object_refs,
        bundle_id=ns.id, previous_bundle_refs=ns.previous,
    )
    created_at = utc_now_iso()
    if ns.key is not None:
        bundle = sign_bundle(bundle, SigningKey.load(Path(ns.key)), created_at=created_at)
    out.parent.mkdir(parents=True, exist_ok=True)
    # The directory gets its name once it is complete, so one that has the name is.
    with TemporaryDirectory(prefix=f".{out.name}.", dir=out.parent) as folder:
        built = Path(folder) / "bundle"
        manifest = export_bundle(bundle, built, objects=objects, blobs=blob_bytes, created_at=created_at)
        checked = verify_bundle(built)
        require(checked.ok, "; ".join(check.detail for check in checked.checks if check.status == "fail"))
        built.rename(out)
    return {
        "ok": True,
        "bundle_root": bundle_root(manifest),
        "dir": str(out.resolve()),
        "objects": len(chosen.object_refs),
        "blobs": len(chosen.blob_refs),
        "signed": ns.key is not None,
        "events_left_out": list(chosen.events_left_out),
        "evidence_left_out": list(chosen.evidence_left_out),
    }


def _verify(_pad: PopperPad, ns: argparse.Namespace) -> dict[str, Any]:
    from .adapters import verify_bundle

    return _report(verify_bundle(Path(ns.dir)))


def _import(pad: PopperPad, ns: argparse.Namespace) -> dict[str, Any]:
    return _import_directory(pad, Path(ns.dir), _trust(ns))


def _ipfs_publish(_pad: PopperPad, ns: argparse.Namespace) -> dict[str, Any]:
    from .adapters import IpfsStorageAdapter, prepare_directory

    receipt_path = Path(ns.receipt)
    require(not receipt_path.exists(), f"{receipt_path} already exists")
    directory = Path(ns.dir)
    prepared = prepare_directory(directory)
    receipt_path.touch(exist_ok=False)  # What is published cannot be taken back, so find out first.
    try:
        receipt = IpfsStorageAdapter().publish(prepared, directory, config=_node(ns))
    except BaseException:
        receipt_path.unlink()
        raise
    written = json.dumps(receipt.as_dict(), sort_keys=True, indent=2) + "\n"
    try:
        receipt_path.write_text(written, encoding="utf-8")
    except OSError as exc:
        raise RuntimeError(f"the bundle is published, but its receipt could not be written ({exc}): {written}") from exc
    return {"ok": True, "receipt": str(receipt_path.resolve()), "cid": receipt.content_id, "bundle_root": receipt.bundle_root}


def _ipfs_verify(_pad: PopperPad, ns: argparse.Namespace) -> dict[str, Any]:
    from .adapters import IpfsStorageAdapter

    return _report(IpfsStorageAdapter().verify(_receipt(ns), config=_node(ns)))


def _ipfs_import(pad: PopperPad, ns: argparse.Namespace) -> dict[str, Any]:
    from .adapters import IpfsStorageAdapter

    policy = _trust(ns)
    receipt = _receipt(ns)
    require(ns.root in (None, receipt.bundle_root), "the receipt is for another bundle than --root")
    policy = replace(policy, require_bundle_root_match=True, expected_bundle_root=receipt.bundle_root)
    directory = IpfsStorageAdapter().retrieve(receipt, config=_node(ns))
    try:
        return _import_directory(pad, directory, policy)
    finally:
        shutil.rmtree(directory.parent, ignore_errors=True)


def _node(ns: argparse.Namespace) -> dict[str, Any]:
    return {"api": ns.api, "timeout": ns.timeout}


def _receipt(ns: argparse.Namespace) -> Any:
    from .adapters import StorageReceipt

    raw = Path(ns.receipt).read_bytes()
    try:
        return StorageReceipt.from_dict(json.loads(raw))
    except (TypeError, ValueError, RecursionError) as exc:
        raise ValidationError(f"{ns.receipt} is not a storage receipt: {exc}") from exc


def _trust(ns: argparse.Namespace) -> TrustPolicy:
    """Something from outside the bundle has to vouch for it: its root, or a key that signed it."""

    from .adapters import SignatureAlgorithm, TrustedSigner, TrustPolicy, bundle_signer_ref

    require(ns.root is not None or bool(ns.trust_key), "say what you trust: --root, --trust-key, or both")
    require(ns.root is None or is_ref(ns.root), "--root must be sha256:<64 lowercase hex digits>")
    signers = []
    for text in sorted(set(ns.trust_key)):
        require(len(text) == 64 and not text.strip("0123456789abcdef"), "--trust-key must be 64 lowercase hex digits")
        public_key = bytes.fromhex(text)
        key_id = bundle_signer_ref(algorithm=SignatureAlgorithm.ED25519, public_key=public_key)
        signers.append(TrustedSigner(key_id, SignatureAlgorithm.ED25519, public_key))
    return TrustPolicy(
        require_signatures=bool(signers),
        require_bundle_root_match=ns.root is not None,
        expected_bundle_root=ns.root,
        trusted_signers=tuple(sorted(signers, key=lambda signer: signer.key_id)),
    )


def _import_directory(pad: PopperPad, directory: Path, policy: TrustPolicy) -> dict[str, Any]:
    from .adapters import import_bundle

    imported = import_bundle(directory, pad, policy)
    try:
        market = Market(pad).recorded()
        uncounted = [ref for ref in imported.imported_object_refs if not market.counts(ref)]
    except ValidationError as exc:  # The import is done, so an older fault in the pad must not hide that.
        uncounted = [str(exc)]
    return {
        "ok": imported.status == "imported",
        "status": imported.status,
        "bundle_root": imported.bundle_root,
        "objects": len(imported.imported_object_refs),
        "blobs": len(imported.imported_blob_refs),
        "events_that_do_not_count": uncounted,
        "checks": _checks(imported.checks),
    }


def _report(report: VerificationReport) -> dict[str, Any]:
    return {"ok": report.ok, "bundle_root": report.target_ref, "checks": _checks(report.checks)}


def _checks(checks: Any) -> list[dict[str, str]]:
    return [{"name": check.name, "status": check.status, "detail": check.detail} for check in checks]
