# Local signed market

A pad can hold bounties that anyone with a copy of the pad can check. Each step is
a signed event. Replaying the same log gives the same state, the same payouts and the
same refusals on every machine. Two pads can hold the same events in a different order;
[When copies differ](#when-copies-differ) says what follows from that.

No money is held here. The pad records who owes what to whom, in a unit the sponsor
names. Moving the money is left to whatever settles it: people, a bank, or later a
smart contract.

## A bounty from start to finish

```bash
popperpad market keygen --out sponsor.pem       # prints the account ref and the public key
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

The claim, its recipes and the evidence must already be in the pad you post to. Ref and
finding lists are sorted without repeats. A list holds at most 64 entries, and a text at
most 256 characters. The schemas are `schemas/v1/market_bounty.schema.json` and
`schemas/v1/market_event.schema.json`.

Terms are refused if a pad could never record that the last waiting period is over, that
is if the deadline, the challenge window and the resolution time together reach past the
year 9999.

To work on one bounty from two pads, send a [bundle](bundles.md) of it back and forth.

## Reading `show`

- The amounts are the ones that are enforced: the larger of the terms' and the policy's.
- `phase` is `draft` for terms that their sponsor has not signed. Anybody can store
  those. They promise nothing.
- `refused_events` lists what the rules refused at a point where it was tried.
- `untried_events` lists the events that lost to an earlier one, and those that follow an
  event this pad does not have.
- `unreadable` lists market objects that this version refuses, with the reason. Another
  version can have stored them. They count for nothing, and other bounties are not affected.
- `judge_by_epoch_s` is the last second in which a challenge can be judged.
- `last_event_is_in_the_future` means that the clock of whoever posted was ahead of
  yours. Do not rely on such a history.
- One damaged market object, or one changed log record, stops every bounty in the pad
  from being read. The error names it, and `popperpad doctor` lists all of them.

## What an event can and cannot say

An event names the bounty, the event before it, its time and one action, and is
signed by its author. Everything else is derived:

- The author is the key that signed. Nobody can submit, challenge or cancel for
  somebody else. The few Ed25519 public keys under which anyone can sign are refused.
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
  shared order, such as a chain, settles that. Until then, both can settle the bounty,
  and each pad's outbox then holds a payout. Pay a bounty once, whichever pad asks.
- An event does not count if the log recorded it before the time it claims. If that was
  only a slow clock, import the event again later: the new record counts from its own
  time.
- The log's times come from the clock of the pad's owner. In your own pad, nobody else
  can end a waiting period early by signing a later time. Somebody who gives you a whole
  pad directory can have done so. Ask for a bundle instead: importing it records your
  own time.
- `popperpad bundle export --all` leaves out the events that do not count and lists
  them. An import lists the events it brought that do not count in your pad.

## Money

`show` prints a net position per account and the atoms still locked. Their sum is
always zero. Each event also puts its money movements into the pad's outbox, in the
same commit, as `market_effect` entries. Events that arrive by import add no outbox
entries: the pad that posted them has those.

## Limits

- An author can sign an earlier time than the real one, as long as it is not before
  the previous event. Late work can look punctual until events are anchored outside
  the pad.
- **A sponsor can take work without paying for it.** Until something is handed in, the
  sponsor can cancel for free, up to the deadline. If you send your submission in a
  bundle, the sponsor can read it, cancel, and import it afterwards. In their pad, and
  in every pad that gets their copy first, the bounty is canceled and you are owed
  nothing. The sponsor also picks the verifier, and work that no verifier judges is not
  paid. Show finished work only to a sponsor and a verifier you trust.
- An accepted verifier's key can approve anything. A sponsor picks the verifiers and
  the treasury, so a dishonest sponsor can keep bonds. Read the terms before posting
  one.
- One person can hold many keys. Bonds make that cost something, not impossible. A
  submission that the verifier rejects gets its bond back, so handing in junk is free,
  and once anything was handed in the sponsor can no longer cancel.
- A submission can have one open challenge at a time. A submitter can fill that place
  with a challenge from a second key. If no verifier judges it in time, the submission
  stands.
- A challenge that no verifier judges in time loses its deposit, even if it was right.
- A verifier can approve a submission in the last second of the challenge window, which
  leaves no time to challenge it. Choose verifiers who answer, and who answer early.
- Evidence named by an event that came with a bundle can be missing from your pad.
  `popperpad doctor` reports it. Replaying the event does not.
- The key file is not encrypted. It is created so that only its owner can read it.
- Reading a bounty replays all of it, and each step rechecks the whole state. A
  bounty with hundreds of submissions takes seconds to read, and anybody can hand in
  that many. Other bounties are not slowed down, except in a `show` of all of them.
