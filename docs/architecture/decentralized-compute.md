# Peershare and decentralized service exchange

## Decision and status

**A check is free to perform and share.** A reader needs the public evidence
and a suitable local verifier. A person can publish a proof without asking
anyone for a job. Each reader chooses what to verify and where to share it.
There is no central enrollment step. An unavailable verifier, missing artifact,
or exhausted budget supplies no verdict. A negative result about a submitted
proof need not refute its mathematical statement.

| Capability | State on this branch |
| --- | --- |
| Ask anyone, donate a local run, return a known answer or prioritize people who helped you | [Peershare](../peershare.md) works through files with no ledger. Only an explicit local command can enable the worker. |
| Publish a square witness or a complete rank answer, recheck it and copy it onward | [Available offline](../peer-compute.md#check-and-share-for-free) with no account, order, sponsor or balance. |
| Replay a bounded public Lean Init proof term | [Available offline](../peer-compute.md#check-a-lean-proof-without-joining-a-group) with a locally reviewed statement, pinned compiler and empty axiom census. |
| Divide public work and redeem provider service | [Public pools](../peershare-pools.md) allocate from independently observed offers. Each provider keeps its own original journal. No global settlement or discovery service. |
| Use a laptop as a worker, make gifts, trade favors and spend credits | [Experimental team service](peer-compute.md) with signed controls, one trusted issuer and one voter disk per team. Keep it on a trusted network. |
| Signed bilateral balances, optional awards, spending across services, shared or external settlement | [Isolated model](../../models/peer_market/README.md) with ephemeral test signers. No live balances. |
| Worldwide discovery and reliable settlement among strangers, persistent multi-operator issuance, managed storage, general proof workers and cash | Proposed or outside scope. None is enabled by deploying the team CLI. |

## What someone earns

Alice shares a proof. Bob can check it offline even if Alice has disappeared.
Bob can share the exact evidence again. Carol runs her own verifier. Neither
the number of favorable reports nor the price of a report affects her result.

Alice can choose to reward Bob later. Suppose Alice and three providers
accept the same service credits. In the experiment, a sponsor sets aside
ten existing credits for Bob's useful check. Bob signs a claim. The model
rechecks his evidence against the specified rules. When the claim clears
he spends four on Carol's storage service and six on Dan's computation. He could
also have bought another check. Each provider sets a price and chooses which
credits to accept. A balance does not guarantee future capacity, a fixed
amount of CPU, a particular exchange rate, or cash redemption.

| Choice | Consequence |
| --- | --- |
| Check, share or donate | Always possible locally with the evidence. No balance changes. |
| Exchange favors directly | Two parties approve a new signed position within both limits. Only the pair owes or accepts that debt. Either can decline more work. |
| Pay for a useful earlier contribution | A willing sponsor can allocate an award to the provider after seeing the result. A voluntary pool would need its own finite budget and approval policy. |
| Open a prize | The model accepts an eligible claim from any key, without enrollment. The provider key controls where credits go. A single funded slot can settle once. No promise of attributing original effort or selecting the first person to finish. |
| Save now, redeem later | Agree to a priced contribution and its delivery rules before relying on future credit. A free gift creates no obligation. |

Credits circulate inside a domain. The same unit can pay for different
services. Alice's personal promise cannot silently become a claim against
Carol. The initial distribution and any guarantee behind it must be visible
before work. An independently run group may choose a different unit and
different issuers. A future exchange between units would need a separately
priced conversion and an atomic settlement protocol. Leave it disabled.

## Four separate decisions

1. **What is true?** A reader chooses a checker, checks statement and proof
   bytes, dependency closure, bounds, version and permitted axioms. Store
   the artifact, checker identity, result and scope. Never let a signature,
   a vote, a payment, a mirror, a receipt or an empty search certify truth.
2. **May my machine work?** Only local policy can issue a permit. The
   existing disabled-by-default worker, local controls, energy, memory and
   thermal checks, step budgets and separate restricted runtime continue
   to apply. No downloaded program, peer referral or credit can enable it.
   An offline reader makes an explicit foreground check. Nobody can demand
   that another machine check or retain material.
3. **Did a provider deliver the specified service?** Replay exactly the
   evidence designated by the offer. Bind the checker and its version, the
   precise artifact or problem, the permitted outcome and the provider.
   Delivery verification is different for each resource.
4. **Can a particular input be spent?** Validate the parties, pinned domain,
   spendable amount, terms, expiry, receipts, output keys and conflicting
   decisions. Only a funded payment or a mutually signed credit line moves
   value. Repeating anonymous checks, inventing identities and recirculating
   receipts must never increase supply.

A reward for finding a proof and a reward for checking that proof are
different products. Neither is a vote on the theorem. The same public answer
can be copied. Pay for a useful outcome under explicit terms. When original
discovery matters, require a separate private commitment to the slot, claimant,
candidate digest and fresh salt followed by a timed reveal and independent
verification. This helps establish prior commitment. It does not prove an
honest amount of computation or unique human identity.

### Service evidence

| Request | Evidence needed | Unknown or insufficient |
| --- | --- | --- |
| Verify a submitted proof | Recheck the exact candidate under a pinned policy. An expressly priced, independently reproducible rejection can earn the same fee. | Missing dependencies, compilation failure alone, timeout, arbitrary stdout, an unreviewed type or another checker's answer. |
| Find an answer, proof or counterexample | Verify the exact requested statement and witness. For a negative finite search require complete checked coverage. | Partial search, unsupported claims of exhaustion, time spent, private logs. |
| Supply CPU | Pay a fixed price for an agreed, verifiable result. Reuse the bounded rank or two-squares checker first. | A self-reported CPU time, machine description or server response without the result. |
| Retain storage | Reserve a separate tranche per window. In the model, check actual returned bytes, hash, requested period, challenge, provider and buyer's acknowledgment. | A hash alone, one successful download used for multiple windows, or proof that a device had data at only one instant. |

The storage experiment demonstrates retrieval for a particular window.
An object might have come from elsewhere. The buyer can withhold its
acknowledgment. Before offering a retention product, define the dispute
rule, independent unpredictable audits, encryption at the owner, key
recovery, quotas, renewal and end-of-term behavior. Keep plaintext out of
public receipts. Test recoverability after provider and replica loss. A
[proof of retrievability](https://eprint.iacr.org/2008/073.pdf) addresses a
different property from prompt delivery by a named provider.

The native review adapter recognizes a checked rejection only for a
well-formed ordered pair whose square sum disagrees with the target.
A [separate opt-in model](../../models/peer_market/README.md#optional-lean-checks)
uses the offline Init reader. It requires a first-hand positive check
against the exact locally selected proposition and offered bytes. It
cannot pay for failure. The reader itself makes no payment decision.
A live service would additionally need a deterministic independently
verifiable runtime, resource isolation, explicit dependency policy and
an agreed interpretation of every outcome.

## Local and worldwide participation

**Participation is open. Resources are voluntary.** You can receive a
request, check its ID and return a result with no account. If you have
kept your question, `peershare check answer.json --against question.json`
checks exact equality with the original bytes as well as the math.
You can share an existing publication or send just a Lean term to a
reader who independently selects the statement.

**On one person's machines**, use an offline Peershare request or explicit
team pairing and pinned keys over the owner's network. No external directory
or payment system is needed for free replay. A laptop stays in control of
which jobs, executables and resource budgets it accepts. Unplugging it must
not authorize a different worker, extend a lease or settle an incomplete job.

**Between friends**, use gifts first. For barter each person signs the same
successor of a jointly identified opening agreement, including prior head,
service, price, payer, evidence and new net exposure. Both retain the head.
Either party can stop. A new or restored device must recover the retained
history before signing. A provider who fulfilled an unsigned promise bears
counterparty risk. No conversion of this private line to a public balance.

**Among strangers**, keep publication, discovery and credit acceptance
separate. Anyone can host evidence and propose an offer, or start another
domain. A reader may refuse to connect, relay, store, accept an identity or
take a particular unit. A permissionless publication path does not require
an open inbound port on every laptop. Begin with out-of-band file transfer.
For public discovery, require outbound opt-in, signed expiring advertisements,
content pins, explicit permitted destinations and separate budgets for
bytes, fan-out, time, peers, pending work and retained state. Charge misses
and redirects to those limits too. Never let an advertisement add trusted
voters, service keys, executable paths, local network access or consent.

For many independent groups, use rotating bounded pages per topic. Keep
one cursor per selected group and rotate which group goes first. Deduplicate
by domain and signed job, verify current capacity and expiry again at
reservation, and make stale, absent and truncated answers visible. A
bounded page can miss eligible offers. Never report global absence from a
partial view. Ranking offers across incompatible units needs an explicit
preference or exchange rate. Current limits such as 512 active orders per
issuer and 64 devices per planning call are local bounds. There is no
claim of unlimited throughput or universal discovery.

### Local incentives

In [BitTorrent](https://www.bittorrent.org/beps/bep_0003.html), each peer
checked pieces against hashes. Downloaders favored useful connections and
periodically gave others a chance. [Cohen's incentive paper](https://www.bittorrent.org/bittorrentecon.pdf)
describes rate-based decisions. [Trackerless discovery](https://www.bittorrent.org/beps/bep_0005.html)
finds peers. None of those functions issues an entitlement against strangers.

Peershare applies this idea to discrete jobs. The operator chooses recent
useful contributions and attributes each one to a local contact. Replay
the answer to each original question before counting it. The same numeric
predicate, even signed again or supplied with a second witness, can count
only once within the supplied history. Attribution can be wrong. Keep it
private and optional. Score is advice with no power to charge another user,
confer trust, alter a verdict or activate a worker.

With n eligible contacts, k slots and interval F, take the top k scores.
Every Fth turn one place belongs to the next eligible label in stable
order. When that label is outside the top k, substitute it for the lowest
selected score. No other place changes. Prefer a due label on ties and
rotate the starting label on other turns. With one slot and F = 1 this
is round robin. The default F = 4 is adjustable. It has no claim to be
the best incentive for human participants.

The [proof and experiments](peershare-qualification.md) explain the
stable-list guarantee, proxy costs and adverse cases. A fixed list and
consecutive turn numbers matter. Anyone can walk away. A peer who invents
names must not get them added to the operator's list automatically.

### Connection choices

Keep the exchange format separate from transports. A future adapter
should hand only bounded, inert files to the existing reader. Begin with
one explicitly selected recipient or a pinned invite. Compare [iroh](https://docs.iroh.computer/)
for direct connections with relay fallback and [libp2p](https://libp2p.io/)
for multiple discovery and transport options. A local broadcast should
be optional and advertise no private question. Public topic lookup should
be separate from local discovery. [IPFS](https://docs.ipfs.tech/concepts/how-ipfs-works/)
can move content-addressed blocks. Verifying a content address alone
cannot certify the result, origin, or continued hosting.

Measure successful initial connections, bytes, relay dependence, visible
metadata, cancellation, rate limits and memory under bounded churn on
Linux and macOS. Test interrupted and repeated transfers. A receiver
should choose what to fetch and check. Do not open the trusted team
service to the Internet or let a transport supply capabilities to a child.

## Who settles a transferable credit

**No Peershare vote is required to ask, work, verify, publish or choose
whom to help.** A signature can authenticate a proposal. It cannot show
that the signer has made no other proposal while disconnected. Suppose
Bob owns ten credits and offers the same ten to both Carol and Dan. Both
offers can be valid relative to the same old state. A reservation has to
be final under a rule the provider accepts before the provider relies on it.
A partitioned node can keep checking proofs while payment is pending.

### Default proposal for strangers

Evaluate an existing ledger with a narrowly scoped service contract.
Use a single unit inside a pinned network and contract. Start with grants
whose allocation, backing, limits and recovery rules the participants
understand. Give providers the choice to decline. A separate social group
can use a different unit or its own pairwise promises. There is no need for
every contributor on Earth to stop and agree on a price or a theorem.

1. The buyer signs the exact funding input, service, price, beneficiary
   restriction or open eligibility, round and deadline. A successful
   reservation consumes the input and produces escrow and optional change.
2. The provider verifies final inclusion of that reservation, its amount
   and terms. Check that enough time remains for the entire service.
   For retrospective awards the contribution already exists.
3. The provider signs its exact claim. Validate the delivery rule, tick,
   recipient and evidence. The service contract pays a qualifying claim
   before expiry or refunds the buyer at or after expiry. Both use the
   same escrow input. A pending claim can lose to expiry.
4. Require one atomic transition against current authoritative state. Check
   every consumed input and reject already used keys or colliding output
   keys. A change of signature, encoding, receipt, aggregator, batch
   boundaries or proof system must never refresh a spent balance. A
   signed replay of the same command must not repeat the effect.
5. Only finalized, verified state is spendable. Record the network, contract,
   asset, execution profile, effect, inclusion point and finality evidence.
   On missing data, reorganization or incompatible rules, freeze the affected
   payment and reconcile from the last trusted point. No fallback to an
   unsigned balance, a single unverified RPC or the team issuer.

[Bitcoin's transaction model](https://developer.bitcoin.org/devguide/block_chain.html)
illustrates single-use outputs. A [programmable ledger](https://ethereum.org/developers/docs/smart-contracts/)
could also enforce conditional release. Compare fees, confirmation latency,
verifier cost, privacy, independent light-client support, upgrades, exit
rights, censorship and data availability before choosing a chain. Keep
wallets and payment approval separate from the reader, worker and relay.
No wallet, token, chain, bridge or exchange rate is selected here.

[Substrate and FRAME](https://docs.polkadot.com/develop/parachains/deployment/build-deterministic-runtime/)
and [Cosmos SDK](https://github.com/cosmos/cosmos-sdk) are options for
building custom chain logic. An application-specific chain adds deployment,
governance and consensus obligations. Reconsider one if an existing network
cannot support a necessary rule at measured costs. The
[external-ledger experiment](../../models/peer_market/settlement.py)
is a functional specification. The code has no way to finalize a payment.

### Existing team and optional fixed group

The original team service pins a service key and one voter disk. The CLI
constructs a zero-fault profile. The earlier architecture search varied
projection and discovery choices. It never compared voter topologies.
There is no recorded optimum or owner decision for a one-voter deployment.
Keep the existing contract for teams that explicitly trust that issuer.
A mirror preserves a result without assuming control of balances.

An isolated alternative distributes the decision over an input across a
group of independently pinned operators. This is a trust choice for that
group. It is optional, can block, and does not make membership permissionless.
Four operators and three signatures is the smallest fixed profile under
the particular one-fault constraints [tested here](peershare-qualification.md).
Picking four arbitrary network identities supplies no such independence.
The still simpler two-party case gives either participant a veto.

For a live shared group, require separate custody and failure domains, one
durable choice per original input **before signing**, recoverable evidence,
a trusted round rule and protection against rollback on restored machines.
No expiry may erase a prior vote. Handoff needs a final checkpoint from the
old configuration, transfer of all outstanding locks and spent keys,
acknowledgment by the new configuration and prevention of concurrent writers.
Until a recovery and reconfiguration protocol has its own assurance, freeze
disputed inputs. A 2–2 split of honest choices in a 3-of-4 group can block.
A threshold rule alone does not guarantee liveness.

[FastPay](https://arxiv.org/abs/2003.11506) and [Astro](https://arxiv.org/abs/2004.13184)
motivate treating independent transfers separately. Their assumptions do
not automatically extend to competitive claims, deadlines, many writers or
multi-input escrows. If a group needs replicated agreement with recovery,
compare an established protocol such as [PBFT](https://www.usenix.org/conference/osdi-99/practical-byzantine-fault-tolerance)
under its actual membership and communication assumptions.

## When a recursive proof helps

For independent transfers, start with direct execution in the settlement
system. For many observers of an already trusted commitment, start with
signed batches and inclusion paths. An inclusion proof authenticates what
was recorded. A validity proof can additionally establish how a result
followed from specified rules. Neither alone selects the canonical history.

For a future proof adapter, fix the application, network genesis, contract,
asset, authorized program and version, verification parameters, service
policy, source state, round and commitment to the exact inputs and outputs.
The leaf must check authorization, deadlines, delivery, refund conditions,
supply, single-use identities and fresh outputs. Each parent must verify
its children, preserve their order and counts, and connect the left final
state to the right initial state. Independent branches must also prove
non-overlap or expose the reads and spends for atomic checks. A tree of
digests supplies none of these guarantees on its own.

Two branches taking Bob's same initial credit to different recipients
can **both have valid proofs**. The contract must compare a proven starting
state with the current state or check every referenced input and record
every consumed key atomically. This is the same separation of computation
and settlement used by [validity rollups](https://ethereum.org/developers/docs/scaling/zk-rollups/).
Include forced submission, recovery of witnesses and state, data availability,
withdrawal and a verifier upgrade policy before trusting one. Keep unrelated
papers, private code, storage plaintext and local reputation outside the
public ledger. Zero knowledge also requires an explicit privacy property.
A proof can leak information in its public inputs.

[Recursive composition](https://www.andrew.cmu.edu/user/bparno/papers/nova.pdf)
is attractive when many readers would replay the same expensive checks.
Measure total cost on the same units. If setup plus proving costs P, a
reader's direct work costs D and checking a proof costs V, then proof reuse
saves work over N readers only when D > V and N × (D − V) > P. Include
proof construction, statement validation, distribution, queuing and data
retrieval in the relevant terms. Measure latency, energy, peak memory,
failure recovery and fees separately. There are no Peershare recursive
proof measurements here.

## Quantum computers and P versus NP

The current system has **no end-to-end post-quantum guarantee**. There
are several different claims to protect.

| Claim | What must survive |
| --- | --- |
| This term proves the statement I chose | Keep the actual statement, term, trusted definitions and checker. Check the term locally against that exact statement and audit dependencies and axioms. This logical step needs no computational hardness assumption. A provenance signature, package digest or remotely reported verdict has different assumptions. |
| Someone authorized this order | The current Ed25519 signatures rely on elliptic-curve cryptography. A sufficiently capable quantum computer could forge authorizations. Correct execution of a signature check on a forgery would still satisfy a proof of execution. |
| This short receipt proves these rules ran | Require a security analysis for the exact proof system, parameters, hash, transcript, recursion and any final wrapper. Include the composition of soundness errors. Neither recursion nor zero knowledge is itself a quantum security assumption. |
| This is the ledger everyone will honor | Authenticate the ledger and its finality, consensus keys, light clients, upgrade path and recovery keys too. A local replay only proves validity relative to its starting state. |

[STARKs](https://eprint.iacr.org/2018/046.pdf) are a promising direction
for a hash-based post-quantum design. For example, the
[RISC Zero 3.0 security model](https://dev.risczero.com/api/3.0/security-model)
classifies the RISC-V and recursive STARK provers as quantum safe under
the stated random-oracle and conjectural soundness assumptions. It
explicitly excludes the optional Groth16 wrapper over BN254. Treat this
as the provider's assessment of those components. It does not qualify a
particular application, implementation or set of parameters. Inspect
which proof formats the final verifier can accept. Zero knowledge concerns
what is revealed and requires a separate argument from soundness.

For a migration, use [NIST's transition guidance](https://nvlpubs.nist.gov/nistpubs/ir/2026/NIST.IR.8547.pdf)
and compare [ML-DSA](https://csrc.nist.gov/pubs/fips/204/final) and
[SLH-DSA](https://csrc.nist.gov/pubs/fips/205/final) for signatures.
Check [ML-KEM](https://csrc.nist.gov/pubs/fips/203/final) for establishing
keys where confidential transport is needed. Also review content
commitments, encryption, update distribution and retained backups.

Move to a new, explicitly pinned protocol version. Enroll replacement
keys through an authenticated process while old keys remain trustworthy.
A hybrid authorization profile would require **both** signatures over
the same versioned operation, role, domain and key binding. Refuse
algorithm substitution, partial signatures and silent fallback. Revisit
size limits, fees and CPU budgets before activation. Do not reinterpret
old signatures as new ones. No such migration is active here.

**If P = NP**, any polynomially checkable relation with a polynomially
bounded witness admits polynomial-time witness search. Ask whether a
valid completion exists after each successive bit of a prefix. Include
a length or padding rule for variable-length witnesses. For a public
verification key and a message that can be signed, an accepted signature
is such a witness. This applies to [digital signatures](https://securitybook.eecs.berkeley.edu/chapters/lec05.html),
including post-quantum signatures.
[One-way functions would fail](https://www.cs.cornell.edu/courses/cs4820/2025sp/notes/crypto.pdf).
The exponent and constants could still make that search impractical.

This does **not** supply a proof of a false proposition to a sound kernel.
Search can find existing witnesses. It cannot make a nonexistent witness
exist. Computationally sound arguments may rely on false claims being
hard to make convincing. Do not give them the same status as direct
checking. If the relevant cryptography is no longer trustworthy, suspend
automated payments, remote authorization and updates. Keep direct local
checks available on retained, independently trusted material. Comparing
the original bytes also avoids using a digest as the sole definition of
the question. A compromised checker or untrusted statement is outside
that guarantee.

## Conditions for rollout

1. **Available now** — use the free offline exchange or the existing
   experimental service inside a trusted team. Retain the question and
   evidence. Measure availability and declined work as well as successful
   checks. Use hosted or healthy machines for load.
2. **Local pilot** — test explicit invitations, bounded transfer, retry,
   cancellation, denial by local policy and independent replay on different
   machines. Do not infer physical fan or sensor health from a hosted test.
3. **Friends** — before persisting reciprocal debt, check signed successor
   agreement, offline recovery, simultaneous edits, limits, backups and a
   safe refusal on stale history. No exposure beyond explicit limits.
4. **Strangers** — qualify discovery separately. Compare the same fixed
   service traces on isolated test networks with disposable units. Include
   delayed inclusion, conflicting histories, expiry, data loss, disputes,
   upgrades, fees and the cost for a new participant to verify independently.
   Require a credible backing and redemption policy and a separate decision
   before putting real value at risk.
5. **Compression** — measure the direct, signed-batch and recursive routes
   on identical semantics, including a hostile input and a stale state.
   Require independent verification, an audited threat model, cost advantage
   in the target workload and recovery without an exclusive prover.

The [qualification record](peershare-qualification.md) keeps the current
experiments and limitations separate from these proposed steps.
