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
state. Pass the names of known restored disks in `restored_sites` on every
controller opening, including across restart. A restored file can retain its
original incarnation while losing a promise or accepted entry. A quarantined
disk cannot vote, and recovery needs a quorum of intact original disks.
Restoring voting rights requires separately qualified reconfiguration.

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

## Outbound workers and recovery

`WorkEndpoint` admits enrolled keys for an explicit set of manifests, one
runtime and an expiry. `WorkClient` signs each request and verifies the
endpoint's signed receipt. The exchange must authenticate the endpoint pin
before sending the request. Keep private manifests and their associated
traffic within the approved scope. Transport, key enrollment and clock
configuration belong to the application operator.

A worker pulls a funded job, then sends a checked prefix or a complete
result. If a response is lost, retry with the same request ID and content or
query its receipt. To recover an expired lease, an independently available
controller opens a successor epoch from the saved head and an intact quorum.
A separately enrolled worker with reserved capacity can then pull the
remaining interval at its original due time. The same pattern can use
self-hosted capacity. The operator supplies the reserve and quorum.

`WorkerService` runs one work item at a time under a caller-supplied supervisor
and owner budget. It pauses on user activity, battery power, heat or an
unavailable signal. The Linux rank host uses idle scheduling and process CPU
and address-space limits for closed rank slices. Those slices write no job
files or network traffic. `MeteredExchange` meters canonical application
bytes through a transport that enforces its receive limit. It requires a
separate transport implementation for deployment. `CapacityBroker` can
reconcile preapproved scope and image reservations against a provider's
stable request IDs and billing receipts.

Earned team credits can fund additional work through the authority. Funding
moves existing balances into escrow, and exact accepted work releases the
corresponding award. Within an enrolled capability, automatic pulls
alternate between sponsor contribution priority and oldest eligible due
time. These are prepaid team entitlements.

## Lineage recorded 2026-12-03

| Year | Project | Precedent for PopperPad | Source |
| --- | --- | --- | --- |
| 1999 | SETI@home | Volunteers donate idle time on personal computers to process scientific work units. | D. P. Anderson, J. Cobb, E. Korpela, M. Lebofsky and D. Werthimer, "SETI@home: an experiment in public-resource computing", *Communications of the ACM* 45(11):56-61, 2002. <https://doi.org/10.1145/581571.581573> |
| 2000 | Folding@home | Volunteers run assigned simulations on participating machines and return their results. | M. Shirts and V. S. Pande, "Screen Savers of the World Unite!", *Science* 290(5498):1903-1904, 2000. <https://doi.org/10.1126/science.290.5498.1903> |
| 2001 | BitTorrent | Peers contribute resources while receiving a useful service. Swarm distribution and reciprocal contribution inform the compute-network direction. | B. Cohen, "Incentives Build Robustness in BitTorrent", 2003. <https://www.bittorrent.org/bittorrentecon.pdf> |
| 2002 | BOINC | A reusable volunteer-computing client lets participants choose projects and set resource preferences. | D. P. Anderson, "BOINC: A System for Public-Resource Computing and Storage", Fifth IEEE/ACM International Workshop on Grid Computing, 2004, pp. 4-10. <https://doi.org/10.1109/GRID.2004.14> |
| 2009 | Bitcoin | Independently operated participants can verify a shared protocol and receive a protocol-defined reward for their contribution. | S. Nakamoto, "Bitcoin: A Peer-to-Peer Electronic Cash System", 2008. <https://bitcoin.org/bitcoin.pdf> |
