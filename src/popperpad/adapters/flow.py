from __future__ import annotations

import json
from dataclasses import replace
from pathlib import Path
from typing import Any, Iterable, Iterator, Mapping, NamedTuple

from ..canonical import canonical_json_bytes, sha256_bytes
from ..core.imports import (
    SignatureAlgorithm,
    TrustPolicy,
    VerifiedImportProvenance,
    admit_bundle_import,
    bundle_signature_message,
    bundle_signer_ref,
)
from ..core.result import Reject
from ..core.values import FrozenDict, JsonValue, thaw_json
from ..keys import SigningKey
from ..log import utc_now_iso
from ..market_book import Market
from ..pad import PopperPad
from ..refs import require
from ..schemas import SCHEMA_EDGE_V1
from ..validate import validate_object
from .base import ImportReport, PreparedBundle, VerificationCheck, VerificationReport, report
from .bundle import (
    MAX_TOTAL_PAYLOAD_BYTES,
    Bundle,
    LoadedBundle,
    Manifest,
    build_manifest,
    bundle_content_root,
    bundle_root,
    bundle_signatures,
    load_bundle_dir,
    require_only_bundle_files,
    unsigned_bundle_root,
)
from .import_auth import authenticate_bundle_signatures
from .import_receipts import admit_trusted_truth


def gather_from_pad(
    pad: PopperPad,
    *,
    object_refs: Iterable[str],
    blob_refs: Iterable[str] = (),
    entry_refs: Iterable[str] | None = None,
    bundle_id: str,
    previous_bundle_refs: Iterable[str] = (),
) -> tuple[Bundle, dict[str, bytes], dict[str, bytes]]:
    """Load object/blob bytes from a pad's CAS into an immutable bundle input set."""

    object_ref_values = sorted({str(ref) for ref in object_refs})
    blob_ref_values = sorted({str(ref) for ref in blob_refs})
    entry_values = sorted({str(ref) for ref in (entry_refs or object_ref_values)})
    previous_values = sorted({str(ref) for ref in previous_bundle_refs})

    room = MAX_TOTAL_PAYLOAD_BYTES
    objects: dict[str, bytes] = {}
    blobs: dict[str, bytes] = {}
    for payloads, refs, read in (
        (objects, object_ref_values, lambda ref: canonical_json_bytes(pad.get_object(ref))),
        (blobs, blob_ref_values, pad.get_blob),
    ):
        for ref in refs:
            payloads[ref] = read(ref)
            room -= len(payloads[ref])
            require(room >= 0, "bundle payloads exceed total byte limit")
    bundle = Bundle(
        bundle_id=bundle_id,
        object_refs=object_ref_values,  # type: ignore[arg-type]
        blob_refs=blob_ref_values,  # type: ignore[arg-type]
        entry_refs=entry_values,  # type: ignore[arg-type]
        previous_bundle_refs=previous_values,  # type: ignore[arg-type]
    )
    return bundle, objects, blobs


class Selection(NamedTuple):
    """What an export takes from a pad, and what it leaves out although it belongs to that."""

    object_refs: tuple[str, ...]
    blob_refs: tuple[str, ...]
    events_left_out: tuple[str, ...]
    evidence_left_out: tuple[str, ...]


def whole_pad(pad: PopperPad) -> Selection:
    """Everything in the pad except market events that do not count."""

    market = Market(pad).recorded()
    counted = {ref: schema for ref, schema in market.schemas.items() if market.counts(ref)}
    return Selection(
        object_refs=tuple(sorted(ref for ref, schema in counted.items() if schema)),
        blob_refs=tuple(sorted(ref for ref, schema in counted.items() if not schema)),
        events_left_out=tuple(sorted(market.schemas.keys() - counted.keys())),
        evidence_left_out=(),
    )


