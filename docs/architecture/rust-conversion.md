# Moving PopperPad's functional core to Rust

The target is one Rust library that decides what each command means. A shell
reads files, supplies observations, executes authorized effects and presents
results. A Python shell can stay in service throughout the conversion. Moving
the shell to Rust comes last and should require no new decision code.

## Starting point and first release boundary

At [800fabab](https://github.com/TheDarkLightX/PopperPad/tree/800fababe73c9bd71764786ec4dbbcdc055012b1/rust)
the Rust crate already implements canonical integer JSON, domain-separated
hashes, exact amounts and commit planning. The installed CLI and TUI and the
20 Python files in `src/popperpad/core` remain the reference for existing
commands. The separate peer-compute branch has a Rust bundle reader. Before
integrating that branch, compare its status and provenance semantics against
the same fixtures and reuse compatible code.

This branch adds a [read-only first slice](../next-checks.md). The shell
validates the log, reads the objects and calls the current recipe parser.
Rust receives one typed projection, selects admissible evidence in the requested
context, groups whole commands, ranks them and reports ties and budget changes.
It can neither run a recipe nor publish a result. The crate also ports
recipe matching and check summary aggregation. Existing `status`,
`plan-checks`, runners and commit paths retain their behavior.

## Conversion order

Each row can ship separately after the checks in that row. A missing golden
case or differing decision keeps the existing command on its reference path.

| Step | Move into Rust | Acceptance evidence |
| --- | --- | --- |
| 1. Shared contracts | Finish `codec`, `values`, `result` and schema validation. Version the wire envelope, names, refusal codes and limits. | Replay `vectors/fcis-v1.json` and `fcis-v2.json` in both languages. Compare exact bytes, integers, domain tags, bad fields and rejection order. Preserve legacy finite-float object bytes separately from the integer-only commitment codec. |
| 2. Graph and plans | Extract shared admission from `next` for `graph` and `provenance`. Migrate `robust_prefix` and `experiment_plan` independently. | Differential tests on every support/refutation combination, accepted recipes, duplicate evidence, quarantined imports and transfer obligations. Compare complete derivations, cuts, ties, regret and witnesses. Preserve the broad status query's wildcard and the preview's exact null context. Replay `zeno_adp_0_8_0.json`. |
| 3. One check | Connect the Rust `check` summary to the runner after parity review. Port `recipe` and `evidence`. Split an immutable execution plan from classification of the runner's observation. | Exhaust the finite summary and mode rules. Replay fixtures for missing tools, invalid paths, repeated recipes, regex expectations, partial outputs and capture limits. Compare ordered evidence, edges and object refs. Run a fixture once and feed its observation to both cores. |
| 4. Trust and imports | Port `verifier`, `verifier_receipts`, `imports` and adapter admission. Pass original bytes, explicit context and the selected trust policy. | Replay signature and receipt vectors, wrong scope, stale policy and quarantined bundles. Compare the complete refusal or admitted object set. The host still chooses trusted keys and supplies authenticated context. |
| 5. Durable decisions | Finish `commit` including record and bundle validation and prevalidated bytes. Port `outbox`, replay and acknowledgement checks. | Compare record bytes, head, replay ID, effect IDs, order and receipt. Reopen old pads in both directions. Test stale heads, interrupted writes, duplicate delivery and acknowledgement replay on disposable pads. Only one writer may publish. |
| 6. Remaining policies | Move `mechanism`, `market`, `market_invariants`, `adapter_protocol` and the finite refinement profile. Move discovery, dashboard and reward decisions that still live outside the core. | Rebuild source-bound profile manifests at the reviewed revision. Replay the market enumerator, transition and invariant tests, budget and arithmetic boundaries, and adapter response commitments. Keep literature imports triage-only. |
| 7. Shell and distribution | Package the core with the CLI. Retain the same typed interface for Python or native clients. Migrate CAS, log, index, doctor, adapters, runner, CLI and TUI in that order if an all-Rust distribution is needed. | Replay existing CLI transcripts, exit codes, JSONL adapters, offline sessions and keyboard flows on fresh and historical pads. Build and run a clean installation without Python before claiming a Rust-only distribution. |

Step 2 also provides the indexes needed for the proposed
[hypothesis networks](hypothesis-networks.md). Build the first network
view as a derived, read-only query. Keep model proposals separate from
the graph used for status and from the planner's trusted inputs.

## How to move a decision

1. Freeze examples and failures against a pinned Python revision. Write the
   input domain, exact output, reject precedence, successor state and ordered
   effects. Keep a test fixture in which changing one field changes the result.
2. For finite relations use ZenoFCIS to synthesize a Rust target. Retain the
   problem and generated artifacts. Run `synth run --check` and `synth verify`
   on the exact target and independently enumerate the relationship between
   the original observations and the typed inputs. For instance, check
   aggregation needs intent and the presence of pass, fail and inconclusive
   results, including the empty set. Prove that folding the list into those
   bits preserves the result before switching callers.
3. Keep variable-length, cryptographic and full-width operations in typed
   Rust with explicit refusal behavior. Use differential tests, independent
   enumerators and Lean for the relevant invariants. Never narrow a real
   domain to satisfy a synthesis limit. Keep the finite classifier's result
   separate from the evidence for its input projection and consumers.
4. Compare both cores on the same immutable envelope in a read-only run.
   Record exact revisions and minimize mismatches into regression tests.
   Switch one command only after reviewing the full diff. During the transition
   rollback means selecting the previous reader or compatible writer at a
   known head. Never re-execute an effect to compare implementations.
5. For any future ZenoFCIS-managed publication, bind the original schema,
   program, laws and envelopes through its library. The durable shell may
   commit only an admitted publication at the expected head. A finite
   synthesis result cannot authorize a write.

The functional conversion is complete when every existing command's decision
and effect plan comes from Rust, the remaining Python code only handles IO or
presentation, and the parity suite can run against a frozen reference without
shipping that reference in the decision path. Track shell retirement separately.
