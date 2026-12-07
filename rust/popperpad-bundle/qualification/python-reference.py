#!/usr/bin/env python3
"""Reference runner for measured directory imports and ordered coverage."""
import json
from pathlib import Path
import sys
from time import perf_counter_ns

from popperpad.adapters.bundle import bundle_root, load_bundle_dir, unsigned_bundle_root


def check(folder):
    bundle = load_bundle_dir(folder)
    return dict(content_root=bundle.manifest.root_hash, bundle_root=bundle_root(bundle.manifest),
                unsigned_bundle_root=unsigned_bundle_root(bundle.manifest))


def adjacent(parts, start, end):
    # Same cursor conditions as Science.combine, over previously verified offers.
    cursor = start
    for low, high in parts:
        if low != cursor or low >= high:
            return False
        cursor = high
    return cursor == end


def repeat(operation, times):
    result = operation()
    before = perf_counter_ns()
    for _ in range(times):
        operation()
    return dict(report=result, repeats=times, wall_ns=perf_counter_ns() - before)


if __name__ == "__main__":
    command, value, *rest = sys.argv[1:]
    if command == "check":
        operation = lambda: check(Path(value))
    elif command == "coverage":
        count = int(value)
        intervals = [(i, i + 1) for i in range(count)]
        operation = lambda: adjacent(intervals, 0, count)
    else:
        raise SystemExit("unknown measurement command")
    print(json.dumps(repeat(operation, int(rest[0])) if rest else operation()))
