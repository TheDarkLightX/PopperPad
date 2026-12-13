# Peer compute boundaries

The [operator guide](../peer-compute.md) covers enrollment, work, receipts
and recovery. This profile is experimental and opt-in. No public enrollment,
billing service, general-purpose remote recipes or background worker is provided.

For the independent offline exchange, alternatives to a team issuer,
and proof assumptions see [the decentralization plan](decentralized-compute.md).

## What decides

| Decision | Pure code | Shell responsibility |
| --- | --- | --- |
| What was signed | `core/peer_codec.py`, `core/rank.py` | Bound frames and pin the issuer's Ed25519 key before sending application bytes over TLS 1.3. |
| Is a result exact | `core/peer_reader.py`, `core/rank.py` | Load content by hash, export or quarantine the checked record. A separate Rust reader checks the same two profiles. |
| Is the transition allowed | `core/peer_exchange.py` | Acquire the coherent prefix and issuer time, persist one command, its receipt and a digest of its precise write set. |
| Which jobs could fit | `core/peer_plan.py` | Supply signed offers and local capacities. The plan has no execution or accounting authority. |
| May another chunk run | `core/peer_control.py` | Read local controls, sensors, time and current grant, then pass one permit on an anonymous pipe. |
| What did an issuer acknowledge | `core/peer_receipt.py` | Save the exact bytes before delivery and persist the signed reply bound to a fresh challenge. |

A published order includes a signed problem, a price, a mode and any named
worker. Its job ID commits to the complete signed publication. The actor
signs a claim with local caps. A lease binds a specific consent digest, worker,
attempt, writer epoch and role generation. A separate start is required.
Release, cancellation, expiry and completion recheck applicable preconditions.
The issuer verifies the answer before atomically updating the job and accounts.
A repeated identical command returns its earlier receipt. A signed nonce cannot
be reused for a different payload. Retry with the original issuer after a
timeout. Treat unconfirmed replies as ambiguous.

Each issuer owns a fixed initial credit supply. For credit jobs the invariant is
available balances plus outstanding escrow equals initial supply. A team
allocation moves existing owner credits. Gifts leave balances unchanged.
Barter has one signed net position and at most one pending order per pair,
with a worker-chosen upper bound on new exposure. Accounting trusts the issuer
and its original storage. Mathematical verification is separately repeatable.
The publisher can verify a correct result without knowing how much CPU was
used. A solution earns a flat price. This mechanism cannot prove physical
effort, unique human identity or payment outside the issuer.

## Cost and recovery

The authority projection tracks balances, members, pairs, active jobs, intents
and completed answers. A serialized warm operation moves the last projection
out of the cache, rechecks the next ballot and replays only the additional
chosen slots. A failed write discards the speculative state. A new process
reconstructs from the original voters. Entries from the initial receipt-only
format retain their historical role behavior. After the first version 2
command, recovery requires version 2 entries with the transition commitment.
Use the upgraded reader going forward. The original authority profile remains
separate. Cold replay and storage grow with history. There is no compaction.

The CLI runs one voter per issuer. The underlying authority supports a fixed
2f+1 set with majority acceptance. Tests with three local stores cover a
missing voter, restarts and stale writers. This does not measure geographically
distributed failover or tolerate dishonest voters. Keep independent recent
heads to detect missing acknowledged history. Without a retained head an
operator may be unable to detect restoration of an old disk. Separate teams
can run separate issuers. Mirrors replicate checked content only.

A live set contains at most 512 orders. Topic queries scan the live set.
The planner batches up to six signed publications per request. It uses at most
64 devices and one step ceiling per device. Each eligible targeted job has
a single neighbor. Assigning one such job to that neighbor can always replace
a shared job without decreasing the number assigned. Remaining device
neighborhoods are nested by capacity. Sweep devices by increasing capacity,
taking the earliest expiry available, breaking ties by job ID.

For the certificate, let T be the largest step capacity of an unmatched device,
or zero when all are matched. Select all devices with dedicated jobs, all
other devices above T, and all shared jobs requiring at most T steps.
When the sweep left the last unmatched device, it had already exhausted
those shared jobs. Each selected vertex therefore accounts for one distinct
assignment. The independent checker considers the devices outside the
proposed cover. A shared job outside that cover exposes an uncovered edge
exactly when the largest remaining capacity reaches its step requirement.
For a targeted job, only its own device counts. An empty set of remaining
devices has no edges. The checker separately looks up both endpoints of
each assignment and checks eligibility, uniqueness and the cover size.

With D devices and J jobs, construction takes O((D+J) log(D+J)) time.
Verification takes O(D+J) expected time with hash tables. Both use O(D+J)
space. This certifies maximum cardinality on the supplied snapshot.
Time, price and fairness remain separate considerations.

