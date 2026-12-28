# PopperPad in Rust

The Python code in `src/popperpad` is the reference for the pad. These crates implement the same behaviour:

- `popperpad-core`: the functional core. It has no files, clocks, processes, environment or threads, and
  `clippy.toml` refuses the types that would bring them in.
- `popperpad`: the shell around it: the object store, the log, the journal of acknowledgements, the pad that joins
  them, the market, signing keys, the runner of recipes, bundles, the clients for IPFS and Kurate, and the programs
  `popperpad` and `popperpad-literature-importer`. A pad on disk belongs to neither language: both can write it at the
  same time. `popperpad` has every command of the Python program. What no command of that program reaches is not here:
  the adapters for a local folder, a registry, a chain and Tau, and imports that take over what a bundle proves.
- `popperpad-parity`: named calls that both implementations answer. For a pad, a call is a list of steps on a new
  folder, and an answer has a digest of every file's name, mode and content after each step. Its test
  replays the reference's recorded answers from `vectors/rust`. See `tools/rust_parity` for how they are recorded, and
  for comparing random calls.

The [compute commons](../docs/commons/README.md) has no Python counterpart. Rust is its only implementation:

- `popperpad-commons`: the rules of games, swaps and standing as pure functions of signed lines.
- `popperpad-models`: the same games as small models, and tests that act them out against those rules.
- `popperpad-net`: keys, the store, the exchange with others, relays, invitations and files to carry.
- `popperpad-kernels`: the kinds of problems, with their checks and searches, the puzzles and the ready-made games.
- `popperpad-pocket`: a small language for checks and contest entries that strangers send.
- `popperpad-helper`: runs one search at a time in a process without files, network or keys, and decides when to rest.
- `popperpad-play`: the engine that acts for one person, the page in the browser, and the commands `play` and `commons`.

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

- Half a surrogate pair in JSON, as an escape (`"\ud800"`) or in the bytes, is refused when text is read. Python reads
  it and fails when the value is written as UTF-8. The adapter's request reader gives Python's answer, because that
  answer is committed.
- JSON text may nest 1,000 levels. Python's limit depends on its version and on the caller's stack. A debug build needs
  more than the 2 MiB of a Rust thread for that; a release build does not. A committed value nests at most 128 levels
  in both.
- `utc::seconds_of` accepts the digits 0 to 9. Python's `datetime` accepts those of other scripts as well.
- Neither reads an integer of more than 4,300 digits, and neither writes one into a log or a journal. Other functions
  in Rust hash one that their caller made; Python raises `ValueError`.
- `log::append` and `committed_effects` do not limit how deep a value may nest that their caller built. Tens of
  thousands of levels overflow the stack, as dropping such a value does. Python raises `RecursionError`.
- `log::verify` and the readers of the core's `log.rs` and `outbox.rs` take text. The shell reports what is wrong with
  the lines before a byte that is not UTF-8, and then that byte. Python decodes a log file while it reads it, a buffer
  at a time, so the byte may come first there. An append decodes all of the file first in both.
- `Pad::put_object` refuses a value that is no object. Python's `dict()` makes one of an empty list.
- `Log::append` checks its record under the lock, so a refused record can leave a new folder and lock file behind.
- A path that is not UTF-8 is shown in an error text with replacement characters. Python shows its bytes as escapes.
- A `ValidatedCommitRecord` comes only from `validate_commit_record`. Python's constructor is public.
- Error texts follow Python 3.12. The `json` module of other versions words a few of them differently.
- `repr` shows characters that Unicode has not assigned as they are. Python escapes them, and which ones they are
  depends on its version.
