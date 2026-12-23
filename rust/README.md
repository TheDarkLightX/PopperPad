# PopperPad in Rust

The Python code in `src/popperpad` is the reference. This workspace implements the same behaviour:

- `popperpad-core`: the functional core. It has no files, clocks, processes, environment or threads, and
  `clippy.toml` refuses the types that would bring them in.
- `popperpad-parity`: named calls that both implementations answer. Its test replays the reference's recorded answers
  from `vectors/rust`. See `tools/rust_parity` for how they are recorded, and for comparing random calls.

## How a module is ported

- A Rust module has the name of the Python module it matches, and keeps its functions' names.
- The same values, bytes, hashes, order of checks, rejection codes and details, and error texts. `Error::class` is the
  Python exception's name.
- A frozen dataclass becomes a struct with private fields and a constructor that makes the same checks in the same
  order. A tagged union becomes an enum. A function that takes any JSON value takes `&Json`; errors that Rust's types
  make impossible disappear.
- `Reject` is the `Err` of a `Decision`. A committed failure is a `Committed` value with `failure` set.
- Quantities are `Amount` (`u128` atoms) and times are `u64` seconds, the limits the reference enforces.
- No panics on any input. `expect` is for facts that the lines above it establish, and its text states the fact.

## Known differences

- A JSON escape for half a surrogate pair (`"\ud800"`) is refused when text is read. Python reads it and fails when the
  value is written as UTF-8.
- JSON may nest 1,000 levels. Python's limit depends on its version and on the caller's stack.
- Error texts follow Python 3.12. The `json` module of other versions words a few of them differently.
- `repr` shows characters that Unicode has not assigned as they are. Python escapes them, and which ones they are
  depends on its version.