def related_refs(pad: PopperPad, roots: Iterable[str]) -> Selection:
    """The objects and blobs a reader needs to check ``roots``.

    That is everything the roots refer to, directly or through other objects. For each claim among
    the roots it is also the evidence for and against it, and for each bounty the events that count.
    An event that does not count is left out unless it is one of the roots, even if something else
    names it: a pad that recorded it first would read another history. Evidence about a claim that is
    not a root is left out too, unless something names it: nobody asked to share that.
    """

    wanted = {str(ref) for ref in roots}
    market = Market(pad).recorded()
    findings: dict[str, list[str]] = {}
    for ref, schema in market.schemas.items():
        if schema == SCHEMA_EDGE_V1:
            edge = pad.get_object(ref)
            if edge["edge_type"] in ("supports", "refutes"):
                findings.setdefault(str(edge["to_ref"]), []).append(ref)
    for ref in wanted:
        require(bool(market.schemas.get(ref)), f"{ref} is not an object in this pad")
        require(ref not in market.unreadable, f"{ref}: {market.unreadable.get(ref)}")

    todo = list(wanted)
    object_refs: set[str] = set()
    blob_refs: set[str] = set()
    events: set[str] = set()
    evidence: set[str] = set()
    while todo:
        ref = todo.pop()
        if ref in object_refs:
            continue
        object_refs.add(ref)
        if ref in wanted:
            todo.extend(findings.get(ref, ()))
        evidence.update(findings.get(ref, ()))
        if ref in market.bounties:
            events.update(event.event_ref for event in market.events.get(ref, ()))
            todo.extend(market.history(ref).applied)
        for text in _strings(pad.get_object(ref)):
            schema = market.schemas.get(text)
            if schema == "":
                blob_refs.add(text)
            elif schema and market.counts(text):
                todo.append(text)
            elif schema:
                events.add(text)
    return Selection(
        object_refs=tuple(sorted(object_refs)),
        blob_refs=tuple(sorted(blob_refs)),
        events_left_out=tuple(sorted(events - object_refs)),
        evidence_left_out=tuple(sorted(evidence - object_refs)),
    )


def _strings(value: Any) -> Iterator[str]:
    todo = [value]
    while todo:
        item = todo.pop()
        if isinstance(item, str):
            yield item
        elif isinstance(item, Mapping):
            todo.extend(item.values())
        elif isinstance(item, (list, tuple)):
            todo.extend(item)


def sign_bundle(bundle: Bundle, key: SigningKey, *, created_at: str) -> Bundle:
    """Add a signature over the manifest that ``bundle`` will have when exported with this ``created_at``."""

    message = bundle_signature_message(unsigned_bundle_root(build_manifest(bundle, created_at=created_at)))
    signature = FrozenDict[JsonValue](
        {
            "algorithm": SignatureAlgorithm.ED25519.value,
            "key_id": bundle_signer_ref(algorithm=SignatureAlgorithm.ED25519, public_key=key.public_bytes),
            "signature_hex": key.sign(message).hex(),
        }
    )
    signatures = sorted((*bundle.signatures, signature), key=lambda value: str(value["key_id"]))
    return replace(bundle, signatures=tuple(signatures))


def prepare_directory(bundle_dir: Path) -> PreparedBundle:
    """Verify an exported bundle, and that nothing else is in its directory, before it is shared."""

    loaded = load_bundle_dir(bundle_dir)
    require_only_bundle_files(bundle_dir, loaded.manifest)
    return prepare(
        loaded.manifest, loaded.manifest, dict(loaded.objects.items_tuple()), dict(loaded.blobs.items_tuple())
    )


def prepare(
    bundle: Bundle | Manifest, manifest: Any, objects: Mapping[str, bytes], blobs: Mapping[str, bytes]
) -> PreparedBundle:
    """Compute the immutable prepared-bundle summary consumed by storage shells."""

    require(set(objects) == {str(ref) for ref in bundle.object_refs}, "objects do not match bundle.object_refs")
    require(set(blobs) == {str(ref) for ref in bundle.blob_refs}, "blobs do not match bundle.blob_refs")
    manifest_bytes = canonical_json_bytes(manifest.as_dict())
    byte_size = len(manifest_bytes) + sum(len(value) for value in objects.values()) + sum(
        len(value) for value in blobs.values()
    )
    return PreparedBundle(
        manifest_ref=sha256_bytes(manifest_bytes),
        bundle_root=bundle_root(manifest),
        object_count=len(bundle.object_refs),
        blob_count=len(bundle.blob_refs),
        byte_size=byte_size,
    )


