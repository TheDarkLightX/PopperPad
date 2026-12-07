#!/usr/bin/env python3
"""Compare the Rust decision for each vector to the pinned ZAL story entry point."""
import json
import os
from pathlib import Path
import subprocess
import sys

ZAL_REPLAY_MAX_TRACE = 64  # MAX_TRACE from the pinned finite-FSM/2 implementation.
ZAL_SOURCE = Path(__file__).with_name("status.zal")
HARD_INPUTS = 5  # Remaining four Boolean observations fit the ZAL context limit.
DIRECT_INPUTS = ("coverage", "receipt", "available", "replayed")
ROW_COUNT = 1 << (HARD_INPUTS + len(DIRECT_INPUTS))


def readout(run, output):
    decisions = []
    for start in range(0, ROW_COUNT, ZAL_REPLAY_MAX_TRACE):
        rows = []
        for row in range(start, start + ZAL_REPLAY_MAX_TRACE):
            context = {name: bool(row & (1 << bit)) for bit, name in enumerate(DIRECT_INPUTS, HARD_INPUTS)}
            context["failure_bits"] = sum((not bool(row & (1 << bit))) << (HARD_INPUTS - 1 - bit)
                                          for bit in range(HARD_INPUTS))
            rows.append(dict(event="check_claim", context=context))
        trace = output.with_name(f"status-trace-{start}.json")
        trace.write_text(json.dumps(rows) + "\n")
        raw = subprocess.check_output(
            [sys.executable, "-B", run, "story", ZAL_SOURCE, "--trace", trace], text=True)
        output.with_name(f"status-story-{start}.json").write_text(raw)
        story = json.loads(raw)
        if story["status"] != "narrated":
            raise SystemExit("ZAL story refused")
        steps = [item["facts"] for item in story["sentences"] if item["template"] == "step"]
        if len(steps) != len(rows):
            raise SystemExit("ZAL story table is incomplete")
        for step, expected in zip(steps, rows, strict=True):
            if any(step[key] != expected[key] for key in expected):
                raise SystemExit("ZAL story changed input")
            outcome = step["outcome"]
            if outcome["class"] == "Accept":
                decisions.append(dict(status="exact", reason="replay_verified"))
            elif outcome["class"] == "Reject":
                reason = outcome["reason"]
                status = {"dependency_missing": "missing", "replay_not_performed": "provisional"}.get(reason, "refused")
                decisions.append(dict(status=status, reason=reason))
            else:
                raise SystemExit(f"Unexpected ZAL outcome {outcome}")
    return decisions


if __name__ == "__main__":
    run, binary, output = sys.argv[1:]
    output = Path(output)
    expected = readout(run, output)
    output.write_text(json.dumps(expected, indent=2) + "\n")
    actual = json.loads(subprocess.check_output([binary, "status-table"], text=True))
    if len(actual) != len(expected):
        raise SystemExit("Rust table length differs")
    for row, (zal, rust) in enumerate(zip(expected, actual, strict=True)):
        if zal != rust:
            raise SystemExit(f"Status vector {row}: ZAL {zal}, Rust {rust}")
    print(f"matched {len(expected)} vectors")
