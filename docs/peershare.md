# Peershare

Ask anyone for help, donate a result, or recheck one yourself. The only
things you exchange are a small request file, its ID and a small answer
file. No team, payment, login, elected verifier or always-on machine.
Send the files by a channel you choose. The CLI never sends them for you.

**Sharing a queue across devices?** [Start a pool](peershare-pools.md)
to divide public requests, recheck replies automatically and optionally
earn credits redeemable from an individual provider.

The [design and rollout plan](architecture/decentralized-compute.md)
explains optional rewards and transferable credits. The
[qualification record](architecture/peershare-qualification.md) covers
scheduling, payment models and their limits.

## Ask on one machine

```sh
popperpad peershare ask q.json --squares 65
```

Give the other person `q.json` and the printed `request` ID, including
`sha256:`. Keep your copy of that ID. A request uses a fresh temporary key.
A signature binds the question to that key. It says nothing about the
sender's identity. Use a separate trusted channel for the ID when you care
who asked. Running `ask` again gives you a new ID.

## Help from another machine

Set `REQUEST` to the ID. First inspect the exact numeric problem, runtime
hash and upper bound on steps.

```sh
popperpad peershare inspect q.json "$REQUEST"
```

Read the structured `statement`. The free text in `question` comes from
the sender. The only supported searches are for two natural squares and
the least natural rank in a bounded interval. For 65, either 1² + 8² or
4² + 7² works. If you already know an answer, you need no worker.

```sh
popperpad peershare answer q.json "$REQUEST" a.json --pair 1 8
```

Or donate one run on a healthy, plugged-in Linux or macOS machine with
the same installed kernel. Pick your own budget. In this example the
problem has six candidate positions. The worker starts disabled and needs
a new foreground command for each job. Enabling it starts no background
process. Use a fresh output filename.

```sh
popperpad peershare worker enable
popperpad peershare solve q.json "$REQUEST" b.json \
  --steps 6 --cpu-seconds 3 --memory-mib 128 --wall-seconds 20
popperpad peershare worker status
popperpad peershare worker disable
```

Send back `a.json` or `b.json`. No other files are needed. A missing
witness for a sum of two squares gives no accepted answer. For a rank
problem, `--rank N` or `--empty` must agree with the exact predicate
and the whole half-open interval. For example, the answer to
`ask rank.json --mod 7 6 --start 7 --stop 21` is 13. The answer 20
also satisfies the congruence but fails the least-rank check.

## Check on the original machine

```sh
popperpad peershare check a.json --against q.json
```

Keep your original question on the requesting machine. This command
rechecks the signed request and answer and compares the returned question
byte for byte with the one you kept. It also checks the math. Protect the
local copy and review the structured predicate you actually want verified.

If you have only the request ID, use the shorter pin instead.

```sh
popperpad peershare check a.json --request "$REQUEST"
```

This checks the signed problem by digest and replays the math locally.
Anyone can do the same, even after both original machines go offline.
An answer to a reissued question with the same numbers fails this check.
Two correct solutions can have different publication roots. To cite and
verify just one publication, keep its `citation.bundle` as `ROOT`.

```sh
popperpad peershare check a.json --root "$ROOT" --export verified
```

The export is compatible with the [independent Rust reader](../rust/popperpad-bundle/README.md).
You can also check an existing [public bundle](peer-compute.md#check-and-share-for-free)
by root without first creating a request. For Lean Init terms see the
[free proof reader](peer-compute.md#check-a-lean-proof-without-joining-a-group).

## Decide whom to help

When you have more requests than capacity, ask for local advice. This is
optional. You can answer any request directly, and every reader can check
for free. In this example Alice and Bob each have a question. You have
already received a useful answer from Bob to an earlier question.

```sh
popperpad peershare plan --steps 100 --turn 0 \
  --want alice alice.json "$ALICE_REQUEST" \
  --want bob bob.json "$BOB_REQUEST" \
  --helped-by bob previous-answer.json "$MY_PREVIOUS_REQUEST"
```

Use your own contact labels and request IDs. An ID after `--helped-by`
must be an earlier **request ID you kept**. You decide whom to thank.
The CLI checks the exact reply against the question. It cannot tell who
sent a file or whether they copied it. Never import a peer's self-declared
score. Supply just the useful recent replies you wish to remember. Omitting
the history starts with everyone equal. No contacts or history are saved.
Renaming, signing again or finding a second witness for the same predicate
cannot add another point in the same history.

Read `selected`, `due`, `skipped` and `score_loss`. Requests with a
different worker version or more steps than allowed are skipped. Bad pins,
invalid answers, repetition and ambiguous attribution fail the preview.
At most 64 distinct contacts and 512 distinct historical replies are read.
There is one current question per contact. Verify one result and share it
with everyone who needs the same answer.

Increment `--turn` for each successive decision. The default is one
suggestion. Every fourth turn, one slot is guaranteed to the next eligible
label in alphabetical order. The other places favor past help. Set
`--slots` and `--interval` from 1 to 64 to change these choices. With
one slot and interval 1 the policy is round robin. A preview reserves
nothing and starts no work. Use the appropriate `answer` or `solve` command
yourself. Your local resource limits and right to say no still apply.

The guarantee concerns the suggestions over successive turns with the
same eligible names, slot count and interval. Changes in scores are fine.
A changing group, skipped turns or a reset turn counter can prevent a turn.
The local score has no cash value and cannot be spent or vouched for by
a stranger.

## Local controls and limits

Use `popperpad peershare --home DIR worker status` to inspect another
private workspace. The default is `~/.popperpad-peershare`. Only `worker enable` initializes worker state. Controls live under `peershare/` within
that home. This keeps team and Peershare opt-in separate. The two workers
share the one-worker lock if you deliberately select the same home. A
different home has its own lock, so this is no machine-wide resource cap.
From a second terminal with the same home, use `worker pause`, `resume`,
`cancel` or `disable`. A pause uses up wall time. Cancel stops the current
attempt. Disable also prevents future launches.

The controller checks local memory, power and thermal readings. Missing
required readings withhold permission. The child gets numeric inputs and
the installed arithmetic code only. An unrecognized runtime cannot run.
A math answer can still be supplied manually and checked. Local limits,
polling and bounded chunks cannot guarantee instantaneous stops or safe
operation on broken hardware. Use only a healthy machine for donations.

Files contain public statements, results and metadata. Keep private data
out. Use trusted local output directories. A sender cannot set your paths,
budgets or consent. An answer is reproducible mathematical evidence. It
does not certify who did work, how long it took or entitlement to credits.
There is no public listener, automatic file download or value transfer in
these commands.
