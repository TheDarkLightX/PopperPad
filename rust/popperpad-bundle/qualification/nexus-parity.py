#!/usr/bin/env python3
"""Apply the native graph projection to the exact observations used by Nexus."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import sys


def ref(raw):
    return "sha256:" + sha256(raw).hexdigest()


if __name__ == "__main__":
    binary, nexus, archive, golden, output = sys.argv[1:]
    nexus, archive, output = map(Path, (nexus, archive, output))
    expected = json.loads(Path(golden).read_text())
    source = ref((archive / "authority.jsonl").read_bytes())
    context = ref((archive / "session.zal").read_bytes())
    claim = ref((context + source + expected["statement"]).encode())
    assert (source, context, claim) == (expected["source"], expected["context"], expected["claim"])
    records = [
        (nexus / "verification/independent/session_oracle.py", archive / "logs/compare-authority.stdout"),
        (nexus / "verification/lean/qualify.py", archive / "logs/lean-correspondence.stdout"),
    ]
    snapshot = dict(hypothesis_ref=claim, context_ref=context, accepted_recipe_refs=[],
                    recipes=[], evidence=[], edges=[])
    for recipe_file, evidence_file in records:
        recipe = ref(recipe_file.read_bytes())
        evidence = ref(evidence_file.read_bytes())
        edge = ref(json.dumps([source, claim, evidence, context]).encode())
        snapshot["accepted_recipe_refs"].append(recipe)
        snapshot["recipes"].append(dict(ref=recipe, verdict_on_pass="support"))
        snapshot["evidence"].append(dict(ref=evidence, recipe_ref=recipe, context_ref=context,
                                         subject_refs=[claim], status="pass"))
        snapshot["edges"].append(dict(ref=edge, kind="supports", from_ref=source, to_ref=claim,
                                      context_ref=context, evidence_refs=[evidence]))
    raw = (json.dumps(snapshot, indent=2, sort_keys=True) + "\n").encode()
    actual = json.loads(subprocess.check_output([binary, "provenance"], input=raw))
    assert actual == expected["result"], (actual, expected["result"])
    output.write_bytes(raw)
    print("matched pinned source, context, claim and all provenance fields on the same observations")
