#!/usr/bin/env python3
"""Run the registered interval sequence through the production byte readers."""
import json
import os
from pathlib import Path
import subprocess
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from popperpad.adapters.bundle import Bundle, MAX_BUNDLE_REFS, build_manifest
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.cas import ContentAddressedStore
from popperpad.refs import Ref
from popperpad.science import principal, Science

from measure import GIB, Q, REPEATS, sample


def request(cas, key, count):
    scope = "round-5-measurement"
    science = Science(cas, scope, {principal(key)})
    runtime = sha256_bytes(b"popperpad rank replay measurement")
    case = {"kind": "compute", "question": "Does a rank equal the excluded endpoint?",
            "domain": [0, count], "combine": "ordered-cover", "predicate": {"op": "equals", "target": count},
            "runtime": runtime}
    ref = science.manifest(case, key)
    manifest = build_manifest(Bundle(scope, (Ref(ref),), (), (Ref(ref),)),
                              created_at="2026-12-06T00:00:00Z")
    output = {"witness": None}
    output_hash = sha256_bytes(canonical_json_bytes(output))
    offers = [dict(manifest=ref, start=start, stop=start+1, checked_stop=start+1, runtime=runtime,
                   output=output, output_hash=output_hash) for start in range(count)]
    return json.dumps(dict(
        manifest_hex=canonical_json_bytes(manifest.as_dict()).hex(),
        payloads={ref: cas.get_bytes(ref).hex()},
        offers={ref: offers}), separators=(",", ":")).encode()


if __name__ == "__main__":
    native, wasm, node, destination = sys.argv[1:]
    output = Path(destination)
    output.mkdir()
    home = output / "no-key-home"
    home.mkdir()
    cas = ContentAddressedStore(root=output / "fixture-cas")
    # Deterministic public test key. Only fixture construction uses it.
    key = Ed25519PrivateKey.from_private_bytes(bytes(range(32)))
    env = dict(HOME=str(home), PATH=os.environ["PATH"], LC_ALL="C", TMPDIR=os.environ["TMPDIR"])
    v8 = [node, "--disable-wasm-trap-handler", Q / "wasm-proxy.cjs", wasm, output / "request.json"]

    count = 1
    rows = {}
    while True:
        filesystem = os.statvfs(output)
        if filesystem.f_bavail * filesystem.f_frsize <= 11 * GIB:
            stop = "build drive stop line"
            break
        payload = request(cas, key, count)
        (output / "request.json").write_bytes(payload)
        command = [native, "request"]
        try:
            left = json.loads(subprocess.check_output(command, env=env, input=payload))
            right = json.loads(subprocess.check_output(v8, env=env))
            assert left == right and left["claims"][0]["status"] == "exact", (count, left, right)
            rows[count] = dict(bytes=len(payload),
                               native=sample(command, env, output, payload, warm=False),
                               v8=sample(v8, env, output, warm=False),
                               v8_warm=sample(v8 + [str(REPEATS)], env, output, warm=True))
        except subprocess.CalledProcessError as error:
            stop = f"route refusal at {count}: {error.stderr}"
            break
        if count >= MAX_BUNDLE_REFS:
            stop = "first doubling at or above MAX_BUNDLE_REFS"
            break
        count *= 2
    assert not any(home.iterdir())
    (output / "request.json").unlink(missing_ok=True)
    print(json.dumps(dict(stop=stop, rows=rows), indent=2))
