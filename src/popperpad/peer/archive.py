"""Explicit, atomic archival in the existing Pad. Mathematical results confer no graph authority."""
from __future__ import annotations

from dataclasses import asdict
from pathlib import Path

from ..core.codec import canonical_json_bytes, sha256_bytes
from ..core.peer_codec import decode, reference
from ..pad import PopperPad
from ..schemas import SCHEMA_ARTIFACT_V1
from .content import Bundle

MEDIA = "application/vnd.popperpad.peer-result+json"
POLICY = "popperpad-import-policy/v2/peer-artifact/1"


def _artifact(checked: Bundle, raw: bytes) -> dict:
    return {"schema": SCHEMA_ARTIFACT_V1, "kind": "peer-result", "name": checked.citation.bundle,
            "media_type": MEDIA, "blob_ref": sha256_bytes(raw), "citation": asdict(checked.citation)}


def archive(bundle: Bundle, directory: Path) -> str:
    checked = Bundle.checked(bundle.citation.bundle, bundle.parts())
    raw = canonical_json_bytes(checked.parts())
    pad = PopperPad(root=directory)
    pad.init()
    committed = pad.commit_values(objects=(_artifact(checked, raw),), blobs=((raw, MEDIA),),
                                  evidence_root=checked.citation.bundle, policy_version=POLICY)
    return committed.object_refs[0]


def reopen(directory: Path, artifact: str) -> Bundle:
    reference(artifact)
    pad = PopperPad(root=directory)
    pad.log.verify()
    if not any(row.get("op") == "add_object" and row.get("obj_ref") == artifact
               and row.get("authority_scope") == "import_quarantined" for row in pad.log.iter_records()):
        raise ValueError("missing archived peer result")
    doc = decode(pad.cas.get_bytes(artifact), limit=4096)
    raw = pad.cas.get_bytes(reference(doc["blob_ref"]))
    checked = Bundle.checked(doc["name"], decode(raw, limit=16384))
    if canonical_json_bytes(_artifact(checked, raw)) != canonical_json_bytes(doc):
        raise ValueError("archive citation mismatch")
    return checked
