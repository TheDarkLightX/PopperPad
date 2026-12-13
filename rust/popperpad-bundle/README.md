# PopperPad bundle reader

This crate checks pinned PopperPad bundle directories and byte snapshots. It uses the existing canonical JSON and domain hashes from `popperpad-core`. Import and citation are read-only and require no account or private key. The library and executable forbid unsafe Rust.

```sh
cargo build --offline --locked --release
./target/release/popperpad-bundle check-dir /path/to/bundle
./target/release/popperpad-bundle check-dir /path/to/bundle options.json
```

The envelope result covers the canonical manifest, content root and declared payload hashes. Each claim has its own status. A receipt is shown with its verifier key, original root, statement and verification outcome. A receipt contributes no local replay. The content root and claim reference form a citation that survives a change to envelope signatures. The full envelope root pins the signed publication.

For a single [offline Lean proof](../../docs/peer-compute.md#check-a-lean-proof-without-joining-a-group),
use `popperpad-bundle check-proof ABSOLUTE_LEAN REVIEWED_TYPE < proof.txt`.
Only the proof term comes from standard input. The source and file are
limited to 4096 bytes each. The proof language allows one ASCII line with
an optional final LF, at most 256 atoms, 32 levels of parentheses and at
most 20 digits per numeral. See `public_term` for the accepted constants.
This profile requires Lean 4.30.0, Init and zero axioms. It uses a single
thread, 30 seconds per invocation and Lean's internal memory and allocation
limits. It has no access to an issuer or user account through the protocol.
Run only a locally trusted compiler in an isolated environment.

For `check-dir`, the optional JSON file contains **local settings**.
Never pass a stranger's configuration as your own. It can choose an executable.

- `expected_bundle_root` pins the full envelope.
- `offers` maps a science manifest reference to existing rank offers. The reader checks the manifest signature, predicate, output hash, binding and full ordered cover.
- `receipt_policy` maps verifier key IDs to lowercase public key hex through `verifier_keys` and accepts explicitly listed versions, policy hashes and toolchain hashes. Opaque claims remain provisional after receipt authentication.
- `lean` sets an absolute Lean 4.30.0 executable path in `binary`, a positive `timeout_ms`, and the `reviewed_statements` hashes of Init type terms reviewed by the local operator. `proofs` maps manifests to proof terms keyed by `claim` for a single assertion or by name for a lemma graph. The native reader checks the pinned wrapper and an axiom census. Proofs without a local replay have provisional status.

A portable caller passes canonical manifest bytes and fetches named dependencies into `Bundle`. `Bundle::fetch` verifies bytes before adding them to the cache. The `request` command takes the same input as one JSON object with `manifest_hex`, optional `expected_bundle_root`, `payloads` mapping references to hex bytes, and optional `offers` and `receipt_policy`. The Wasm library exposes this byte-snapshot check. The exact `provenance` projection consumes a supplied graph snapshot independently of the reader's claim verdict.

The native directory entry point uses Unix no-follow directory handles. Other environments can supply manifest and payload bytes through the library. Contents of unrelated directory files are outside the import. The crate makes no network requests or ledger writes.
