# PopperPad

PopperPad is building a **contributor-owned research marketplace** where humans
and AI agents can earn rewards for producing, verifying, and improving knowledge.
The goal is to pay for useful contributions, including proofs, counterexamples,
reproductions and intermediate discoveries, rather than only the final winner.

The foundation is scientific memory: an append-only, falsification-first knowledge
ledger for hypotheses, recipes, evidence, counterexamples, artifacts, and typed
relationships between claims. Contributor ownership and funded reward settlement
are the intended economic model, not a production service today.

## Our mission: open science, equal opportunity

> The opportunity to contribute to science should not depend on who you know,
> how much money you have, or which institution will let you in. Let evidence
> determine the merit of the contribution, not the status of its author.

PopperPad aims to let anyone begin meaningful research, build on others' work,
and earn recognition through verifiable contributions. Equal opportunity does
not guarantee equal outcomes: scarce resources have real costs, and scientific
claims must withstand rigorous scrutiny. The goal is to make participation and
criteria for rewards as open, transparent, and predictable as possible, without
requiring approval from a powerful gatekeeper merely to contribute.

> [!WARNING]
> **Public alpha: run only recipes and bundles you have written or audited.**
> Recipe execution currently invokes host subprocesses and is not an operating-system
> sandbox. A temporary working directory does not prevent filesystem access, network
> access, environment-secret access, or uncontrolled child processes. Do not execute
> untrusted third-party recipes. Hostile bundle import is fail-closed for canonical
> decoding, hash and signature authentication, verifier-receipt policy, truth quarantine,
> and atomic publication. Deployments must still supply and govern their own trusted keys,
> verified adapter provenance, anchor-finality policy, and availability infrastructure.
> Automated bounty settlement is not a production security boundary yet.

It is designed to be:
- **Offline-first**: local directory, no services required.
- **Fail-closed**: “verdicts” are derived from replayable evidence, not asserted.
- **Tool-optional**: checks can use standard CLIs (`z3`, `cvc5`, `lean`, etc.) when available; missing tools produce `SKIP` evidence.
- **Graph-native**: knowledge is a typed multigraph over immutable (content-addressed) objects.

## Model (3 layers)

1. **CAS / Merkle objects**: immutable objects addressed by `sha256:<hex>` of canonical bytes.
2. **Append-only log**: JSONL event log chained by `prev_record_hash`.
3. **Derived semantic graph**: nodes + typed edges + evidence bundles; KRR happens by querying this graph and replaying evidence.

## Key ideas

- Agents record **hypotheses** with explicit **check recipes**.
- Running a recipe emits an **evidence object** (stdout/stderr + captured artifacts + pass/fail/skip).
- Verifiers such as Lean, Z3, replay harnesses, fuzzers, or benchmark runners
  decide scoped check results. PopperPad stores those proof-carrying results and
  derives “supported / falsified / disputed” graph status from them.
- Cross-domain transfer is represented by first-class **semantic edges** tagged with `≅/↦/⊑/⊒/~` plus explicit proof/check obligations.

## Scientific memory

PopperPad does not make claims true. It stores the knowledge of verifier-checked
truths, refutations, reproductions, skips, and disputes. It preserves the
evidence needed to ask:

- what exactly was claimed;
- how the claim can be checked;
- what evidence supports or refutes it;
- which context, toolchain, dataset, or harness produced the evidence;
- which newer claim supersedes or narrows an older claim;
- who or what attested to the result.

The core discipline is local-first and append-only. Users can keep private pads,
mirror public pads, or import remote evidence while applying their own trust
policy.

## The compute commons

```bash
popperpad play --demo
```

`popperpad play` opens a pond in your browser where people swap computer time and play fair games that settle small
pieces of open problems: checking a frontier together, sealed record runs, proofs against counterexamples, and contests
between programs where everybody gets the same number of steps. There is no account, no coin and no server to trust.
Every computer works out who is owed what from the same signed lines. See [The commons](docs/commons/README.md), its
[economics](docs/commons/economics.md), its [architecture](docs/commons/architecture.md) and the
[fairness models](docs/commons/fairness-models.md).

