"""Materialize and recheck complete science bundles. The cache cannot grant work."""
from __future__ import annotations

import datetime as dt
from dataclasses import dataclass
from pathlib import Path

from ..adapters.bundle import Bundle as Publication
from ..adapters.bundle import _read_regular_bundle_file, export_bundle, load_bundle_dir
from ..cas import _atomic_write_bytes
from ..core.codec import canonical_hash, canonical_json_bytes, sha256_bytes
from ..core.peer_codec import decode, reference
from ..core.peer_exchange import Deal
from ..core.peer_reader import MAX_RECORD, Citation, check_bundle, envelope
from ..core.rank import _keys
from .identity import create

PARTS = ("manifest", "science", "answer")


@dataclass(frozen=True, slots=True)
class Bundle:
    manifest: bytes
    science: bytes
    answer: bytes
    citation: Citation

    @classmethod
    def checked(cls, root: str, parts: dict) -> Bundle:
        _keys(parts, set(PARTS), "bundle")
        raw = tuple(canonical_json_bytes(parts[name]) for name in PARTS)
        citation = check_bundle(*raw, expected=root)
        return cls(*raw, citation)

    @classmethod
    def from_order(cls, deal: Deal) -> Bundle:
        if deal.phase != "complete" or deal.answer is None:
            raise ValueError("missing completion")
        order = deal.terms.order
        stamp = dt.datetime.fromtimestamp(order.issued, dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        result = decode(deal.answer)
        manifest = envelope(deal.terms.problem.claim, sha256_bytes(deal.answer), order.binding[7:], stamp)
        return cls.checked(canonical_hash("bundle-manifest/v1", manifest),
                           {"manifest": manifest, "science": order.body()["record"], "answer": result})

    def parts(self) -> dict:
        return {name: decode(getattr(self, name)) for name in PARTS}

    def mirror(self, home: Path) -> None:
        checked = Bundle.checked(self.citation.bundle, self.parts())
        path = _cache(home, checked.citation.bundle)
        _atomic_write_bytes(path, canonical_json_bytes(checked.parts()))

    def export(self, directory: Path) -> None:
        """Use the original native check-dir format including its separate options."""
        checked = Bundle.checked(self.citation.bundle, self.parts())
        doc = decode(checked.manifest)
        claim, result = checked.citation.claim, checked.citation.result
        directory.mkdir(mode=0o700, parents=True, exist_ok=False)
        manifest = export_bundle(
            Publication(doc["bundle_id"], (claim,), (result,), (claim,)), directory / "bundle",
            objects={claim: checked.science}, blobs={result: checked.answer}, created_at=doc["created_at"],
        )
        if canonical_json_bytes(manifest.as_dict()) != checked.manifest:
            raise ValueError("export modified the checked publication")
        create(directory / "options.json", checked.options())

    def options(self) -> bytes:
        return canonical_json_bytes({"offers": {self.citation.claim: [decode(self.answer)]}})

    @classmethod
    def read(cls, directory: Path, root: str) -> Bundle:
        reference(root)
        loaded = load_bundle_dir(directory / "bundle", max_manifest_bytes=MAX_RECORD,
                                 max_total_payload_bytes=2 * MAX_RECORD)
        if len(loaded.objects) != 1 or len(loaded.blobs) != 1:
            raise ValueError("expected one claim and one answer")
        raw = (canonical_json_bytes(loaded.manifest.as_dict()), next(iter(loaded.objects.values())),
               next(iter(loaded.blobs.values())))
        checked = cls(*raw, check_bundle(*raw, expected=root))
        base = directory.resolve(strict=True)
        options = _read_regular_bundle_file(base, base / "options.json", max_bytes=2 * MAX_RECORD)
        if options != checked.options():
            raise ValueError("replay options differ from the checked answer")
        return checked


def _cache(home: Path, root: str) -> Path:
    name = reference(root)[7:]
    return home / "mirrors" / name[:2] / name[2:]


def cached(home: Path, root: str) -> Bundle:
    with _cache(home, root).open("rb") as f:
        return Bundle.checked(root, decode(f.read(16385), limit=16384))