def verify_bundle(bundle_dir: Path) -> VerificationReport:
    """Verify one bounded canonical snapshot of a hostile bundle directory."""

    try:
        loaded = load_bundle_dir(bundle_dir)
        require_only_bundle_files(bundle_dir, loaded.manifest)
    except Exception as exc:
        checks = [VerificationCheck("load", "fail", f"{type(exc).__name__}: {exc}")]
        return report("", checks)

    signatures = len(loaded.manifest.signatures)
    detail = f"{signatures} not checked: an import checks them against the keys you trust" if signatures else "none"
    return report(
        bundle_root(loaded.manifest),
        (*_verification_checks(loaded), VerificationCheck("signatures", "skip", detail)),
    )


def _verification_checks(loaded: LoadedBundle) -> tuple[VerificationCheck, ...]:
    """Report checks already established by canonical bounded loading."""

    checks: list[VerificationCheck] = []
    checks.append(VerificationCheck("object_hashes", "pass"))
    checks.append(VerificationCheck("blob_hashes", "pass"))
    checks.append(VerificationCheck("manifest_canonical", "pass"))
    content_ok = _content_root_matches(loaded)
    checks.append(VerificationCheck("content_root", "pass" if content_ok else "fail"))
    return tuple(checks)


def _content_root_matches(loaded: LoadedBundle) -> bool:
    return bundle_content_root(loaded.manifest) == loaded.manifest.root_hash


def _preflight_import(loaded: LoadedBundle) -> tuple[tuple[tuple[bytes, str], ...], tuple[tuple[bytes, str], ...]]:
    """Fully validate hostile bundle bytes before any authoritative pad mutation."""

    # Index the owned payloads once: a FrozenDict lookup scans every entry.
    object_payloads = dict(loaded.objects.items_tuple())
    blob_payloads = dict(loaded.blobs.items_tuple())

    objects: list[tuple[bytes, str]] = []
    for ref in loaded.manifest.object_refs:
        payload = object_payloads.get(ref)
        require(payload is not None, f"missing object payload for {ref}")
        require(sha256_bytes(payload) == ref, f"object payload hash mismatch for {ref}")
        parsed = json.loads(payload.decode("utf-8"))
        require(isinstance(parsed, Mapping), f"object payload is not a mapping: {ref}")
        validate_object(parsed)
        require(canonical_json_bytes(parsed) == payload, f"object payload is not canonical: {ref}")
        schema = parsed.get("schema")
        require(isinstance(schema, str) and schema, f"object schema is invalid: {ref}")
        objects.append((bytes(payload), schema))

    blobs: list[tuple[bytes, str]] = []
    for ref in loaded.manifest.blob_refs:
        payload = blob_payloads.get(ref)
        require(payload is not None, f"missing blob payload for {ref}")
        require(sha256_bytes(payload) == ref, f"blob payload hash mismatch for {ref}")
        blobs.append((bytes(payload), "application/octet-stream"))
    return tuple(objects), tuple(blobs)


