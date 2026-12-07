#!/usr/bin/env python3
"""Weaken one existing production guard per seed, then run its public check."""
from dataclasses import dataclass
import json
from pathlib import Path
import shutil
import subprocess
import sys


@dataclass(frozen=True)
class Seed:
    name: str
    source: str
    original: str
    replacement: str
    cases: tuple[str, ...]


SEEDS = (
    Seed("byte-integrity", "bundle", "if sha256_bytes(&bytes) != reference {",
         "if false && sha256_bytes(&bytes) != reference {", ("changed-bytes",)),
    Seed("availability", "bundle", "available: missing.is_empty(),",
         "available: true,", ("missing-dependency",)),
    Seed("statement-binding", "science", '|| offer["manifest"] != reference',
         '|| (false && offer["manifest"] != reference)', ("wrong-statement",)),
    Seed("runtime-wrapper", "science", 'if offers.iter().any(|offer| offer["runtime"] != self.runtime)',
         'if false && offers.iter().any(|offer| offer["runtime"] != self.runtime)', ("wrapper-mismatch",)),
    Seed("axiom-policy", "lean", "if axioms.iter().any(|axiom|",
         "if false && axioms.iter().any(|axiom|", ("lean-forbidden-axiom",)),
    Seed("local-replay", "science", "if expected != actual {", "if false && expected != actual {",
         ("false-positive", "false-negative")),
    Seed("coverage", "science", "if !covers_ordered(&self.start, &self.end, &intervals) {",
         "if false && !covers_ordered(&self.start, &self.end, &intervals) {", ("short-negative", "overlap")),
    Seed("receipt-binding", "receipt", '|| edge["edge_type"] != statement["result"]',
         '|| (false && edge["edge_type"] != statement["result"])', ("receipt-replay",)),
    Seed("receipt-signature", "receipt", "if !verify(&public_key, &signature, &message) {",
         "if false && !verify(&public_key, &signature, &message) {", ("bad-receipt-signature",)),
    Seed("receipt-rotation", "receipt",
         'invalid || (verification == "untrusted_verifier" && !policy.verifier_keys.is_empty());',
         'invalid || (false && verification == "untrusted_verifier" && !policy.verifier_keys.is_empty());',
         ("rotated-key",)),
)


def child(binary, fixtures, changed, case):
    request = fixtures / (case + ".options.request.json")
    if case == "changed-bytes":
        command = [binary, "check-dir", changed]
        data = None
    elif request.exists():
        command = [binary, "request"]
        data = request.read_bytes()
    else:
        command = [binary, "check-dir", fixtures / case, fixtures / (case + ".options.json")]
        data = None
    process = subprocess.run(command, input=data, capture_output=True)
    if process.returncode:
        return dict(exit=process.returncode)
    report = json.loads(process.stdout)
    return dict(exit=0, envelope=report["envelope"],
                claims=[(claim["claim_ref"], claim["status"], claim["reason"]) for claim in report["claims"]])


if __name__ == "__main__":
    src, fixtures, baseline, candidate, dest = map(Path, sys.argv[1:6])
    host = sys.argv[6]
    dest.mkdir()
    tree = dest / "rust"
    for crate in ("popperpad-bundle", "popperpad-core"):
        shutil.copytree(src / crate, tree / crate)
    crate = tree / "popperpad-bundle"
    changed = dest / "changed-bytes"
    shutil.copytree(fixtures / "mirror", changed)
    payload, = changed.glob("objects/sha256/*/*.json")
    payload.write_bytes(b"changed")
    verdicts = []
    for seed in SEEDS:
        path = crate / "src" / (seed.source + ".rs")
        initial = path.read_text()
        if seed.original not in initial:
            raise SystemExit(f"Production guard shifted: {seed.name}")
        try:
            path.write_text(initial.replace(seed.original, seed.replacement))
            with (dest / (seed.name + ".build.log")).open("wb") as log:
                result = subprocess.run(["cargo", "build", "--offline", "--locked", "--target", host], cwd=crate,
                                        stdout=log, stderr=subprocess.STDOUT)
            if result.returncode:
                verdicts.append(dict(seed=seed.name, verdict="DID NOT BUILD"))
                continue
            observations = {}
            for case in seed.cases:
                expected = child(baseline, fixtures, changed, case)
                actual = child(candidate, fixtures, changed, case)
                observations[case] = dict(expected=expected, actual=actual)
            red = all(item["expected"] != item["actual"] for item in observations.values())
            verdicts.append(dict(seed=seed.name, verdict="caught" if red else "survived",
                                 observations=observations))
        finally:
            path.write_text(initial)
    print(json.dumps(verdicts, indent=2))
    if any(row["verdict"] != "caught" for row in verdicts):
        raise SystemExit("A seeded defect did not turn every declared check red")
