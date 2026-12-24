"""Record the reference's answers for the Rust tests, or check that the recorded ones are current."""

from __future__ import annotations

import argparse

from parity import VECTORS, module_names, recorded


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="write nothing, and fail when a file is out of date")
    check = parser.parse_args().check
    wanted = {f"{name}.jsonl": recorded(name) for name in module_names()}
    current = {path.name: path.read_text(encoding="utf-8") for path in VECTORS.glob("*.jsonl")}
    stale = sorted(name for name in wanted.keys() | current.keys() if wanted.get(name) != current.get(name))
    if check:
        print(f"out of date: {', '.join(stale)}" if stale else f"{len(wanted)} files are current")
        return 1 if stale else 0
    VECTORS.mkdir(parents=True, exist_ok=True)
    for name in stale:
        if name in wanted:
            (VECTORS / name).write_text(wanted[name], encoding="utf-8")
        else:
            (VECTORS / name).unlink()
    print(f"wrote {len(stale)} of {len(wanted)} files")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
