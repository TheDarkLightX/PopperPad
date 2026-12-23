# Python and Rust parity

Python is the reference. This tool runs the same named calls through both implementations.

- `modules/NAME.py` holds the calls of one module: `CALLS` maps a call to a Python function over JSON arguments,
  `cases()` lists the calls that are recorded, and `random_call(rng)` makes up another one.
- `rust/popperpad-parity/src/calls/NAME.rs` answers the same calls in Rust.
- `vectors/rust/NAME.jsonl` holds the recorded calls with the reference's answers. `cargo test` replays them.

```bash
python tools/rust_parity/record.py
```

records the vectors again, and `--check` reports whether they are current.

```bash
python tools/rust_parity/compare.py NAME --calls 100000 --seed 1
```

sends random calls to the reference and to the Rust program, and stops at the first different answer.

An answer is `{"value": ...}`, or `{"error": [class, text]}` with the exception's class name and message.
Bytes travel as hexadecimal text.