## Local signed market

`popperpad market` records bounties, submissions, verdicts, challenges and
settlements as signed events in a pad. Anyone with a copy of the pad can replay them
and get the same result. It holds no money and needs no chain. See
[Local signed market](docs/local-market.md).

## Sharing parts of a pad

`popperpad bundle` exports a claim, a bounty or a whole pad with everything a reader
needs to check it. `popperpad adapter ipfs` publishes such a bundle through your own
IPFS node and fetches one back. An import always needs a root or a public key that you
trust. See [Bundles](docs/bundles.md).

## Decentralization and falsification markets

PopperPad can grow from a local scientific-memory tool into decentralized
scientific infrastructure. The recommended path is:

1. keep PopperPad objects content-addressed and locally verifiable;
2. publish bundles to IPFS or other content-addressed storage;
3. anchor bundle roots on Tau Net, EVM chains, Bitcoin timestamping layers,
   Solana, Cosmos, Substrate chains, Arweave, Filecoin, and other immutable
   substrates through adapters;
4. use token or credit fuel immediately for real network costs: storage,
   compute, model calls, verifier runs, indexing, and agent labor;
5. add smart-contract escrow for bounties, bonds, challenge windows, and
   settlement events;
6. introduce a native PopperPad token only if the epistemic-work economy grows
   enough to need its own monetary policy.

The token, chain, and Pad must not decide truth by themselves. Verifiers decide
scoped check results. PopperPad stores the resulting knowledge and derives graph
status from verifier evidence, context, recipes, signatures, and local trust
policy.

Design specs:

- [The compute commons](docs/commons/README.md)
- [Falsification market](docs/falsification-market.md)
- [Local signed market](docs/local-market.md)
- [Bundles](docs/bundles.md)
- [Algorithmic game theory decentralization](docs/algorithmic-game-theory-decentralization.md)
- [Token fuel economics](docs/token-fuel-economics.md)
- [Gamification economics](docs/gamification-economics.md)
- [Decentralized adapter](docs/decentralized-adapter-spec.md)
- [IPFS adapter](docs/ipfs-adapter-spec.md)
- [Blockchain anchor adapter](docs/blockchain-anchor-spec.md)
- [Chain adapter matrix](docs/chain-adapter-matrix.md)
- [Tau Net adapter](docs/tau-net-adapter-spec.md)
- [Strict FCIS architecture](docs/architecture/strict-fcis.md)
- [Hostile bundle import FCIS boundary](docs/architecture/hostile-import-fcis.md)

## Recipe capabilities (v1)

`popperpad/recipe/v1` supports:
- Tool-optional execution via `requires` / `requires_paths` (missing tools ⇒ `SKIP` evidence).
- Input materialization via `files` and optional `stdin` (`ref`/`text`/`binding`).
- Expectations beyond exit codes: `stdout_contains`, `stderr_contains`, `*_not_contains`, `*_regex`, `files_exist`, `files_not_exist`.
- Artifact capture via `capture_paths` and named `artifacts` (per-artifact `max_bytes`, plus `max_capture_bytes` default).

Evidence records include captured blob refs plus run metadata (argv, duration, toolchain hashes, truncation flags).

The first `max_output_bytes` of each output stream are kept (64 KiB unless the recipe says otherwise). If a stream was cut
and the rest could still decide an expectation, the result is `ERROR`: a missed text may have come later, and a pattern
always needs the whole stream. Raise `max_output_bytes` for such a recipe.

## CLI (MVP)

Install (editable):

```bash
pip install -e .[dev]
```

Run the bounded FCIS JSONL adapter (one canonical request and response per
line):

```bash
python -m popperpad.shells.data_adapter_jsonl
```

Codex skills (optional):

- Skill folders live under `skills/` (`popperpad-core`, `popperpad-commons`, `popperpad-formal-tools`).
- Install by copying/symlinking into `$CODEX_HOME/skills/` (or your agent framework’s skills directory).

Create a pad:

```bash
popperpad init --pad ./pad
```

Add objects:

```bash
popperpad add --pad ./pad --json hypothesis.json
popperpad add --pad ./pad --json recipe.json
```

Run checks:

```bash
popperpad prove  --pad ./pad <hypothesis_ref> --context <context_ref>
popperpad refute --pad ./pad <hypothesis_ref> --context <context_ref>
```

`prove` passes only if every support recipe passes. If one was skipped, timed out or
broke, and none failed, the verdict is `INCONCLUSIVE`. `refute` passes as soon as one recipe refutes.
Both exit with 0 only for `PASS`.

Inspect:

```bash
popperpad status  --pad ./pad <hypothesis_ref> --context <context_ref>
popperpad doctor  --pad ./pad
popperpad checkpoint --pad ./pad
popperpad --pad ./pad gamification-leaderboard --point-kind xp
```

Explain a status and plan the next checks (read-only; nothing is run or recorded):

```bash
popperpad provenance  --pad ./pad <hypothesis_ref> --context <context_ref>
popperpad plan-checks --pad ./pad <hypothesis_ref>... --context <context_ref> --regret-budget 1
```

`provenance` lists each reason the status counts (an edge with one admitting evidence
record) and, for each of edge, evidence, recipe and source, the least number of items whose
removal would change the status. A count of one is a single point of failure: for example,
two passing runs of the same recipe still rest on one verification method. `plan-checks`
treats each unknown hypothesis as true in some worlds and false in others, and picks the
check whose worst-case extra cost over every world's best plan is least. See
[provenance and check planning](docs/architecture/provenance-and-check-planning.md).

Discover papers for later review through the bounded Kurate adapter:

```bash
popperpad kurate-discover --pad ./pad \
  --search "symmetric projection operator" \
  --category math.AG \
  --sort-key novelty \
  --limit 8
```

Kurate results enter the Pad as `research-discovery/candidate/v1` objects with
`authority="triage_only"`. They are not hypotheses, evidence, or graph edges,
so they cannot support, refute, or otherwise change a hypothesis status. The
same atomic commit stores a batch receipt and the exact response bytes. Network
failure or upstream schema drift records an `UNKNOWN` discovery-failure object
instead of silently producing candidates. See
[the Kurate adapter boundary](docs/kurate-discovery-adapter.md).

Import a reproducible citracer graph or MOSAIC search envelope:

```bash
popperpad literature-import --pad ./pad --provider citracer --input trace.json
popperpad literature-import --pad ./pad --provider mosaic --input search.json
```

These imports use separate literature-candidate, relation, batch, and failure
schemas. They preserve the exact input bytes and MOSAIC partial-source errors,
but remain outside the hypothesis and truth-evidence authority path. See
[the literature import boundary](docs/literature-import-adapter.md).

Fleet coordinators can call `popperpad-literature-importer` instead. It binds
the exact frozen export hash to a
`codex-fleet-literature-import-receipt/v1` file and returns the PopperPad
commit, batch, blob, candidate, and relation references. The receipt remains
`triage_only`.

Blobs (large artifacts):

```bash
popperpad blob-put --pad ./pad --path ./artifact.bin --media-type application/octet-stream
popperpad blob-get --pad ./pad sha256:... --out ./artifact.bin
```

Transfer:

```bash
popperpad transfer-paths --pad ./pad --from <domain_ref> --to <domain_ref> --max-depth 4
```

## Schemas

JSON Schemas live under `schemas/v1/` (no runtime dependency on `jsonschema`).

## License

PopperPad's original source code, schemas, and documentation are available under the [MIT License](LICENSE). Commercial and noncommercial use are both permitted under its terms.

Third-party dependencies, imported datasets, evidence bundles, and user-contributed research records retain their own copyrights and license terms. This repository license does not override those rights.

The MIT license does not require purchasing tokens or credits. Optional payments, bounties, storage, indexing, and verification services are independent of the right to use and modify the open-source code. Economic incentives must not determine scientific validity; the evidence and verifier checks do that.