Topic discovery scans the active orders. Each follow-up batch checks up to
six requested IDs against the active index in request order. It reacquires
the journal head and checks the clock, topic, membership generation and
lease at that head. One unavailable ID invalidates the whole batch. Batches
can observe different heads. Contention, expiry, membership, debt and local
controls are rechecked during actual work.

## Numeric search

The rank worker selects the predicate once per chunk. It tests every
position in the signed interval, including the suffix after a hit. The
independent reader can calculate the first matching position directly.

For a square job, test up to 128 first coordinates directly. If needed,
take one row for the target from each of the tables modulo 16, 9, 5 and 7.
A one at position a says that some b satisfies the equation modulo that
factor. Each row stores its shortest repeating pattern. An empty row
eliminates the whole search. Otherwise expand the surviving offsets in
ascending blocks, stopping before the period would exceed the first
permitted interval. The full period divides 2,520. Using fewer rows can
only add candidates to the exact integer square root test.

With every factor included, take any 2,520 consecutive positions after
the direct prefix. At most 600 reach the exact test, with a mean of 96
over the 5,040 target residues. The composite test enumerates the whole
period for every residue. This gives an upper bound of 128 + 7 × 600 =
4,328 exact tests for a full first chunk of 16,384, since the remaining
16,256 positions fit into seven periods. A first match may stop it sooner.
The Lean theorem `fewer_or_equal_roots` also covers shorter jobs, partial
filters and any first hit. It compares the exact test counts with the direct
search. Neither bound estimates filter setup time or wall time.

For two full stages of coprime widths p and q with a and b surviving
offsets, the two orders visit p + a*q or q + b*p cells per incoming
offset. Sorting by (a-1)/p gives the cheaper order for every adjacent
pair. This cost counts cells during construction. It excludes interpreter
overhead and the work remaining after a partial construction.

