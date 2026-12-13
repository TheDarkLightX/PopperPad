# Service exchange experiment

This model is isolated from the application. It has no private keys, network,
live accounts, signer daemon or deployment route. Inputs and signatures in
the [tests](../../tests/test_peer_value.py) are disposable. Run them from
the repository root with `python -m pytest -q tests/test_peer_value.py`.

| Question | Decision |
| --- | --- |
| Can anyone check a candidate? | `evidence.review` takes only the candidate bytes. It returns valid, checked rejection or unknown. The CLI's [free readers](../../docs/peer-compute.md#check-and-share-for-free) work without this experiment. |
| Who may contribute? | The paid example accepts anyone's key on an open offer. A sponsor can also select the provider of a useful earlier report. Repeating a report never creates supply. |
| What is an acceptable result? | The contract commits to a candidate and checker, an exact problem and checker, or a retrieval window with a challenge and content digest. Only a well-formed pair whose sum is demonstrably wrong supports paid rejection here. A timeout is unknown. |
| Who pays? | A mutually pinned genesis fixes the participants who vote and the initial distribution. One signed reservation consumes an existing output and produces a price in escrow and optional change. The reservation pins an expiry, service and optional provider. |
| Who decides? | Every voter evaluates the same signed command. Every recipient reconstructs the proposed outputs, verifies distinct signatures for that exact decision, and checks that the input is still unspent. |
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
