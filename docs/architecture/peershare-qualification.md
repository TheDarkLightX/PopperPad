# Peershare qualification record

Read this alongside the [design and rollout conditions](decentralized-compute.md)
and the [experiment on automated capacity advice](peershare-feedback.md).
All signers, balances and jobs in the comparisons below are synthetic.
The public programs run offline. Use a healthy machine with the development
dependencies installed. Heavy checks run on hosted machines on the development
branch. The measurements here are revision-specific.

## Check a whole pool without re-solving every quota

The [pool workflow](../peershare-pools.md) is independent of the team
issuer. This calculation assumes shared tasks with positive value, one
slot per offer and a fixed runtime. Eligibility must be a single step
threshold. Device-specific affinities, varying job duration and arbitrary
subsets of compatible workers are outside the model.

[The planner](../../src/popperpad/core/peer_pool.py) sorts devices by
capacity and gives each the most valuable remaining job that it can run.
The earliest device can take such a job in some optimum. If that job
was assigned later, exchange the two jobs. The later device can also do
the earlier device's job. If the desired job was unused, the replacement
cannot decrease value. Remove that device and job and repeat.

There is an independent check. Give each device i a nonnegative price
u(i) and each job j a nonnegative price v(j). Require

    u(i) + v(j) >= w(j)    on every eligible edge.

Summing over any legal matching charges each device and job at most
once, so the sum of all prices bounds the value of any matching. Require
equality with the actual value. Check the matching and its vertex cover
independently for maximum count. These mathematical prices are unrelated
to service charges.

To construct prices, sorted devices form a line. Every unmatched job
requires all eligible devices to carry at least its weight. Sweep forward
to accumulate those lower bounds. Every matched job can also run on all
devices from its first eligible position up to its assigned position.
Merge overlapping intervals in a backward sweep and use the rightmost
lower bound throughout each merged interval. The job price is the
difference between its value and the assigned device's price.

For verification, the eligible devices of each job form a suffix. The
suffix minimum device price checks the inequality for every eligible
edge at once. Sorting, the heap and binary searches take O((n+m) log(n+m))
time and linear auxiliary space for n devices and m jobs. No pair matrix
is needed. The checker rejects a bad certificate even when the matching
looks reasonable.

For a total cap of k slots, keep the top k assignments in the same full
matching. Charge a common cutoff t equal to the last selected weight
when truncating. Use zero for an unrestricted plan and the maximum
weight for a zero cap. Replace each device price by max(0, u(i)-t)
and each eligible job price by max(0, w(j)-max(t, cheapest(j))).
Ineligible jobs cost zero. The new prices cover the amount above t
on every eligible edge. The upper bound is now k times t plus the sum
of reduced prices. Equality certifies the chosen prefix. Removing a
specific device changes the graph, so this shortcut no longer applies.

[The Lean proof](../../formal/PeerPool.lean) proves the weighted bound
for feasible matchings and tight certificates, the repricing inequality
and service rounding bounds. It assumes correct edge and price inputs.
It does not certify the Python implementation or the honesty of providers.

### Small exhaustive comparison

Run `python -m tools.measure_pool` to enumerate 1..3 workers and 0..4
jobs, each with one of two step sizes and two positive values. The
[exponential referee](../../tools/pool_referee.py) enumerates assignments
without using the planner. On all 4,774 panels and 16,368 quota queries,
the result attained both maximum count and value. Include empty queues,
unequal capacities, ties and no eligible jobs.

| Alternative at full capacity | Higher points with this planner | Equal points | Lower points |
| --- | ---: | ---: | ---: |
| Assign in input order to first available fit | 1,646 | 3,128 | 0 |
| Assign largest need first to first available fit | 299 | 4,475 | 0 |
| Prior matching engine with input-order priority | 1,461 | 3,313 | 0 |

These are counts of synthetic panels, without a claim about the
distribution of real demand. Separate [finite checks](../../tools/peer_pool.py)
cover 768 combinations of assignments and 135 proportional splits and
refute wrong outputs. The [workflow tests](../../tests/test_peer_board.py)
exercise copied folders, changed membership, unsigned changes, partial
issuance, duplicate submissions, recovery and service consumption.

### What a delivery commits