Apply the offsets in order to each permitted interval. Every integer
solution must survive each modular test. The exact test therefore finds
the same first pair. Even if there are no offsets the child needs a fresh
permit before advancing across another chunk. A miss on this profile
cannot earn credits. The runtime digest binds the worker source including
its tables. See the [upgrade instructions](../peer-compute.md#install-the-same-revision-on-each-machine).

## Limits and trust

- Only public integer data enters the local numeric program. The supervisor
  hashes its own installed source and runs those bytes using an isolated
  Python interpreter with closed extra descriptors, an empty environment and
  a disposable working directory. The trusted startup code establishes
  resource limits before signaling readiness. Linux uses idle scheduling
  and seccomp. macOS uses reduced priority and the system sandbox.
  On Linux the memory cap bounds total virtual address space. macOS
  [rejects limits below existing mappings](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/kern_resource.c#L1560-L1567).
  On macOS the trusted startup checks resident memory, initializes the
  deny-default sandbox and then reads [Mach task accounting](https://github.com/apple-oss-distributions/xnu/blob/main/osfmk/mach/task_info.h#L296-L312),
  subtracts peak resident use from the budget and bounds additional virtual
  mappings by the remainder. The virtual growth limit starts after sandbox
  initialization, which can reserve large mappings. The worker checks peak
  resident use again before readiness and after each chunk. Both systems
  reject an over-budget peak at exit.
  Sampling cannot guarantee an instantaneous physical memory ceiling.
  Kernel, interpreter, supervisor, local files, service and OS are trusted.
- On Linux the gate expects at least 2 GiB available memory, full memory
  pressure avg10 at most 0.10 percent, supported core/die readings of 5–53 °C,
  and auxiliary readings of 5–80 °C. macOS uses nominal thermal state and
  at least 2 GiB of free plus inactive pages. Both check external power
  for laptops. Thresholds are conservative application policy with no
  hardware safety guarantee. Local holds require two clear samples before
  resuming. There is no keyboard-idle detector.
- The child needs a new permit for each chunk of at most 16,384 candidates.
  Polling is cooperative. A pause does not retract an issued chunk.
  A liveness response must be fresh and a stopped or unreachable issuer
  cannot authorize continued work. The parent supervises time, reads
  child CPU and peak RSS through exit and checks the returned evidence.
  The network cap counts canonical application payloads, excluding TLS,
  transport overhead and other applications. An interrupted exchange can
  consume the entire reserved share. A signed completion in flight may
  already have settled when connectivity is lost.
- The server limits requests to 65,536 bytes and uses a bounded connection
  pool. IP literals, pinned keys, explicit referrals and local CIDR policy
  limit routing. A trusted network boundary is still required. Protect keys
  with OS permissions and isolate accounts. Compromised issuers, denial of
  service, key rotation, route availability and hardware attestation are
  outside this profile.

## Reproduce on a healthy host

Use the same checkout for Python and Rust. The native reader requires Rust
1.87 or later. Run in an isolated development environment on Linux.

```sh
python -m pip install -e '.[dev]'
export CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1
cargo test --locked --manifest-path rust/popperpad-bundle/Cargo.toml --all-targets
cargo build --locked --manifest-path rust/popperpad-bundle/Cargo.toml --bin popperpad-bundle
export POPPERPAD_BUNDLE_BIN="$PWD/rust/popperpad-bundle/target/debug/popperpad-bundle"
python -m pytest -q -ra tests
```

For a paired comparison, give `python tools/measure_peer.py --baseline PATH`
a trusted checkout of the earlier version. The branch runners use
`63ae4bd173338e3f137fcbb90c9e96116bcebf6f`. Seven fresh pairs alternate
run order. The tool compares output digests and reports median ratios of
previous to current process CPU and elapsed times. A ratio above one means
the current version took less time. The catalog fixture measures ordered
reads of an in-memory projection, excluding quorum, signatures and network.

Arithmetic samples compare the unfiltered loop, the deployed functions
and alternative filters on generated inputs. Every method must reproduce
the same chunk boundaries and answers. The arithmetic times include
per-request setup. Set `POPPERPAD_TEST_WORKER_MIB=128` on a compatible
healthy host to also compare two fixed jobs using each checkout's actual
isolated child. Those samples report child CPU and wall time from launch
through reaping, including supervision delays in the wall measurement.
They use synthetic permits and exclude networking and journal writes.

The comparison checks 39 permit streams byte for byte against a separate
specification. Each hosted Mac run checks the candidate at 128 MiB.
The historical program can intermittently refuse macOS sandbox startup
at that limit. For reproducible paired checks and times on hosted macOS,
the fixture additionally runs both revisions with the full test suite's
512 MiB limit. Linux pairs use 128 MiB. The log identifies both budgets.
Real workers always use the locally granted limit.

These launch-to-reap observations also cover EOF before the first
permit, EOF after one nonfinal chunk and an explicit stop after that
chunk. Each costs entry gives child CPU and elapsed nanoseconds, in
that order. Parent time outside the process call is excluded.

With an export from the guide, run
`"$POPPERPAD_BUNDLE_BIN" check-dir checked-answer/bundle checked-answer/options.json`
and compare the returned bundle root with the separately retained citation.

The tests use fresh temporary keys, loopback sockets, small numeric problems
and injected sensor samples. They include replay, budget and role changes,
charge and refund, alternate holder, wrong answer and interrupted delivery.
The planner tests compare against enumeration. With Lean 4.30.0, run
`python tools/check_peer_proofs.py "$(command -v lean)" peer-audit.json`.
It builds fresh modules with one thread, checks the theorem dependencies
and records SHA-256 digests of the source files. `PeerSearch` covers the
checker, catalog and rank scan. Its `maximum_plan` theorem shows that an
accepted matching runs at least as many jobs as any eligible matching on
the same snapshot. It assumes the structural checks on distinct endpoints
and equal cover size. `PeerSquares` proves the worker tables
retain every solution, the lifted offsets remain ordered and the same
first witness appears in every finite permit history. `PeerExchange`
covers the credit supply and one terminal effect per posted order.
`PeerBehavior` relates both search histories to those account updates.

These proofs compare valid numeric requests under the same inputs to
authorization, clocks, the exact root function and the reader. Pauses
and stops can appear anywhere in the input history. Execution time can
change which events a real worker sees. The proof does not identify the
different runtime hashes, signed orders, resource meters or wall times.
A byte comparison of unchanged control, reader and exchange sources and
the isolated worker tests provide separate implementation checks.

Run `python tools/check_peer_search.py /path/to/zeno-fcis peer-checks`
with ZenoFCIS 2.8.0 and a new output directory. It compares reference
and replacement models over every declared input, replays the receipts
and requires counterexamples for the negative controls. The cover model
has two devices, capacities 0–3, one job and four target choices. The
offer model has two entries and two requested keys, including a missing
key. It treats current eligibility as an input. The rank model compares
the decision to record a match for both operations with positions 0–7,
targets 0–8 and moduli 1–8. Four more checks read the literal filter rows
from the worker and compare every target and position residue with direct
enumeration of the second coordinate. The test suite also checks the
ordered composite table over 5,040 targets and 2,520 positions each.

Add `--baseline PATH` to compare the two trusted Python trees in fresh
interpreters, using the dependencies installed above. The programs in
`tools/peer_decisions.py` observe 3,456 verification inputs, 576 ordered
batch requests, 144 gate polls, 2,304 single rank steps and 7,200 decisions
on finishing a job. The checker extracts the original rank loop from the
pinned worker. The finish fixture starts after authentication and checks
each refusal or the expected patch, balance effects and receipt for gifts,
credits and bilateral barter. The checker records the raw tables and
module hashes, converts each table into a decision tree with shared
branches, and evaluates the encoding at every input before calling
ZenoFCIS. Every domain includes a deliberately wrong replacement.
These checks cover the encoded observations within these dimensions.

`formal/PeerOrder.zal` models finite control observations on one order.
The models do not establish
a refinement proof of the deployed Python, Rust, platform or transport stack.
