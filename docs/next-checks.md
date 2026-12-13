# Find the next useful check

Suppose two open hypotheses each have a one-second support check. The
second also has a three-second refuter. With room for two commands and
three seconds of declared timeouts, the best plan covers both hypotheses.
At four seconds it switches the second check to the refuter.

## Try it

From a checkout with the normal PopperPad CLI installed, build the Rust
planner. Make sure Cargo's bin directory is on your PATH.

```sh
cargo install --path rust/popperpad-core --bin popperpad-next-core
popperpad next --pad ./pad --limit 2 --budget-ms 3000
```

The preview shows the commands and combined timeout. If more budget would
help under the same command limit, it shows the **smallest** such cap.

```text
2 proposed · 2000 ms combined timeout
…
Next budget · --budget-ms 4000 · hypotheses 2 · refutations 1
```

- Omit `--limit` to see one command. The range is 1 to 32.
- Omit `--budget-ms` for no cutoff. Zero shows only the current situation
  and the first useful budget. Timeout sums are effort estimates. They
  cannot bound wall time, startup or work outside the recipe runner.
- Add `--inspect` to read all selected recipes. These can contain private
  inline data. Only run a displayed command after reviewing and trusting
  every recipe. The runner can execute programs on this machine.
- Use `--context REF` to choose a recorded context for unbound claims and
  those bound there. By default each claim uses its own context. A null
  context considers only unscoped observations.
- Use `--challenge` to consider untried refuters of supported claims.
  Disputes always go to review. Falsified claims are closed.
- Use `--json` for the log head, scopes, both command groups, reasons,
  prior evidence, edge references, proposed argument arrays and the exact
  number of tied plans as a decimal string.

In `popperpad tui --pad ./pad`, press **n** for a preview, **i** for
recipe details, **r** for a fresh snapshot and **Esc** to go back.
Inspecting details keeps the same snapshot. Refresh after a check or a
concurrent edit. There is no execution key.

## How the core decides

The shell runs the existing integrity checks, projects the logical log
and supplies the recipe parser's results. The Rust process receives
references and decision inputs. It has no reason to read the pad, open
recipe paths or launch tools. The preview fails if the log head changes
during inspection. The request limit is 16 MiB. Each recipe timeout must
fit a positive u64 and the optional command budget must fit a u128.

Rust groups all distinct matching recipes in execution order. A neutral
recipe never counts. A previous check of any member, including a failure
or skip, holds that whole group for inspection. Only a passing result
linked through an admissible edge can contribute to the scoped status.
The planner excludes quarantined-only objects and holds any group that
would also execute a quarantined recipe. An independent local publication
of the same bytes can admit them later.

The objective is to cover more distinct hypotheses, then try more
refutations, then minimize total timeout. Each claim contributes at most
one command. Equal optima are counted exactly and displayed in reference
order, with refute before prove before skip. The existing `plan-checks`
answers a separate question about regret over possible worlds.

The chart keeps one minimum cost per pair of command and refutation
counts. A cheaper prefix with the same counts can always take the same
suffix. Equal-cost prefixes contribute their counts and the earliest
witness. The chart also retains unaffordable cells to calculate the next
useful budget. Its dimensions depend on the command limit, independently
of the number of milliseconds.

## Verification

The SiftProve search compared 36 policies on synthetic cases. On 256
held-out decisions, the exact chart reached the stated objective 256 times,
refutation-first reached it 243 times and the best tested PID variant
reached it 224 times. The latter adjusted a refutation premium using
previous coverage shortfalls. An independent Nexus recurrence matched
the oracle on a 16-case subset in three modes. These comparisons measure
the stated objective. They cannot predict which recipes will succeed or
how much scientific value a check will add.

The Rust binary was replayed on the same 256 cases, including 76 ties.
With the binary on PATH, `python -m pytest -q tests/test_next_checks.py`
replays the exact selections, counts and witnesses against brute force.
These cases are a regression set for the port. The earlier controller
comparison used the research harness.

The crate includes the ZenoFCIS contracts for [recommendations](../rust/popperpad-core/policy/next.json)
and [check aggregation](../rust/popperpad-core/policy/check.json) and their
generated Rust targets. ZenoFCIS 2.7.0 with Rust 1.97.1 can
recompute the artifact set and replay the finite function.

```sh
cd rust/popperpad-core
for name in check next
do
  zeno-fcis --no-kb synth run "policy/$name.json" --target rust --out "policy/$name" --check
  zeno-fcis --no-kb synth verify "policy/$name.json" --target rust --out "policy/$name" \
    --tool "$(rustup which --toolchain 1.97.1 rustc)"
done
cargo test --all-targets
```

The recommendation relation covers 192 input tuples and the check summary
covers 16. Independent Rust tests check both outputs of the recommendation
rule and compare 10,752 small optimization cases with full enumeration,
including ties, witness order and budget changes.

From the repository root, run `lean -j1 formal/NextChecks.lean` with
Lean 4.30.0 for the proof that strictly more expensive prefixes can be
pruned in the additive model. It also shows that the set of budgets
permitting a better pair of counts is unchanged under pruning. The proof
concerns the mathematical recurrence. The projection, generated code,
count compression and runner require their own checks.
