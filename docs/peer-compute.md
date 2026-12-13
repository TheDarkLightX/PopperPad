# Share compute with trusted peers

For a direct exchange without a team, see [Peershare](peershare.md).
The [decentralization plan](architecture/decentralized-compute.md) separates
free participation, team credits and experimental portable payments.
You can work from a file, keep the requester offline, and independently
verify any number of answers for free.

Use a second machine to work on a small, published math problem. The requester can
stay idle while a worker pulls one job, returns an answer, and collects the
agreed team credits. Anyone with a saved bundle can check the math offline.

This is an experimental CLI for a closed team on a trusted LAN or VPN. Only
two numeric problem types are available. Keep private data out of the topic
and question. Anyone who can reach the service can read published jobs,
public keys, prices and completed results. Keep the port off the public Internet.

## Check and share for free

You can do this on a disconnected machine with PopperPad installed. Skip
`init`, enrollment, worker setup and funding. For example, Alice can publish a
candidate proof of 1² + 8² = 65 in one local file. The command checks the
arithmetic first. It sends nothing and refuses to overwrite a file.

```sh
popperpad peer share squares.json --squares 65 --pair 1 8
```

Share the file through any channel you choose. Give Bob the printed
`citation.bundle` reference, including `sha256:`. Bob sets `ROOT` to the
reference he wants to check. A separately obtained reference lets him
check that he received the intended publication.

```sh
popperpad peer check squares.json "$ROOT"
```

Bob can copy the same file to anyone. He can also add `--export checked`
to produce the native directory for another verifier. A reader with a
previously exported team result can make an identical single-file copy
with `popperpad peer verify checked "$ROOT" --share copy.json`.

For rank problems, supply the least rank in the half-open interval or
claim that the interval has no answer. Both claims are checked exactly.

```sh
popperpad peer share rank.json --mod 7 6 --start 7 --stop 20 --rank 13
popperpad peer share absent.json --equals 10 --stop 10 --empty
```

Read the structured `statement` and `output`. The original question is
publisher text. A square witness proves existence only. The offline
publisher uses a fresh signing key and discards it. Its scope cannot be a
team issuer. The check needs no private key and grants no credits, consent,
or right to run code. A file copied from a team includes its original public
claim, key and scope. Share only material you intend to disclose.

## Check a Lean proof without joining a group

Anyone with the [native reader](../rust/popperpad-bundle/README.md) and a
trusted installation of Lean 4.30.0 can replay a supported Init proof offline.
No peer key, funded request, Pad, signed manifest or network is involved.
Build the reader once. Set `LEAN` to the **absolute path of your local Lean
executable** from the pinned release. On a healthy machine, try a direct check.

```sh
cargo build --locked --release --manifest-path rust/popperpad-bundle/Cargo.toml
READER=rust/popperpad-bundle/target/release/popperpad-bundle
printf '%s\n' 'Nat.add_comm 1 2' > proof.txt
"$READER" check-proof "$LEAN" '1 + 2 = 2 + 1' < proof.txt
```

Share the statement and proof file. Each reader reviews the intended
proposition and supplies it locally. The result binds the statement, exact
proof bytes and pinned compiler revision. Recheck the file yourself. Anyone
can copy or invent output text. A successful check grants no payment rights
and a failure to verify does not disprove the statement.

Only single-line, bounded applications of selected Init names with an
empty axiom census qualify. The executable and type argument are trusted
local inputs. Avoid unreviewed statements, tool paths and downloaded
options files. This command runs your installed compiler with limits.
Use an isolated, resource-limited account for outside material. It provides
no general sandbox or background execution. The team verifier still has
its own manifest, authors, lemma dependencies and axiom policy.

## Install the same revision on each machine

