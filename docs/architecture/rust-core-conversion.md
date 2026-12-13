# Moving PopperPad's functional core to Rust

Rust owns each migrated decision. A shell may collect evidence, ask the user
for consent, read a clock, acquire a database lock, sign a prepared record
and perform the exact returned effects. It must never decide an outcome by
itself. A Python binding is an adapter. Keep independent old behavior
available to tests during each change of authority.

## What is being converted

The [baseline](https://github.com/TheDarkLightX/PopperPad/tree/800fababe73c9bd71764786ec4dbbcdc055012b1/rust)
contains `popperpad-core`. Its public API includes integer canonical JSON,
domain hashes, checked amounts, a decision type and a commitment summary.
The Rust vector tool outside that directory is a development dependency.
The package still exposes two Python entry points. At that revision
`src/popperpad` contains 62 Python files including 20 under `core`.

The [peer baseline](https://github.com/TheDarkLightX/PopperPad/tree/8a8f73cf14f93f0379c622978385e20b9ce2dd15)
is 56 commits ahead. It has 104 Python files there, including 30 under
`core` and 24 under `peer`. Both revisions have the same
`rust/popperpad-core` tree, `c77829d2e74c5bcd52c212bd42b13dcb870e3a53`.
The peer branch also has a separate Rust bundle reader covering read-only
checks, provenance, signed evidence and a restricted local Lean replay.
Reuse both crates. Preserve the reader's independence from publication.
File counts locate the work. They cannot measure how much authority moved.

## Which callers use Rust

The installed check engine uses the Rust evidence decision and recipe
filter. The foreground Peershare worker uses the Rust poll state machine.
The original provider journal uses the Rust service effect in its existing
transaction. The Python implementation of each rule remains pinned as an
independent reference. The team worker still uses its source-locked gate.
Probe collection, signature checks, key custody, transaction locking and
actual delivery remain in their previous locations.

The [native binding](../../rust/popperpad-python/src/lib.rs) converts
values in process. It has no networking, payment or database API. A
missing extension or unexpected transition is an error. Rebuild the
package after changing its Rust dependencies. The lockfile lives with
the binding, outside the portable kernel. To check a freshly installed
wheel in the active Python environment, run the following command.

```sh
PYO3_PYTHON="$(command -v python)" cargo test --locked \
  --manifest-path rust/popperpad-python/Cargo.toml --test installed
```

## Order of conversion

Every name below refers to a module in `src/popperpad/core`. The module
`__init__` is the public export surface. Audit shell call sites for
additional decisions when each family moves. A Rust implementation earns a
separate status from an installed caller using it.

| Family in dependency order | Existing modules | What must match before the switch |
| --- | --- | --- |
| Shared values and publication | `values`, `result`, `codec`, `commit`, `outbox` | Integer bounds, rejects including precedence, accepted and committed failures, exact v1 read and v2 write bytes, command, receipt, pre/post roots, footprint, intent order and retry identity |
| Scientific checks | `check`, `recipe`, `evidence`, `verifier`, `verifier_receipts` | Empty and mixed categories for both intents, neutral recipes, exact statement, trusted key policy and pinned local replay. Preserve result classification when tools are absent |
| Worker and provider decisions | `peer_control`, `peer_board` | Missing probes, two fresh polls, sticky stop, sole or explicit provider, original grant, exact ticket, replay before affordability, positive new charge, receipt and journal effects |
| Local work selection | `peershare`, `peer_plan`, `peer_pool` | Tie order, forced turns, short capacity, dedicated jobs, weighted prefixes at every cap, cover and price certificates, floor shares and retained dust |
| Authenticated facts | `peer_codec`, `peer_reader`, `rank`, `peer_receipt`, `imports` | Canonical bounded bytes, signature domain, complete search coverage, content references, quarantined claims, acceptance and rejection order. Cross-check the existing Rust reader |
| Leases, work and accounting | `peer_exchange`, `mechanism`, `market`, `market_invariants` | Exact balances and effects for offer, claim, cancellation, expiry, revocation, settlement, challenges, concurrent retries and both replay versions |
| Discovery and planning | `graph`, `provenance`, `robust_prefix`, `experiment_plan` | Graph snapshots and ordering, regret witnesses, first check and refusal reasons. Compare to the existing Rust provenance implementation |
| External protocol | `adapter_protocol` | Typed framing, duplicate keys, oversized records, CRLF across chunks, malformed input recovery, schema and source binding, exact post-state and read-only replies |

Start with the small complete rules in scientific checks and worker and
provider decisions. They take only values and can move without replacing a
file format, an identity or the journal. Migrate the planner behind the same
boundary. Extend the existing commitment kernel before switching durable
publication, authenticated imports or the larger markets. Rebuild and verify
the bounded refinement source manifest whenever its bound inputs change.

## Converting one decision

1. Pin its working revision, independent reference and callers. Write the
   successful cases, refused cases, failure precedence, exact outputs, costs,
   assumptions and a wrong alternative before comparing implementations.
2. Describe the complete decision relation. For small finite decisions,
   use ZenoFCIS synthesis and store its Rust output unedited. For a wide
   domain, derive sufficient facts, prove the reduction and reconstruct
   exact amounts in checked Rust. A sampled range cannot replace a proof
   about a larger range. For search and graph algorithms, compare complete
   outputs with an independent implementation and check the returned
   certificate. Nexus may propose decompositions. The checker decides.
3. Keep authentication and journal facts local. Pass owned, validated inputs
   into the kernel. Return a typed result. A decoding error, a business
   refusal and a broken kernel contract must remain distinguishable.
4. Reproduce generated bytes, verify the Rust target, check Lean theorems,
   compare old and new results on fresh inputs and force a known drift.
   Include invalid inputs and compare every resulting receipt and ordered
   effect before touching live state. Measure runtime, conversion overhead
   and peak memory separately. Use single-call and batch workloads.
5. Route one real caller through Rust. Build the installed package in clean
   Linux and macOS jobs. Recheck old pads, the old commands, fresh journals,
   restart, rollback and delivery after a missing publication. No silent
   fallback on a native error. A shadow run gets no effects. Keep one writer
   on the original disk and one producer of public records.
6. If behavior changes, stop rollout, preserve the fixture, and return to
   the previously pinned build on the same journal. Never copy private
   spending state or replay an effect merely to compare implementations.
   Remove reference code only after all consumers and replay paths migrate.

## The first three contracts

| Contract | Complete finite input | Product result |
| --- | --- | --- |
| [service](../../rust/popperpad-core/contracts/service.json) | Original journal, prior ticket, verified input, spent within limit, positive price, total affordable. All 64 combinations | Refusal, replay, or charge. Only the last increases spent |
| [gate](../../rust/popperpad-core/contracts/gate.json) | Four reachable states, disabled or paused or enabled, live generation and positive clear reading. All 48 combinations | Hold, one clear poll, ready or stopped |
| [verdict](../../rust/popperpad-core/contracts/verdict.json) | Two intents times presence of pass, fail and inconclusive. All 16 combinations | Inconclusive, pass or fail |

The service kernel checks 0 ≤ credit, spent ≤ 2^53 − 1 and
0 ≤ price ≤ 2^32. It checks the sum before projecting the facts. A repeated,
authenticated, previously committed request returns the saved outcome even
when no credit remains. An invalid journal never gains authority through a
replay. The [Lean projection](../../formal/KernelProjection.lean) connects
this reduction to [the original accounting model](../../formal/PeerGrant.lean).
The model assumes valid observations, one serialized original journal and
no fork. It cannot authenticate those observations or prove a disk write.

## Reproduction

Use a build host with the machine's resource guards. Give each run a fresh,
absolute output path. The branch CI pins ZenoFCIS 2.8.0 and Lean 4.30.0.

```sh
cargo test --manifest-path rust/popperpad-core/Cargo.toml --all-targets
bash tools/verify-rust-core.sh synth "$ZENO_FCIS" "$EVIDENCE/synth"
bash tools/verify-rust-core.sh lean "$LEAN" "$EVIDENCE/lean"
```

The first replay regenerates each Rust source from its contract, compares
the exact file, runs the ZenoFCIS checker and exercises a modified artifact.
The second replay constrains the Rust executable's output to three numeric
lists. Lean checks the resulting equalities by kernel reduction. A changed
refusal must fail. This connects finite output values to the model. It leaves
compilation, the binding, shell input validation, actual probe readings,
liveness and atomic persistence as distinct obligations.

A paid decision remains a promise by one specific provider. Free checking
requires no grant. A provider's spent counter cannot settle another provider's
debt. A global transferable currency, routing and storage guarantees each
need a separate design and approval.
