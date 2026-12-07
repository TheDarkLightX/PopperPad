"""Compare all actual bundle-directory loads in the selected upstream tests."""
import json
import os
from pathlib import Path
import shutil

os.environ["HYPOTHESIS_STORAGE_DIRECTORY"] = str(Path(os.environ["BUNDLE_FIXTURE_ARCHIVE"]) / "hypothesis")
import subprocess

from hypothesis import HealthCheck, settings
from popperpad.adapters import bundle, flow, ipfs

# Artifact capture and the mutation tool can contend for the same lane CPU.
# Keep Hypothesis's test population and assertions and ignore this timing-only health check.
settings.register_profile("bundle-lane", suppress_health_check=[HealthCheck.too_slow], derandomize=True)
settings.load_profile("bundle-lane")

LOAD = bundle.load_bundle_dir
CAPS = (bundle.MAX_MANIFEST_BYTES, bundle.MAX_PAYLOAD_BYTES, bundle.MAX_TOTAL_PAYLOAD_BYTES)
COUNT = 0


def compared(path):
    global COUNT
    if CAPS != (bundle.MAX_MANIFEST_BYTES, bundle.MAX_PAYLOAD_BYTES, bundle.MAX_TOTAL_PAYLOAD_BYTES):
        # This upstream test monkeypatches Python's production byte ceiling.
        # The real ceilings are exercised independently in the Rust test.
        return LOAD(path)
    child = subprocess.run([os.environ["BUNDLE_BINARY"], "check-dir", path],
                           capture_output=True, text=True, check=False)
    COUNT += 1
    try:
        expected = LOAD(path)
    except (OSError, TypeError, ValueError):
        assert child.returncode or json.loads(child.stdout)["envelope"]["status"] == "missing", child.stdout
        raise
    assert child.returncode == 0, child.stderr
    actual = json.loads(child.stdout)
    assert actual["envelope"]["status"] == "exact", actual
    assert actual["citation"] == dict(
        content_root=expected.manifest.root_hash, bundle_root=bundle.bundle_root(expected.manifest),
        unsigned_bundle_root=bundle.unsigned_bundle_root(expected.manifest),
    )
    dest = Path(os.environ["BUNDLE_FIXTURE_ARCHIVE"]) / f"repo-{COUNT}"
    shutil.copytree(path, dest)
    return expected


def pytest_collection_modifyitems(items):
    for item in items:
        module = item.module
        if getattr(module, "load_bundle_dir", None) is LOAD:
            module.load_bundle_dir = compared
    bundle.load_bundle_dir = compared
    flow.load_bundle_dir = compared
    ipfs.load_bundle_dir = compared


def pytest_terminal_summary(terminalreporter):
    terminalreporter.write_line(f"Bundle loader differential calls: {COUNT}")
    assert COUNT