The [delivery rules](../../src/popperpad/core/peer_board.py) separate
three outcomes. Refusal leaves the balance alone. Replaying an old
ticket returns its prior answer. Only an affordable, fresh, locally
verified fulfillment on the original provider journal creates a charge.
The private database commits that charge and the complete signed delivery
in one transaction before publication. A holder can authorize more
requests than the balance covers. The provider cannot accept all of
them when that would exceed the signed grant.

[PeerGrant.lean](../../formal/PeerGrant.lean) proves that any sequence
of those transitions from an empty account has distinct charged ticket
IDs and total charges bounded by the grant. After intervening transactions,
the same ticket still cannot charge twice. This assumes the original
serialized journal, correct ticket identity and truthful local checks.
The theorem does not model SQLite, signatures, durability, file transfer
or fork detection. The [finite comparison](../../tools/peer_grant.py)
checks the application rule against a separate arithmetic referee with
wrong acceptance and duplicate charge controls. The tests also interrupt
a local transaction between the charge and the receipt, then simulate
public output loss after a successful commit.

## Who gets a turn

The objective is to maximize the sum of selected local contribution counts
for a single turn, subject to one rotating opportunity. This is a proxy.
It says nothing about future helpfulness, identities or willingness to join.
No request grants permission to use a machine.

Index the sorted eligible labels from 0 to n−1. With interval F > 0, label i
is due at turn `(cycle × n + i + 1) × F − 1` for every cycle starting at
zero. Thus every fixed eligible label is suggested at least once in n × F
successive turns even if scores change. The guarantee assumes an unbroken
sequence of representable turn numbers, the same nonempty list, interval
and positive capacity. The operator can decline. Churn, resetting the turn
counter or skipping a turn can defeat the guarantee.

With k places, cap k at n. Take the highest k scores. If a due label is
missing, the least selected score minus the due label's score is the
exact loss. Replacing any higher score would lose at least as much.
[Peershare.lean](../../formal/Peershare.lean) proves the turn formula,
selection count, constrained optimum and loss properties over ranked
positions. It assumes correctly ranked scores. It does not prove the
Python sort, attribution or delivery.

For three scores (9, 3, 0), one slot and F = 4, the selections over 12
turns split (10, 1, 1). The mixed policy earns 93 points on this proxy.
Simple rotation earns 48. Pure priority earns 108 and skips two contacts.

### Two reproducible panels

Run `python tools/measure_sharing.py` to replay the
[panels](../../tools/measure_sharing.py). The [independent oracle](../../tools/peer_sharing.py)
enumerates every allowed subset and applies the specified cyclic tie order.
The scheduler SHA-256 measured here is
`2a684a7b76773d855e9f99f5a61a0ba9f73aee261aaac7f0aee56843a81e5145`.

1. **Period.** For n from 1 through 12, set scores to all zero, a single
   nine, descending scores or alternating zeros and ones. Use F in
   {1, 2, 4, 8} and capacities 1 and min(3, n), once each if equal.
   The 368 templates cover 9,300 turns. In each template the shortest
   cycle including the due label has length n × F. The subsequence of
   designated turns has period n. Dropping the due label and loss shortens
   the choice cycle in 37 cases and its designated subsequence in 16.
2. **Score.** For n from 1 through 4, use every vector with entries 0, 1
   or 2, all capacities 1 through n and the same four intervals. Total the
   selected scores over one n × F cycle. The 1,704 panels cover 23,670
   turns. The mixed rule beat rotation in 1,044 panels and tied in 660.
   It **lost** to pure priority in 900 panels and tied in 804.
   Nothing here selects the default F = 4 as optimal.

A separate Nexus study examined two observables per template, each with
and without restriction to designated turns. It checked 37,200 table
entries per representation. The fixed, isolated and shared graphs used
36,460, 10,572 and 48 nodes respectively. Nodes can represent order ranks
shared across many different tables. This count excludes the original
values, input tables and verification work. In particular, it **does not**
measure CPU savings. An initial expectation that the fixed solver would
retain an entire constant output sequence was wrong. It already minimizes
the terminal period. The public replay checks the periods without needing
Nexus. Keep the direct division and remainder calculation in the product.

