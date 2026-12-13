# Pool a set of public questions

Use a shared folder to divide work across computers. Each computer reads
the same signed offers and computes the assignments locally. Anyone with
a copy can recheck an answer. No one needs to keep a coordinator online.

This experimental profile accepts only public two-squares and bounded
least-rank questions made with `peershare ask`. Use the same kernel on
each computer. The folder can be local or copied by a service you choose.
PopperPad does no internet discovery, file transfer or access control for
you. Use separate local folders, with trusted directory paths and POSIX
file permissions. Copy **only the public folder**. Keep the private
`--home` on a single original disk outside that folder. Never sync, clone,
restore an old copy of or share a home used to issue credits.

## A requester and a laptop

On the requester, make two public questions. Choose points for the value
of getting each answer. The folder must be new.

```sh
popperpad peershare ask square.json --squares 65
popperpad peershare ask rank.json --equals 3 --stop 4
popperpad peershare pool create public --need 4 square.json --need 6 rank.json
```

Keep the two original questions and the printed `pool` ID. Give the
laptop the public folder and that ID. Use the full ID including `sha256:`
as `POOL` on both devices. A preview needs no private key. It verifies
the workload, recomputes a plan and checks all visible assigned answers.

```sh
popperpad peershare pool status public "$POOL"
```

If you just want a donation, on a **healthy** laptop enable its separate
worker and choose your limits. An unregistered device publishes a zero
pledge and its step limit on the first assist. It can run one job.

```sh
popperpad peershare worker enable
popperpad peershare pool assist public "$POOL" \
  --steps 4 --cpu-seconds 3 --memory-mib 128 --wall-seconds 20
popperpad peershare worker disable
```

After copying the public changes back, run `pool status`. To read the
verified answer, use the original `request` ID for the rank question as
`RANK`. `--against` compares the exact bytes you kept. `--out` also
makes a portable answer file for anyone else to check.

```sh
popperpad peershare pool result public "$POOL" "$RANK" --against rank.json --out answer.json
popperpad peershare check answer.json --against rank.json
```

## A group with optional credits

Start this example with a fresh public workload and two devices, Alice
and Bob. Alice wants to offer ten units of future work to the group.
Bob can give four search steps now and makes no future promise. Publish
offers first, exchange the folder changes, then check that both computers
see the same `view` ID. A capacity offer does not activate a worker.

```sh
# Alice
popperpad peershare pool join public "$POOL" --steps 6 --pledge 10
# Bob
popperpad peershare pool join public "$POOL" --steps 4
# Both
popperpad peershare pool status public "$POOL"
```

On the same computer, use different private homes, such as
`popperpad peershare --home ./alice pool join ...` and
`popperpad peershare --home ./bob pool join ...`. Keep each device's
choice of home consistent across all its commands. The public key of
the device is the `peer` in its join output.

Set `VIEW` to the common ID. Bob can run `assist` with `--view "$VIEW"`
and his own caps, or publish the known answer without enabling a worker.
Alice also knows an answer. If Bob's reply has arrived, Alice can issue
her previously pledged units in the same command as her reply.

```sh
# Bob
popperpad peershare pool answer public "$POOL" --view "$VIEW" --rank 3
# Alice
popperpad peershare pool answer public "$POOL" --view "$VIEW" --pair 1 8 --issue-complete
```

Each worker signs its own reply. Each reader checks the exact question,
assigned key and mathematical result independently. Alice gets four
points, Bob six. Alice retains four units and signs a grant of six units
to Bob. `--issue-complete` is explicit permission for that command only.
It waits for every requested answer, including any unassigned job, and
can return without issuing. Repeat it to check again. Without that flag,
or to accept a partial set, inspect the exact results with `status` and
use the returned `tally` as `TALLY`.

```sh
popperpad peershare pool status public "$POOL" --view "$VIEW"
popperpad peershare pool issue public "$POOL" --view "$VIEW" --tally "$TALLY"
```

A provider issues once per workload. A partial tally distributes the whole
pledge among **only the included contributions**, subject to rounding and
the provider's retained share. Later arrivals remain checkable but cannot
change a signed grant. Treat provisional figures as estimates. Each
provider makes an independent promise. No votes or global ordering apply.

## Spend four units on another answer

### Skip the manual IDs

After a grant has been issued, you can use the three commands below instead
of copying a provider key, grant ID and ticket ID. You still choose the
question, pinned workload and maximum charge. Bob's saved contribution
identifies the view. If more than one other device pledged in that view,
Bob must add `--provider` and the chosen public key to `request`. Hiding
one of the grant files cannot make that choice for him.

