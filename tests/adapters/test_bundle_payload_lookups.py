from __future__ import annotations

from collections.abc import Mapping
from pathlib import Path

import pytest

from popperpad.adapters.bundle import (
    Bundle,
    LoadedBundle,
    build_manifest,
    bundle_root,
    export_bundle,
    load_bundle_dir,
)
from popperpad.adapters.flow import _preflight_import, import_bundle
from popperpad.adapters.import_receipts import _loaded_objects
from popperpad.canonical import canonical_json_bytes, sha256_bytes
from popperpad.core.imports import TrustPolicy
from popperpad.core.values import FrozenDict
from popperpad.pad import PopperPad
from popperpad.refs import ValidationError


_CREATED_AT = "2026-01-01T00:00:00Z"


def _context(index: int) -> tuple[str, bytes]:
    payload = canonical_json_bytes(
        {"schema": "popperpad/context/v1", "context_key": f"k{index}"}
    )
    return sha256_bytes(payload), payload


def _blob(index: int) -> tuple[str, bytes]:
    payload = b"blob %d" % index
    return sha256_bytes(payload), payload


def _loaded(
    object_refs: list[str],
    blob_refs: list[str],
    objects: Mapping[str, object],
    blobs: Mapping[str, object],
) -> LoadedBundle:
    bundle = Bundle(
        bundle_id="lookups",
        object_refs=tuple(sorted(object_refs)),
        blob_refs=tuple(sorted(blob_refs)),
        entry_refs=(),
    )
    return LoadedBundle(
        manifest=build_manifest(bundle, created_at=_CREATED_AT),
        objects=objects,  # type: ignore[arg-type]
        blobs=blobs,  # type: ignore[arg-type]
    )


def test_loaded_bundle_does_not_follow_later_changes_to_its_source() -> None:
    source = {"a": b"1"}
    loaded = _loaded([], [], source, {})
    source["a"] = b"changed"
    source["b"] = b"added"
    assert loaded.objects.items_tuple() == (("a", b"1"),)


def test_import_never_scans_the_payloads_for_one_ref(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    objects = dict(_context(index) for index in range(12))
    blobs = dict(_blob(index) for index in range(12))
    bundle = Bundle(
        bundle_id="lookups",
        object_refs=tuple(sorted(objects)),
        blob_refs=tuple(sorted(blobs)),
        entry_refs=(),
    )
    manifest = export_bundle(
        bundle,
        tmp_path / "bundle",
        objects=objects,
        blobs=blobs,
        created_at=_CREATED_AT,
    )
    target = PopperPad(root=tmp_path / "pad")
    target.init()

    scanned: list[str] = []
    scan = FrozenDict.__getitem__

    def counting_scan(self: FrozenDict[object], key: str) -> object:
        if key in objects or key in blobs:
            scanned.append(key)
        return scan(self, key)

    # Every such lookup walks the stored items, so one per ref is quadratic.
    monkeypatch.setattr(FrozenDict, "__getitem__", counting_scan)
    loaded = load_bundle_dir(tmp_path / "bundle")
    assert set(_loaded_objects(loaded)) == set(objects)
    report = import_bundle(
        tmp_path / "bundle",
        target,
        TrustPolicy(
            require_signatures=False,
            expected_bundle_root=bundle_root(manifest),
        ),
    )
    assert report.status == "imported"
    assert report.imported_object_refs == tuple(sorted(objects))
    assert report.imported_blob_refs == tuple(sorted(blobs))
    assert scanned == []


def test_preflight_returns_payloads_in_manifest_order_and_ignores_extras() -> None:
    objects = dict(_context(index) for index in range(5))
    blobs = dict(_blob(index) for index in range(5))
    blobs[sha256_bytes(b"")] = b""  # empty is not missing
    extra_object, extra_blob = _context(99), _blob(99)
    admitted_objects, admitted_blobs = _preflight_import(
        _loaded(
            list(objects),
            list(blobs),
            {**dict([extra_object]), **objects},
            {**dict([extra_blob]), **blobs},
        )
    )
    assert admitted_objects == tuple(
        (objects[ref], "popperpad/context/v1") for ref in sorted(objects)
    )
    assert admitted_blobs == tuple(
        (blobs[ref], "application/octet-stream") for ref in sorted(blobs)
    )


def test_preflight_reports_the_first_fault_in_manifest_order() -> None:
    objects = dict(_context(index) for index in range(4))
    blobs = dict(_blob(index) for index in range(4))
    first, second, third, _fourth = sorted(objects)
    first_blob = min(blobs)

    def fault(
        changed_objects: Mapping[str, object],
        changed_blobs: Mapping[str, object],
    ) -> str:
        loaded = _loaded(list(objects), list(blobs), changed_objects, changed_blobs)
        with pytest.raises(ValidationError) as caught:
            _preflight_import(loaded)
        return str(caught.value)

    def without(values: Mapping[str, bytes], ref: str) -> dict[str, bytes]:
        return {key: value for key, value in values.items() if key != ref}

    no_blob = without(blobs, first_blob)
    assert fault(without(objects, second), no_blob) == (
        f"missing object payload for {second}"
    )
    assert fault({**objects, first: b"{}"}, no_blob) == (
        f"object payload hash mismatch for {first}"
    )
    assert fault({**without(objects, third), second: b"{}"}, blobs) == (
        f"object payload hash mismatch for {second}"
    )
    assert fault({**objects, second: None}, blobs) == (
        f"missing object payload for {second}"
    )
    assert fault(objects, no_blob) == f"missing blob payload for {first_blob}"
    assert fault(objects, {**blobs, first_blob: b"other"}) == (
        f"blob payload hash mismatch for {first_blob}"
    )
