"""Send random calls to the Python reference and to the Rust program, and stop at the first difference."""

from __future__ import annotations

import argparse
import json
import random
import subprocess
from concurrent.futures import ThreadPoolExecutor
from itertools import islice
from pathlib import Path

from parity import ROOT, answer, line, load, module_names


def same(left: object, right: object) -> bool:
    """Equal as JSON text, so that 1, 1.0 and true differ and NaN equals itself."""
    return json.dumps(left, sort_keys=True) == json.dumps(right, sort_keys=True)


def send(rust: subprocess.Popen[str], text: str) -> None:
    assert rust.stdin
    rust.stdin.write(text)
    rust.stdin.flush()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("module", choices=module_names())
    parser.add_argument("--calls", type=int, default=10_000)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--program", type=Path, default=ROOT / "rust/target/release/popperpad-parity")
    chosen = parser.parse_args()
    module, rng = load(chosen.module), random.Random(chosen.seed)
    calls = (module.random_call(rng) for _ in range(chosen.calls))
    kinds: dict[str, int] = {}
    # A second thread writes. Otherwise long calls and long answers could fill both pipes, and both programs would wait.
    with ThreadPoolExecutor(1) as writer, subprocess.Popen(
        [chosen.program], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
    ) as rust:
        assert rust.stdin and rust.stdout
        while batch := list(islice(calls, 64)):
            writer.submit(send, rust, "".join(line(call) + "\n" for call in batch))
            for call in batch:
                expected, reply = answer(module, call), rust.stdout.readline()
                if not reply or not same(expected, json.loads(reply)):
                    print(f"call:      {line(call)}\nreference: {line(expected)}\nrust:      {reply or 'stopped'}")
                    rust.kill()
                    return 1
                kind = f"{call[0]}:{next(iter(expected))}"
                kinds[kind] = kinds.get(kind, 0) + 1
        rust.stdin.close()
    print(line({"same": chosen.calls, "seed": chosen.seed, "answers": kinds}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
