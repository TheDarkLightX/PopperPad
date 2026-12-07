#!/usr/bin/env python3
"""Collect preregistered measurements without writing outside the evidence folder."""
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
from time import perf_counter_ns

from popperpad.adapters.bundle import MAX_BUNDLE_REFS

SAMPLES = 3  # Smallest odd sample with a median distinct from the extrema.
REPEATS = 3  # Each warm sample has multiple checks and matching count across routes.
Q = Path(__file__).resolve().parent
GIB = 1024 ** 3


def packed_request(folder):
    manifest = (folder / "manifest.json").read_bytes()
    payloads = {}
    for base, suffix in (("objects", ".json"), ("blobs", "")):
        for entry in (folder / base / "sha256").glob("*/*"):
            if entry.is_file() and not entry.is_symlink():
                digest = entry.name.removeprefix("sha256-").removesuffix(suffix)
                payloads["sha256:" + digest] = entry.read_bytes().hex()
    return dict(manifest_hex=manifest.hex(), payloads=payloads)


def stat_summary(samples):
    return dict(median=statistics.median(samples), low=min(samples), high=max(samples))


def sample(cmd, env, scratch, data=None, *, warm):
    record = scratch / "process-rss.txt"
    elapsed, rss, inner = [], [], []
    for _ in range(SAMPLES):
        before = perf_counter_ns()
        child = subprocess.run(["/usr/bin/time", "-f", "%M", "-o", record, *cmd],
                               env=env, input=data, capture_output=True, check=True)
        elapsed.append((perf_counter_ns() - before) / 1e6)
        rss.append(int(record.read_text().strip()))
        result = json.loads(child.stdout)
        if warm:
            inner.append(result["wall_ns"] / (result["repeats"] * 1e6))
    record.unlink()
    values = dict(process_ms=stat_summary(elapsed), peak_rss_kib=stat_summary(rss))
    if inner:
        values["warm_check_ms"] = stat_summary(inner)
    return values


def bundles(native, wasm, node, fixtures, output, env):
    requests = output / "requests"
    requests.mkdir()
    for fixture in sorted(fixtures.glob("repo-*")):
        (requests / (fixture.name + ".json")).write_text(json.dumps(packed_request(fixture)) + "\n")

    proxy = [node, "--disable-wasm-trap-handler", Q / "wasm-proxy.cjs", wasm]
    parity = []
    for request in sorted([*requests.glob("*.json"), *(fixtures / "science").glob("*.request.json")]):
        data = request.read_bytes()
        left = json.loads(subprocess.check_output([native, "request"], env=env, input=data))
        right = json.loads(subprocess.check_output([*proxy, request], env=env))
        assert left == right, request.name
        parity.append(request.name)
    (output / "wasm-parity.json").write_text(json.dumps(parity, indent=2) + "\n")

    # Strata are observed data classes, with one representative per class.
    cases = {}
    for folder in sorted(fixtures.glob("repo-*"), key=lambda path: int(path.name[5:])):
        content = packed_request(folder)
        manifest = json.loads(bytes.fromhex(content["manifest_hex"]))
        objects = [json.loads(bytes.fromhex(content["payloads"][reference]))
                   for reference in manifest["object_refs"]]
        if any(obj.get("schema") == "popperpad/verifier-receipt/v1" for obj in objects):
            label = "signed-receipt"
        elif manifest["signatures"]:
            label = "signed-envelope"
        elif manifest["blob_refs"]:
            label = "object-and-blob"
        elif any("legacy" in str(obj) for obj in objects):
            label = "legacy-object"
        else:
            label = "object-only"
        cases.setdefault(label, folder)
    classes = {}
    for label, fixture in sorted(cases.items()):
        request = requests / (fixture.name + ".json")
        py = [sys.executable, "-B", Q / "python-reference.py", "check", fixture]
        host = [native, "check-dir", fixture]
        v8 = [*proxy, request]
        cold = {"native": host, "python": py, "v8": v8}
        warm = {"native": [*host, "--repeat", str(REPEATS)], "python": [*py, str(REPEATS)],
                "v8": [*v8, str(REPEATS)]}
        classes[label] = dict(fixture=fixture.name, cold={
            key: sample(cmd, env, output, warm=False) for key, cmd in cold.items()
        }, warm={key: sample(cmd, env, output, warm=True) for key, cmd in warm.items()})
    return parity, classes


def intervals(native, output, env):
    measurements = {}
    count = 1
    while True:
        if os.statvfs(output).f_bavail * os.statvfs(output).f_frsize <= 11 * GIB:
            return dict(results=measurements, stop="build drive stop line")
        routes = {
            "native": [native, "measure-coverage", str(count), str(REPEATS)],
            "python": [sys.executable, "-B", Q / "python-reference.py", "coverage", str(count), str(REPEATS)],
        }
        try:
            measurements[count] = {key: sample(cmd, env, output, warm=True) for key, cmd in routes.items()}
        except subprocess.CalledProcessError as error:
            return dict(results=measurements, stop=f"count {count}: {error.stderr.decode(errors='replace')}")
        if count >= MAX_BUNDLE_REFS:
            return dict(results=measurements, stop="first doubling at or above MAX_BUNDLE_REFS")
        count *= 2


if __name__ == "__main__":
    native, wasm, node, fixtures, target, main = sys.argv[1:]
    native, wasm, fixtures, target, main = map(Path, (native, wasm, fixtures, target, main))
    target.mkdir()
    home = target / "empty-home"
    home.mkdir()
    env = dict(HOME=str(home), PATH=os.environ["PATH"], LC_ALL="C", PYTHONDONTWRITEBYTECODE="1",
               PYTHONPATH=str(main / "src"), TMPDIR=os.environ["TMPDIR"])
    parity, classes = bundles(native, wasm, node, fixtures, target, env)
    assert not any(home.iterdir()), "no-key home was modified"
    reference_package = main / "src" / "popperpad"
    python_source_bytes = sum(item.stat().st_size for item in reference_package.rglob("*")
                              if item.is_file())
    result = dict(native_bytes=native.stat().st_size, raw_wasm_bytes=wasm.stat().st_size,
                  python_package_source_bytes=python_source_bytes, python_distribution_metadata="unavailable",
                  wasm_parity=len(parity), classes=classes, intervals=intervals(native, target, env))
    assert not any(home.iterdir()), "no-key home was modified"
    print(json.dumps(result, indent=2))