def import_bundle(
    bundle_dir: Path,
    target: PopperPad,
    policy: TrustPolicy,
    *,
    provenance: VerifiedImportProvenance = VerifiedImportProvenance(),
) -> ImportReport:
    """Admit one hostile snapshot, then publish its exact bytes atomically."""

    try:
        loaded = load_bundle_dir(bundle_dir)
    except Exception as exc:
        return ImportReport(
            bundle_root="",
            imported_object_refs=(),
            imported_blob_refs=(),
            skipped_refs=(),
            status="rejected",
            checks=(VerificationCheck("load", "fail", f"{type(exc).__name__}: {exc}"),),
        )

    verification_checks = _verification_checks(loaded)
    actual_bundle_root = bundle_root(loaded.manifest)
    unsigned_root = unsigned_bundle_root(loaded.manifest)
    authentication = authenticate_bundle_signatures(
        unsigned_bundle_root=unsigned_root,
        signatures=bundle_signatures(loaded.manifest),
        policy=policy,
    )
    if isinstance(authentication, Reject):
        return ImportReport(
            bundle_root=actual_bundle_root,
            imported_object_refs=(),
            imported_blob_refs=(),
            skipped_refs=(),
            status="rejected",
            checks=verification_checks
            + (
                VerificationCheck(
                    "signature_authentication",
                    "fail",
                    f"{authentication.code}: {thaw_json(authentication.details)}",
                ),
            ),
        )

    decision = admit_bundle_import(
        bundle_root=actual_bundle_root,
        unsigned_bundle_root=unsigned_root,
        content_root=loaded.manifest.root_hash,
        authenticated_signatures=authentication,
        previous_bundle_refs=loaded.manifest.previous_bundle_refs,
        policy=policy,
        provenance=provenance,
    )
    if isinstance(decision, Reject):
        return ImportReport(
            bundle_root=actual_bundle_root,
            imported_object_refs=(),
            imported_blob_refs=(),
            skipped_refs=(),
            status="rejected",
            checks=verification_checks
            + (
                VerificationCheck(
                    "import_admission",
                    "fail",
                    f"{decision.code}: {thaw_json(decision.details)}",
                ),
            ),
        )

    admission_checks = (
        VerificationCheck("independent_bundle_root", "pass"),
        VerificationCheck(
            "signature_authentication",
            "pass",
            f"{len(decision.receipt.signer_key_ids)} admitted signer(s)",
        ),
        VerificationCheck("adapter_policy", "pass"),
        VerificationCheck("anchor_policy", "pass"),
        VerificationCheck("truth_activation", "pass", decision.receipt.truth_mode.value),
    )
    try:
        objects, blobs = _preflight_import(loaded)
    except Exception as exc:
        return ImportReport(
            bundle_root=actual_bundle_root,
            imported_object_refs=(),
            imported_blob_refs=(),
            skipped_refs=(),
            status="rejected",
            checks=verification_checks
            + admission_checks
            + (VerificationCheck("preflight", "fail", f"{type(exc).__name__}: {exc}"),),
        )

    truth_admission = admit_trusted_truth(loaded, policy)
    if isinstance(truth_admission, Reject):
        return ImportReport(
            bundle_root=actual_bundle_root,
            imported_object_refs=(),
            imported_blob_refs=(),
            skipped_refs=(),
            status="rejected",
            checks=verification_checks
            + admission_checks
            + (
                VerificationCheck(
                    "verifier_receipts",
                    "fail",
                    f"{truth_admission.code}: {thaw_json(truth_admission.details)}",
                ),
            ),
        )

    receipt_check = VerificationCheck(
        "verifier_receipts",
        "pass",
        f"{len(truth_admission)} admitted receipt(s)",
    )

    try:
        committed = target.commit_prevalidated_values(
            objects=objects,
            blobs=blobs,
            evidence_root=decision.next_state.evidence_root,
            created_at=utc_now_iso(),
            policy_version=decision.next_state.policy_version,
            core_version="popperpad-core/v1",
        )
        expected_object_refs = tuple(loaded.manifest.object_refs)
        expected_blob_refs = tuple(loaded.manifest.blob_refs)
        require(committed.object_refs == expected_object_refs, "atomic import object refs differ from manifest")
        require(committed.blob_refs == expected_blob_refs, "atomic import blob refs differ from manifest")
    except Exception as exc:
        return ImportReport(
            bundle_root=actual_bundle_root,
            imported_object_refs=(),
            imported_blob_refs=(),
            skipped_refs=(),
            status="rejected",
            checks=verification_checks
            + admission_checks
            + (receipt_check,)
            + (VerificationCheck("atomic_commit", "fail", f"{type(exc).__name__}: {exc}"),),
        )

    return ImportReport(
        bundle_root=actual_bundle_root,
        imported_object_refs=committed.object_refs,
        imported_blob_refs=committed.blob_refs,
        skipped_refs=(),
        status="imported",
        checks=verification_checks
        + admission_checks
        + (receipt_check, VerificationCheck("atomic_commit", "pass")),
    )
