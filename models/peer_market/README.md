# Service exchange experiment

This model is isolated from the application. It has no private keys, network,
live accounts, signer daemon or deployment route. Inputs and signatures in
the [group](../../tests/test_peer_value.py) and [external](../../tests/test_peer_settlement.py)
tests are disposable. From the repository root run
`python -m pytest -q tests/test_peer_value.py tests/test_peer_settlement.py`.

| Question | Decision |
| --- | --- |
| Can anyone check a candidate? | `evidence.review` takes only the candidate bytes. It returns valid, checked rejection or unknown. The CLI's [free readers](../../docs/peer-compute.md#check-and-share-for-free) work without this experiment. |
| Who may contribute? | The paid example accepts anyone's key on an open offer. A sponsor can also select the provider of a useful earlier report. Repeating a report never creates supply. |
| What is an acceptable result? | The contract commits to a candidate and checker, an exact problem and checker, or a retrieval window with a challenge and content digest. Only a well-formed pair whose sum is demonstrably wrong supports paid rejection here. A timeout is unknown. |
| Who pays? | The pinned genesis fixes the domain and the initial distribution. One signed reservation consumes an existing output and produces a price in escrow and optional change. The reservation pins an expiry, service and optional provider. |
| Who decides? | In a fixed group, recipients re-evaluate the signed command and check a certificate over the exact transition. The external model assumes one canonical ledger and replays all inputs there. Neither choice is required for free checks. |
| Can two people skip the group? | `reciprocity` tracks signed debt within two chosen limits. Both sign each change. One service can repay another, and neither party can spend the resulting debt elsewhere through this model. |

The four-party test starts with ten credits. Alice rewards Bob for checking
a proof. Bob uses four to retrieve a storage fragment from Carol and six
for a verified computation from Dan. A separate test reverses a local
debt by swapping a check for computation.

### From a public file to an optional reward

The file produced by `peer share` is the exact candidate in the test. The
reader first checks the desired `citation.bundle` reference offline. The
sponsor's review offer pins the SHA-256 digest of **every byte of that file**,
including its final LF. The bundle reference commits to the manifest,
while the candidate digest commits to the whole canonical packet. The
provider signs the claim on the particular reserved output. A sponsor
choosing a payee for an earlier report does not prove prior authorship.

For a computation the requester instead pins the signed problem digest,
since the result is unknown when the job is requested. Evidence uses the
same three-part packet and is rechecked before any model transition.

## Alternative for strangers

[settlement.py](settlement.py) assumes a single atomic invocation on one
canonical external ledger. A separate genesis commits to network, contract,
asset, opening balances and a versioned ruleset. The fixed group and the
contract reject one another's messages. There are no PopperPad voters in
this model. The ledger supplies finality and the current round by assumption.

* `direct` replays one signed action. It is the sequential reference.
* `prepare` makes a candidate statement for 1–64 ordered actions at one round.
  Each step includes the input's identity and contents, command, evidence,
  acknowledgement and outputs. The right child starts from the left child's
  resulting state.
* `accept` re-evaluates every action against the ledger's current state,
  including expiry, unspent inputs and fresh output keys. It compares the
  exact expected statement bytes. Failure returns no replacement state.
  This is full replay. Neither a journal nor a signed root can replace it.

`snapshot` pins the entire before and after state. `inputs` permits unrelated
changes when all dependencies still hold. In the same-round test, eight
independently prepared single-input updates give the same final state.
Seven snapshot statements need preparation again, versus zero under
`inputs`. Both reject a repeated input. Two conflicting spends can both
verify on separate copies of an old state. Only the ledger's atomic choice
can make one final. No progress, cost or chain guarantees follow.

[PeerSettlement.lean](../../formal/PeerSettlement.lean) proves properties
of the abstract histories, batch composition and independent updates. The
[finite checks](../../tools/peer_settlement.py) compare a separate expression
with observed model results. Neither verifies Python end to end, real
consensus, a deployed contract, recursive proofs or cryptography.

For the design choices, comparisons and evidence limits, see the
[qualification record](../../docs/architecture/peershare-qualification.md).

## Assumptions and omissions

The trusted starting state, exact genesis, qualified keys, distinct operators,
authenticated ticks, verified data and each voter's durable memory are inputs.
Each voter has to persist the choice for a consumed output before signing.
The function `lock` describes this decision in memory. It cannot make a
disk durable. The tests include a 2–2 split that blocks a four-voter group
even without faulty voters. There is no view change, membership change,
conflict resolution, fair ordering or data availability protocol here.

The single-input restriction avoids atomic commits across multiple inputs.
It can strand small balances. The tuple state, retired input set and vote history are simple
reference values, with linear lookup and replay costs. There is no issuance
after genesis, conversion between groups or guarantee of future capacity.

The example pays for returned bytes in one window. It trusts a buyer to
acknowledge receipt. It cannot establish continuous storage or force an
uncooperative buyer to acknowledge. Computation pays for a correct result
and a review pays for a qualifying report. Both may be copied. Nothing
proves who originally produced the work or how much CPU they used. The
public Lean reader does not authorize payments. This experiment's service
adapters cover native mathematical candidates and test fragments only.