- Where Python answers in the order of a set, which differs between runs, Rust answers in the order of the text.
- The sums of floats in `mechanism::legacy` are those of Python 3.12. Earlier versions do not make up for rounding.
- A position in a plan chart or a rule is never negative. Python counts a negative rule position from the end.
- `recipe` has no regular expressions. It names the pattern that it needs answered, and its caller asks `pyre` and
  calls again. `pyre` is Python's dialect with the answers of Python's engine, with these differences: a pattern may
  nest 490 groups, `\N{...}` is refused, and no warning is printed. Python gives another answer where its engine has a
  fault: for a pattern that begins with a group which changes `a` or `u`, and up to 3.12 for some possessive repeats of
  a group.
- `${PYTHON}` in a recipe is the first `python3`, or else `python`, on the `PATH`. In Python it is the interpreter that
  runs PopperPad.
- A program that a recipe names must have a format that the system knows, or begin with `#!`. Python's gives any other
  file to a shell if the C library does.
- The runner keeps no more output in memory than a recipe allows, and reads past the rest. Python keeps all of it.
- `doctor` reads the log once. Python reads it several times, so a pad that somebody writes to at that moment can show
  Python two states.
- Of several files that do not belong in a bundle, the first in the order of the text is named. In Python it depends on
  the file system.
- The clients for IPFS and Kurate refuse a reply with two lengths that contradict each other, and signs or spaces in
  the size of a chunk. Not every release of Python does. If `SSL_CERT_FILE` or `SSL_CERT_DIR` is set, only
  the certificates that it names are trusted. Python also trusts the usual ones of the other kind.
- `kurate-discover` gives up after an hour in all, and does not follow a server to an `ftp` address.
- `dashboard` prints what Python's `rich` prints for the same screen, and always in UTF-8. How wide a character of an
  uncommon script is depends on the version of a table in both.
- `tui` shows the same as Python's and has the same keys, in another design. It has no mouse, no command palette and
  no themes, and shows one line for each object in the list. It needs a terminal. Ctrl+C ends it too.
- An exit code that was observed is an `i64`. Byte sizes and durations are `u64`.
- A frozen value and a plain one are the same `Json`, so an error text shows a frozen array as a list, not as a tuple.
  The texts of `refinement` show Python's tuples and `FrozenDict`s, because answers commit to them.
- `lower` and `casefold` follow the Unicode version of the Rust release. Python 3.12 has Unicode 15, and leaves the
  capital letters that came later as they are. A capital sigma before U+0295 or U+1171E, or after them at the end of a
  word, becomes another small sigma, because Unicode 16 changed what those two characters are.
- A `MarketEvent` holds only an action whose fields all have their form, and `EventAction::from_json` gives the reason
  for one that does not. Python's holds any action, and only `parse_market_event` checks it.
- `MarketStateViolationCode` leaves out the codes that Rust's types rule out, most of those of invalid terms, which
  cannot be constructed, and `terminal_retains_escrow`, which Python declares and never reports.
- An adapter profile may name times from 2^64 on, and ids that are no texts. No `BountyState` holds them, so
  `refinement::market_adapter` keeps the reference's refusal in their place. Python also makes a verifier statement
  about such a state. Rust returns an error, and no accepted command leads to one.
- `refinement::profile` takes the contents of the source files that a manifest names. Finding them is left to a shell.
  The manifest and the binding name Python's files and Python's adapter. This crate has no identity of its own yet.
- The program's help and its errors about arguments are in other words. An argument that begins with `-` and is no
  number needs `=`, as in `--schema=-x`. `-1e5` and `-1.` are numbers here. A last `--` is accepted. After an unknown
  option, `--help` does not help.
- Only paths may be other than UTF-8, and only those that go into no JSON: Python's importer then writes a receipt of a
  failure. A text on the standard input has to be UTF-8. Python reads others if its locale is `C` or `C.UTF-8`.
- An error of another class than `ValueError` and `OSError` ends the program with its message, not with a traceback.
- A standard stream that is closed counts as an empty file. An output that nobody reads ends the program with exit
  code 1, not 120.
- A path that begins with two slashes is shown with one.
- `plan-checks` and `bundle export` take refs that an option stands between. Python's parser refuses the later ones.
  `--pad` can also stand between `adapter`, `ipfs` and what follows.