Use Python 3.10 or later on a POSIX filesystem with owner-only permissions.
Use a fresh environment and a healthy worker with functioning cooling.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install .
popperpad peer doctor
```

Compare the printed `runtime` hashes on both machines. A difference means
the local arithmetic programs differ. Install the same revision and post
a fresh job if necessary. The optimized worker changes this hash. Existing
signed jobs need their original matching worker. To replace a pending job,
wait for any live lease to end, check the status, cancel the open job and
post a new one. Never edit the signed record.

The diagnostic samples local sensors once without
creating an identity, running a job or granting consent. A clear sample alone
does not establish that the sandbox works or the machine is safe to run.

On Linux the worker requires libseccomp.so.2, idle scheduling, readable CPU
temperature, memory pressure and power sensors. On a MacBook, plug in AC
power. The experimental macOS worker requires nominal thermal state, memory
headroom, process limits and the system sandbox. Check compatibility on your
specific machine. Missing readings, unsupported isolation and refused limits
block work. A machine that cannot work can still act as a requester or reader.
Keep the worker disabled on a machine with cooling problems.

## Connect a requester, a service and a worker

1. On the requester, create a command identity. Save the returned public
   `key` as `OWNER`. Keep secret keys on the device that created them.

   ```sh
   popperpad peer --home ~/.pp-owner init --client-only
   ```

2. Run the service under a separate account or on a separate host that
   cannot access the owner's files. Set `OWNER` to the verified public key
   and `LAN_IP` to that host's numeric LAN address. Issue the team's initial
   supply once. Zero is fine for gifts and barter.

   ```sh
   popperpad peer --home ~/.pp-service init --owner "$OWNER" --credits 100
   popperpad peer --home ~/.pp-service serve --host "$LAN_IP" --port 4747
   ```

   Keep the foreground service running. It prints a `peer` link of the form
   `pp://KEY@IP:PORT`. Share the complete link over a trusted channel. Check
   its key against the service's `issuer` value. Set `PEER` to that link on
   each client. The actor and issuer are different keys. Without `--host`
   the service listens only on loopback. A plain `init --credits 100`
   creates both roles in one home for local experiments with weaker isolation.

3. On the worker, create a separate identity. Send only its public `key`
   to the owner. Call that key `WORKER`.

   ```sh
   popperpad peer --home ~/.pp-worker init --client-only
   ```

4. On the owner machine, grant permission and request one answer worth
   five credits. Set `JOB` to the returned `job` including the `sha256:` prefix.

   ```sh
   popperpad peer --home ~/.pp-owner allow "$PEER" "$WORKER" worker
   popperpad peer --home ~/.pp-owner post "$PEER" math --squares 65 \
     --worker "$WORKER" --mode credit --amount 5
   ```

5. On the worker, inspect the publication and confirm the publisher, price,
   worker and scope. Choose caps you accept. These examples are small test
   jobs. No work begins merely because the issuer enrolled your key.

   ```sh
   popperpad peer find "$PEER" math
   popperpad peer show "$PEER" "$JOB"
   popperpad peer --home ~/.pp-worker worker enable
   popperpad peer --home ~/.pp-worker work "$PEER" "$JOB" --mode credit \
     --minimum 5 --steps 32 --cpu-seconds 2 --memory-mib 128 \
     --wall-seconds 120 --network-kib 1024
   popperpad peer --home ~/.pp-worker worker disable
   popperpad peer --home ~/.pp-worker balance "$PEER"
   ```

   The worker searches for natural numbers a ≤ b with a² + b² = 65.
   A valid answer is [1, 8]. A missing witness earns nothing. For a bounded
   rank job, replace `--squares 65` with `--mod 7 6 --stop 32` or
   `--equals 6 --start 0 --stop 32`. Rank intervals exclude the upper bound.
   The whole interval must fit the step cap. A verified empty rank interval
   result can be a valid answer when no rank satisfies the predicate.

6. On the requester, fetch and independently check the answer. Save
   `citation.bundle` as `ROOT`. Choose a new directory for each export.

   ```sh
   popperpad peer result "$PEER" "$JOB" --export checked-answer
   popperpad peer verify checked-answer "$ROOT" --archive ./science-pad
   ```

   The second command works offline. Save its `artifact` reference. Reopen
   with `popperpad peer archived ./science-pad "$ARTIFACT"`. An archive
   records evidence without promoting a Pad claim to true.

## Choose what to exchange

| Terms on the publication | Worker consent | Result |
| --- | --- | --- |
| `--mode gift` | `--mode gift --minimum 0` | No credits or debt change. |
| `--mode credit --amount 5` | `--mode credit --minimum 5` | Five existing credits move into escrow at publication. The verified worker earns them once. |
| `--mode barter --amount 3 --worker "$WORKER"` | `--mode barter --minimum 3 --limit 4` | The requester may owe this worker at most four units after completion. |

Credits are integers scoped to one trusted issuer. They have no cash
redemption or cross-team transfer mechanism. To spend earned credits or
request a return favor, the worker needs role `both`. An owner may seed a
requester from the owner's available balance.

