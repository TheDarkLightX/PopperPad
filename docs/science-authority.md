# Exact jobs and the team write authority

`Science` turns a checked job specification into an Ed25519-signed manifest in
a `ContentAddressedStore`. Configure the local verifier with the team scope,
trusted manifest author keys, and a pinned `LeanReplay` when checking proofs.
The manifest commits to the canonical specification and checker profile.

| Job kind | Specification and evidence |
| --- | --- |
| `compute`, `counterexample` | A question, natural-number half-open domain, runtime ID, `ordered-cover` combine rule, and the `equals` or `mod-equals` predicate. An offer makes a claim about its checked prefix. Exact replay returns the least satisfying rank or checked absence on that prefix. |
| `lean-proof` | The type source and hash, Lean version and commit, Mathlib revision or explicit absence, and a sorted axiom allowlist. The local verifier replays a submitted term in fresh Lean and checks its transitive axiom census. The supplied adapter supports trusted Lean Init with named terms, applications, numerals, and parentheses. |
| `lemma-graph` | Named proof statements with an acyclic dependency graph. Accepted prerequisites are supplied as named Lean theorems when a candidate proof depends on them. Rewards follow accepted lemma slots. |
| `raw-recipe` | A CAS reference to a recipe. It uses the existing recipe path and carries no exact finite-search semantics. |

For example, a target-rank job can ask for rank 7 in `[0,10)`. A checked offer
for `[0,4)` can show absence on that slice. If a job completes `[4,10)` with
rank 7, the aggregate returns 7. A terminal absence requires exact coverage
of every rank in the manifest. The runtime field binds the declared profile.
Actual worker enrollment and runtime attestation are operational concerns.

`Science.pull` returns an ordinary partition. `Science.verify_rank` checks
a claimed interval or prefix. `Science.combine` derives an aggregate from
an exact, ordered cover. Use `Authority.materialize` to reconstruct the
admitted manifest and immutable verified evidence in CAS from the journal.

## Local application integration

Initialize each full replica once with `Site.initialize`. Keep its immutable
disk incarnation, the team scope, genesis balances, and the pinned roster
outside the replica files for recovery. Instantiate `Authority` with
`2*f+1` distinct sites. Reconnect an intact site with `Site.open`. Assign
an unavailable site no connection and keep its identity in the roster.
Each acknowledging site durably stores the entire entry. Start or replace
an application writer with `takeover`. When restoring from backups, supply
a separately retained acknowledged head and verify the original disks' voting
state. Restoring a stale voter requires fencing and reconfiguration outside
this fixed-membership adapter.

Apply effects using `change(writer, expected_head, intent, kind, **data)`.
Reuse the same intent and exact request after an unknown outcome. The current
writer can query the head with `state` and reconcile a previously committed
intent after replacement. Authority results, coverage, reward balances, and
outbox intents use one ordered journal transition. A grant can choose a
prefix of the remaining domain. Checkpoints and completed units keep the
original due value when a suffix is regranted. A provider intent retains the
same delivery identity across retry. Actual provider invocation and external
recipient deduplication belong to the eventual outbox consumer.

Proof rewards have review, commit, reveal, and expiry boundaries in the team's
committed logical time. During commit, a participant signs a hash that binds
its key, manifest, proof slot, artifact and private salt. Reveal consumes an
earlier matching commitment. A copied reveal cannot change the credited key.
Expire through the authority to refund the remaining escrow. Rank bounties
fund a per-rank award after review and pay for verified slices from escrow.

The library uses synchronous local SQLite adapters for the full replicas.
A deployment needs independent failure domains, authenticated transport,
and a reachable quorum of the pinned original disks. Progress requires a
stable interval in which a proposer can complete its exchanges. The caller
supplies trusted logical time and handles writer authorization, transport
deadlines, and external delivery. The default local pad and its stored records
use their existing interfaces.