A separate ZenoFCIS comparison uses every ternary score vector for three
contacts, capacities 1–3, intervals 1–3 and turns 0–8. A single program
exceeded the byte limit. Splitting only by interval exceeded a node limit.
[Nine disjoint windows](https://github.com/TheDarkLightX/PopperPad/actions/runs/49068574647)
of 243 rows preserve the whole 2,187-row check. Each also has to reject a
variant that drops a costly rotating choice.

## Fixed group experiment

Run `python tools/market_design.py NEW_DIRECTORY` from a fresh checkout.
The [generator](../../tools/market_design.py) emits the observations,
complete design table and cost frontier. A SiftProve design replay and
a separate architecture optimization agreed on the frontier for this
table. This is a conditional result for a group that has already chosen
to use a fixed roster.

* For n = 1 through 10, test all thresholds q from 1 to n. Enumerate
  250,942 ordered pairs of size-q subsets and every single absent position.
  The minimum overlap is max(0, 2q − n). With at most f faulty positions,
  require 2q > n + f and q + f ≤ n. The first condition forces an honest
  intersection if honest voters never sign conflicting choices. The second
  leaves enough positions in principle. It does not force agreement.
* For f = 1 the smallest roster is n = 4 with q = 3. Inspect
  [PeerMarket.lean](../../formal/PeerMarket.lean) for the assumptions.
  A two-person agreement permitting either party to veto is a different
  requirement. It fails the availability constraint.
* Four ways to define conflicts and five ways to present evidence give
  55 × 4 × 5 = 1,100 candidates. Only 48 pass all constraints. Global
  serialization fails the independence criterion. Job and receipt IDs
  fail to identify rival spends of one credit. A structural root alone
  supplies no authentication. No qualified recursive verifier was
  available. There are three non-dominated cost pairs, all on the funding
  input and 3-of-4 roster.

For a 64-event panel and batch size b, compare q × (64 / b) signature
checks for every event together with the incremental size of a single
opening, 65q + 32 log₂ b bytes. The latter counts the position byte and
64-byte signature for each signer plus the Merkle path, excluding shared
headers, keys, event bytes and transport. The two columns refer to
**different reader workloads**.

| Events per batch | Signature checks for 64 | Authentication bytes for one |
| ---: | ---: | ---: |
| 1 | 192 | 195 |
| 8 | 24 | 291 |
| 64 | 3 | 387 |

### Signed observer timings

[Hosted run at 0911823](https://github.com/TheDarkLightX/PopperPad/actions/runs/49065893031)
used [this exact benchmark](https://github.com/TheDarkLightX/PopperPad/blob/0911823f55f3a55cdf35f4a3eb2d483b07ea543e/tools/measure_observer.py).
Run `python tools/measure_observer.py` at that revision for a fresh sample.
The table reports the median of seven warm, randomized paired ratios of
individual verification time to batch verification time. Values below 1
mean the batch was slower. Each input already contains the signed headers
and required openings. The benchmark verifies that each method yields the
same events in the same positions.

| Events read | Batch | Linux CPU | Linux wall | macOS CPU | macOS wall |
| --- | ---: | ---: | ---: | ---: | ---: |
| First | 8 | 0.996 | 0.996 | 0.993 | 0.993 |
| First | 64 | 0.980 | 0.980 | 0.987 | 0.985 |
| First eight | 8 | 7.646 | 7.638 | 7.725 | 7.716 |
| First eight | 64 | 7.510 | 7.501 | 7.572 | 7.585 |
| Every eighth | 8 | 0.987 | 0.987 | 0.993 | 0.993 |
| Every eighth | 64 | 7.168 | 7.160 | 7.289 | 7.275 |
| All 64 | 8 | 7.562 | 7.560 | 7.699 | 7.697 |
| All 64 | 64 | 45.485 | 45.417 | 47.528 | 47.466 |

Use individual verification for a lone event. Batches help when the
requested records share enough authentication work. These are observer
costs only. They exclude signing, assembling openings, queueing, network
transfer, consensus, application replay and storage. They do not measure
the market's throughput.

## External settlement experiment

The [external model](../../models/peer_market/settlement.py) assumes a
current round and an atomic update to one canonical ledger. It replays
every service rule. The [test traces](../../tests/test_peer_settlement.py)
include the following comparisons.

| Workload | Full snapshot | Actual inputs |
| --- | --- | --- |
| One prepared action on the current state | Accept once | Accept once |
| Rival spends of the same input, prepared on the old state | Both prepare, only the first clears | Both prepare, only the first clears |
| Eight unrelated reservations prepared individually in the same round | Seven statements need preparation again | Zero need preparation again |
| Ordered group of all eight prepared and applied together | Same balances as direct | Same balances as direct |
| Fresh claim exactly at expiry or one round later | Reject, refund allowed | Reject, refund allowed |

The deadline test signs a fresh command in each round so a stale signature
cannot hide a missing deadline check. The eight-input case keeps the price, authenticated round, clients, source
data and service rules fixed. The comparison counts re-preparations.
It does not estimate proving time, gas, latency, aggregate TPS or chain
availability. Both variants still replay every action. For independent
orders, the input variant additionally exercises all 64 nonempty ordered
subsets of four reservations, two spending the same credit. A failing
second action leaves the caller's original immutable state intact.

[PeerCells.lean](../../formal/PeerCells.lean) defines successful abstract
commits. [PeerSettlement.lean](../../formal/PeerSettlement.lean) proves
that recursively joined adjacent histories flatten to a valid history,
preserve supply and never reuse a spent input, conditional on the starting
invariants and commit rules. A second model proves that patches with
disjoint dependencies commute and stay enabled. Dependencies include the
absence of new output keys. A fork example permits conflicting updates on
two copies of one earlier state. No proof selects an authoritative copy.

[Two finite checks](../../tools/peer_settlement.py) compare observed
model decisions with a separate predicate over 256 combinations of
policy, prior action, domain, time, payload, statement and subject. One
deliberate change permits repeat credit. The other blocks unrelated
updates. Both must be refuted. This repeats a single domain for two
negative controls.

[CI at 2bb6b2c](https://github.com/TheDarkLightX/PopperPad/actions/runs/49069906319)
passed six jobs including 195 peer tests on each of Linux and macOS.
[The Lean audit](../../tools/check_peer_proofs.py) covered 137 theorems
across the branch. Its dependency policy permits Classical.choice,
Quot.sound and propext. That policy differs from the empty axiom list
in the standalone public Init term reader.
[ZenoFCIS replay](../../tools/check_peer_search.py) covered 32 comparisons,
including their negative controls, with 28,554 table rows counted across
comparisons. Rows can overlap. This is finite evidence for specified
inputs. It does not establish unrestricted equivalence of the Python
implementation or verify a deployed system.

For reproduction on a healthy host with the development dependencies, use
`python -m pytest -q tests/test_peer_settlement.py tests/test_peer_value.py`.
The [branch workflow](../../.github/workflows/ci.yml) supplies the pinned
baseline, Lean, ZenoFCIS, Rust commands and checks for the other claims.

## Opt-in Init service

[The hosted exercise at 3630f29](https://github.com/TheDarkLightX/PopperPad/actions/runs/49071177720/job/150944849480)
first replayed a term for `1 + 2 = 2 + 1` before any model account
existed. A sponsor later reserved ten credits for the named review. A
second invocation of the pinned independent reader verified the exact
term. The model released those ten credits and redeemed them for a proof
of `True ∧ 1 = 1` at another provider. The exercise used two fresh local
checks per claim on one Linux runner. It also required refusal of an
incorrect proof, a forbidden dependency and a placeholder. There were
no network operators or payments.

[PeerInit.lean](../../formal/PeerInit.lean) uses lists of bytes for terms
and propositions. It proves the check's exact acceptance condition and
ties it to the earlier single-escrow model. A transfer requires authorization
and an exact observation. Given the soundness of that local observation,
the requested proposition has a valid proof. An eligible funded, open
credit escrow within arithmetic bounds pays the specified price. Supply
is preserved across arbitrary submission histories. A successful transfer
closes the slot. The model trusts the supplied authorization predicate,
which includes identity, policy and deadline checks.

A separate theorem allows **any** digest function. Even if two distinct
proofs have the same digest and the replacement independently verifies,
a review of the first term refuses the second. The Python test substitutes
a constant for the two report digests. These claims protect the exact
comparison given the intended bytes. They assume honest local inputs
and make no claim that the surrounding credit system remains sound
when signatures or commitments break.

[The finite check](../../tools/peer_init.py) uses a symbolic local
observation and real disposable signatures. It compares an independently
written ZenoFCIS decision predicate to the resulting model decisions for
320 combinations of task, candidate, provider, time, spent status, checker
and observation. A proof request accepts either checked term. An exact
review binds the original LF convention too. Two control programs must
fail on this same domain. One trusts a copied positive result. The other
permits changing the reviewed candidate. The finite check never runs Lean.