```sh
popperpad peer --home ~/.pp-owner allow "$PEER" "$WORKER" both
popperpad peer --home ~/.pp-owner allocate "$PEER" "$WORKER" --amount 10
popperpad peer --home ~/.pp-worker balance "$PEER" --with-peer "$OWNER"
```

Barter is bilateral. If Alice owes Bob three units, Bob can post a job
targeted at Alice for three. Alice can accept that job with `--limit 0`.
Completion nets the line to zero. Only one pending barter job per pair is
allowed. Use `balance --with-peer` to inspect `owe` and `owed`. The issuer
cannot force anyone to perform a return favor.

## Coordinate several devices

Omit `--worker` on a gift or credit order to make it available to enrolled
workers. Publish separate jobs for concurrent work. Preview a maximum number
of distinct assignments for a single issuer, publisher, mode, price floor and
problem type. Each device contributes its public key and maximum steps.

```sh
popperpad peer plan "$PEER" math --publisher "$OWNER" --mode credit \
  --minimum 5 --kind squares --device "$WORKER" 32 --device "$SECOND" 128
```

The plan is a snapshot of the returned offers. It cannot know local power,
current consent, account eligibility or future contention. It reserves
nothing. Send each worker the proposed job ID for independent inspection.
For a single device, an enabled operator can instead wait for one match.

```sh
popperpad peer --home ~/.pp-worker take "$PEER" math --publisher "$OWNER" \
  --mode credit --minimum 5 --kind squares --wait-seconds 60 \
  --steps 32 --cpu-seconds 2 --memory-mib 128 --wall-seconds 120
```

From a second terminal use `popperpad peer --home ~/.pp-worker worker status`
or replace `status` with `pause`, `resume`, `cancel` or `disable`. A pause
withholds subsequent chunks. The lease and wall clocks continue. Cancel
interrupts the current run. Disable also prevents future work until explicitly
enabled. A lost worker can leave a stale last status. Check the order with
the issuer before taking further action.

## Recover from interruptions

- If a reply is lost, use `popperpad peer --home ~/.pp-owner requests` and
  `popperpad peer --home ~/.pp-owner retry "$PEER" "$REQUEST"` on the
  original device. Use its actual home. Reissuing a post or allocation creates
  a new signed request and could spend twice. A retry never restarts a child.
- Save the signed reply using `popperpad peer --home ~/.pp-owner receipt
  "$REQUEST" --export ack.json`. Check it offline with `popperpad peer
  check-receipt ack.json --issuer "$ISSUER" --request "$REQUEST"`.
  This establishes what that issuer acknowledged at a given head.
- An owner, publisher or named target can `cancel "$PEER" "$JOB"` when
  there is no live lease. After expiry use `expire "$PEER" "$JOB"` or
  `close-expired "$PEER" --limit 16` from a command identity. Closure
  returns reserved credits to the publisher. Expiry alone doesn't append a
  refund. Use `allow "$PEER" "$WORKER" none` to revoke a role.
- Keep a recent acknowledged `head` separately. On restart pass
  `--expected-head "$HEAD"` to `serve` to require that prefix. A restart
  fences old leases. The CLI uses a single original voter disk. Never start
  a second issuer from a copied directory or present a stale backup as current.
  A mirror cannot replace the issuer's ledger.

## Find a holder and keep another copy

An optional entry service can allow `serve --introduce math "$HOLDER_ISSUER"`.
The holder runs `announce "$ENTRY" math "$HOLDER_LINK" --sequence 1` from
its serving home. Use increasing sequence numbers. Introductions last at
most 15 minutes. `find "$ENTRY" math --network "$TEAM_CIDR"` follows at
most one hop and 16 referrals within the caller's network policy. The default
permits only the entry's IP. Verify each returned issuer independently.

After `result` materializes a citation, an independent serving home can copy
it. Give readers both full links and the root through a trusted channel.

```sh
popperpad peer --home ~/.pp-mirror mirror "$PEER" "$ROOT"
popperpad peer open "$PEER" "$ROOT" --also "$MIRROR" --network-kib 1024
```

The mirror must be initialized and served separately. Up to three fallback
links share one application-byte budget. Every copy is checked against the
same root. See [architecture and verification](architecture/peer-compute.md).
