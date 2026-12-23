# Local signed market

A pad can hold bounties that anyone with a copy of the pad can check. Each step is
a signed event. Replaying the events gives the same state, the same payouts and the
same refusals on every machine.

No money is held here. The pad records who owes what to whom, in a unit the sponsor
names. Moving the money is left to whatever settles it: people, a bank, or later a
smart contract.

## A bounty from start to finish

```bash
popperpad market keygen --out sponsor.pem       # prints the account ref the key controls
popperpad market open --pad ./pad --key sponsor.pem --bounty bounty.json
popperpad market submit --pad ./pad --key alice.pem <bounty_ref> \
  --recipe <recipe_ref> --verifier <verifier_ref> --evidence <evidence_ref> --bond 50
popperpad market verify --pad ./pad --key judge.pem <bounty_ref> s1 --accept
popperpad market challenge --pad ./pad --key bob.pem <bounty_ref> s1 \
  --finding fake_evidence --evidence <evidence_ref> --deposit 20
popperpad market resolve --pad ./pad --key judge.pem <bounty_ref> c1 --reject
popperpad market advance --pad ./pad --key alice.pem <bounty_ref>
popperpad market settle --pad ./pad --key alice.pem <bounty_ref>
popperpad market show --pad ./pad <bounty_ref>
```

`bounty.json` is a `popperpad/market/bounty/v1` object:

```json
{
  "schema": "popperpad/market/bounty/v1",
  "bounty_id": "parser-counterexample",
  "asset": "USD-cents",
  "payout_rule": "first_valid",
  "terms": {
    "sponsor_ref": "sha256:...",
    "claim_ref": "sha256:...",
    "context_ref": null,
    "reward_atoms": 1000,
    "minimum_submission_bond_atoms": 50,
    "deadline_epoch_s": 1798761600,
    "challenge_window_seconds": 604800,
    "accepted_recipe_refs": ["sha256:..."],
    "accepted_verifier_refs": ["sha256:..."]
  },
  "policy": {
    "minimum_bounty_atoms": 1,
    "minimum_submission_bond_atoms": 10,
    "minimum_challenge_deposit_atoms": 20,
    "slashable_findings": ["fake_evidence"],
    "treasury_ref": "protocol:treasury",
    "challenge_resolution_seconds": 604800
  }
}
```

The claim, its recipes and the evidence must already be in the pad. Ref and finding
lists are sorted without repeats. The schemas are
`schemas/v1/market_bounty.schema.json` and `schemas/v1/market_event.schema.json`.

## What an event can and cannot say

An event names the bounty, the event before it, its time and one action, and is
signed by its author. Everything else is derived:

- The author is the key that signed. Nobody can submit, challenge or cancel for
  somebody else.
- `verify` and `resolve` also need the verifier's receipt for the bounty's current
  state. If another event lands first, the verifier signs again.
- `settle` names no payee. The whole reward goes to the submission that was handed
  in first among those still valid when the challenge window closes.

The rules themselves are the ones in `core/market.py`. The code that turns events
into those rules is `core/market_events.py`. Both are pure.

## When copies differ

Two people can extend the same bounty in separate copies of a pad. After the copies
are merged, several events may follow the same one. The earliest valid one in the
log counts, and the others are ignored or listed as refused.

- Adding events to a log can only extend what was already decided, never change it.
  `formal/PopperPadMarketReplay.lean` proves this for logs of any length.
- Two logs that recorded competing events in a different order can disagree. Only a
  shared order, such as a chain, settles that.
- An event recorded before the time it claims never counts, so nobody can end a
  waiting period early by signing a later time.

## Money

`show` prints a net position per account and the atoms still locked. Their sum is
always zero. Each event also puts its money movements into the pad's outbox, in the
same commit, as `market_effect` entries. Events that arrive by import add no outbox
entries: the pad that posted them has those.

## Limits

- An author can sign an earlier time than the real one, as long as it is not before
  the previous event. Late work can look punctual until events are anchored outside
  the pad.
- An accepted verifier's key can approve anything. A sponsor picks the verifiers and
  the treasury, so a dishonest sponsor can keep bonds. Read the terms before posting
  one.
- One person can hold many keys. Bonds make that cost something, not impossible.
- The key file is not encrypted. It is created so that only its owner can read it.
- Reading a bounty replays all of it, and each step rechecks the whole state. A
  bounty with hundreds of submissions takes seconds to read.
