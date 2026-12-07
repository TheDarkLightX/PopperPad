#!/usr/bin/env python3
"""Compare known compatibility frontiers across the native and Wasm readers."""
import json
import os
from pathlib import Path
import subprocess
import sys

from popperpad.adapters.bundle import Bundle, _decode_manifest, build_manifest
from popperpad.core.codec import canonical_json_bytes
from measure import Q

REFERENCE_FIRST_DEPTH_DIFFERENCE = 126  # First refusal in the original serde_json path.


if __name__ == "__main__":
    binary, wasm, node, destination = sys.argv[1:]
    root = Path(destination)
    root.mkdir()
    home = root / "empty-home"
    home.mkdir()
    env = dict(HOME=str(home), PATH=os.environ["PATH"], TMPDIR=os.environ["TMPDIR"], LC_ALL="C")
    base = Bundle("parser-boundaries", (), (), ())
    fixture = canonical_json_bytes(build_manifest(base, producer={"nested": 0}).as_dict())
    def nested(lists):
        return fixture.replace(b'"nested":0', b'"nested":' + b"[" * lists + b"0" + b"]" * lists)
    # The manifest object and its producer mapping consume two compound levels.
    last = sys.getrecursionlimit() - 2
    reserved = canonical_json_bytes(build_manifest(base, producer={"$serde_json::private::Number": "7"}).as_dict())
    deep_reference = nested(REFERENCE_FIRST_DEPTH_DIFFERENCE)
    _decode_manifest(reserved)
    _decode_manifest(deep_reference)
    rows = []
    for name, source, expected in [
        ("literal-map-key", reserved, "exact"),
        ("reference-nesting", deep_reference, "exact"),
        ("at-reference-ceiling", nested(last), "exact"),
        ("above-reference-ceiling", nested(last + 1), "refused"),
    ]:
        request = json.dumps({"manifest_hex": source.hex()}).encode()
        path = root / (name + ".json")
        path.write_bytes(request)
        actual = json.loads(subprocess.check_output([binary, "request"], input=request, env=env))
        portable = json.loads(subprocess.check_output(
            [node, "--disable-wasm-trap-handler", Q / "wasm-proxy.cjs", wasm, path], env=env))
        assert actual == portable, (name, actual, portable)
        status = actual["envelope"]["status"]
        assert status == expected, (name, status, expected)
        rows.append(dict(case=name, status=status, bytes=len(source)))
    assert not any(home.iterdir())
    print(json.dumps(rows, indent=2))