```sh
# Bob, using the original home and a new public question
popperpad peershare ask next.json --equals 2 --stop 4
popperpad peershare pool request public "$POOL" next.json --max-charge 4
# Alice, with her local Peershare worker already enabled
popperpad peershare pool next public "$POOL" \
  --steps 4 --cpu-seconds 3 --memory-mib 128 --wall-seconds 20
# Bob, with the original question and original authorization
popperpad peershare pool collect public "$POOL" next.json --out checked.json
```

A repeat of `request` uses the same saved authorization for the pool and
exact question, even if exporting the ticket failed. Changing the
provider requires a separate explicit decision. The provider's `next`
recovers one missing public receipt first. Otherwise it takes the least
expensive affordable, unserved ticket that fits the supplied limits,
breaking ties by ticket ID. It skips interrupted jobs requiring explicit
retry. Each invocation can start at most one job and never enables a
worker. Continual cheap arrivals can delay large jobs. Use `serve` to
choose a particular ticket. `collect` reads the retained authorization
and checks the exact public answer without loading a signing key.

Both paths use the same public formats, original provider journal and
delivery checks. The three commands above eliminate three manually copied
IDs on the unique-provider path. They still require the public changes to
reach the other computer between steps. None of these commands requests
your next purchase automatically.

### Use explicit identifiers instead

Set `ALICE` to Alice's public key, and `GRANT` to the signed grant's
`ref`. Check the key independently. Bob can replay even a partial grant
after additional answers arrive. One service unit buys one candidate
position in the request domain. The price is the full search range even
when the answer is already known.

```sh
# Bob
popperpad peershare pool verify public "$POOL" "$ALICE" --grant "$GRANT"
popperpad peershare ask next.json --equals 2 --stop 4
popperpad peershare pool redeem public "$POOL" "$ALICE" "$GRANT" next.json --max-charge 4
```

Use the returned `ticket` ID as `TICKET`. Alice can choose to reply from
a local worker with `pool serve public "$POOL" "$TICKET"` and the same
four resource flags as `assist`. Or she can return a known answer.

```sh
# Alice
popperpad peershare pool return public "$POOL" "$TICKET" --rank 2
# Bob
popperpad peershare pool receipt public "$POOL" "$ALICE" "$GRANT" "$TICKET" --against next.json
```

The delivery binds the price, ticket, answer and remaining two units at
that moment. Other outstanding requests can exceed the balance. Alice's
original journal serializes accepted deliveries and checks the remaining
balance. Repeating the exact request or delivery returns the same receipt.
A fresh `ask` has a different ID and can authorize a separate charge.

## If a machine disappears

- An unchanged set of offers gives the same plan regardless of file order.
  A different offer set gives a new view. Use `--view` to stay on a saved
  snapshot. Never combine results across views. A snapshot describes offers
  seen by a reader. It makes no guarantee that everyone agreed or is online.
- An offer is immutable for this workload. The provider controls actual
  execution on every invocation. To change an offer, rotate membership
  or reassign abandoned work, make a new workload with fresh requests.
- `assist` and `serve` respect the same local controls and host checks as
  [individual donations](peershare.md). A stopped attempt must be inspected
  before using `--retry`. The owner must expressly enable the worker.
  Never donate work from a machine with unreliable cooling.
- On a lost public output, repeat the same operation on the same device.
  Completed results, grants and delivery receipts are saved privately
  before export. Conflicting public bytes cause a refusal. Incomplete runs
  can cost CPU again after an explicit retry. Copy only public files and
  keep uploads separate from private signing and service state.

## Limits

The plan maximizes declared points and count for one matching of up to
64 single-slot offers and 512 distinct mathematical requests sharing one
runtime. `--slots` caps assignments in the common plan. It cannot limit
unrelated copies or people. `--min-offers` makes a foreground operation
return without solving if too few offers have arrived. The folder scan
is bounded. Malformed files, missing evidence, deliberately withheld
answers, conflicting copies and many aliases can deny progress. A
requester controls the input list and priorities. No mechanism here
proves originality, time spent, a person's identity or future availability.

Shares use floor(budget × verified points / total verified points).
Unallocated fractions and the provider's own share stay with the provider.
The credits are personal, nontransferable promises of that provider's
service. They have no cash value or general redemption guarantee. A forked
disk or dishonest issuer can contradict a prior promise. If the original
issuer is unavailable, free verification still works from public copies.
The [design notes](architecture/decentralized-compute.md) distinguish
this profile from the team ledger and other research models.
