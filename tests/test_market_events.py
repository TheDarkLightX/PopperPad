"""Signed market events: who may do what, one replay for every order, and money that adds up."""
from __future__ import annotations

import itertools
import json
import os
import stat

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, NoEncryption, PrivateFormat

from popperpad import cli
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.market import BountyPhase, BountyTerms, MarketPolicy
from popperpad.core.market_events import (
    Bounty,
    MarketEvent,
    RecordedEvent,
    apply_market_event,
    event_json,
    event_signing_bytes,
    locked_atoms,
    net_positions,
    open_book,
    parse_bounty,
    parse_market_event,
    replay_bounty,
    verdict_signing_bytes,
    verdict_statement,
)
from popperpad.core.result import Reject
from popperpad.core.values import Amount, freeze_json, thaw_json
from popperpad.market_book import Market, MarketKey
from popperpad.outbox import Outbox
from popperpad.pad import PopperPad
from popperpad.refs import ValidationError
from popperpad.validate import validate_object

CLAIM, RECIPE, EVIDENCE = ("sha256:" + c * 64 for c in "abc")
SPONSOR, ALICE, BOB, JUDGE = (MarketKey(Ed25519PrivateKey.from_private_bytes(bytes([n] * 32))) for n in range(1, 5))
DEADLINE, WINDOW, RESOLUTION = 100, 50, 30
LATE = DEADLINE + WINDOW + RESOLUTION + 100


def bounty(claim=CLAIM, recipe=RECIPE, **changes):
    terms = {
        "sponsor_ref": SPONSOR.ref,
        "claim_ref": claim,
        "context_ref": None,
        "reward_atoms": 1000,
        "minimum_submission_bond_atoms": 50,
        "deadline_epoch_s": DEADLINE,
        "challenge_window_seconds": WINDOW,
        "accepted_recipe_refs": [recipe],
        "accepted_verifier_refs": [JUDGE.ref],
    }
    policy = {
        "minimum_bounty_atoms": 1,
        "minimum_submission_bond_atoms": 10,
        "minimum_challenge_deposit_atoms": 20,
        "slashable_findings": ["fake_evidence"],
        "treasury_ref": "protocol:treasury",
        "challenge_resolution_seconds": RESOLUTION,
    }
    whole = {
        "schema": "popperpad/market/bounty/v1",
        "bounty_id": "b1",
        "asset": "USD-cents",
        "payout_rule": "first_valid",
        "terms": {**terms, **{k: v for k, v in changes.items() if k in terms}},
        "policy": {**policy, **{k: v for k, v in changes.items() if k in policy}},
    }
    whole.update({k: v for k, v in changes.items() if k in whole})
    return whole


def ref_of(raw):
    return sha256_bytes(canonical_json_bytes(raw))


def submit(name, bond=50, evidence=EVIDENCE):
    return {"kind": "submit", "submission_id": name, "recipe_ref": RECIPE, "verifier_ref": JUDGE.ref,
            "evidence_refs": [evidence], "artifact_refs": [], "bond_atoms": bond}


def challenge(name, submission, deposit=20):
    return {"kind": "challenge", "challenge_id": name, "submission_id": submission,
            "finding_kind": "fake_evidence", "evidence_refs": [EVIDENCE], "deposit_atoms": deposit}


def verify(submission, accepted=True):
    return {"kind": "verify", "submission_id": submission, "accepted": accepted}


def resolve(name, upheld):
    return {"kind": "resolve", "challenge_id": name, "upheld": upheld}


def signed(book, action, key, now):
    if action["kind"] in ("verify", "resolve"):
        statement = verdict_statement(book, action)
        message = b"nothing to judge" if statement is None else verdict_signing_bytes(statement)
        action = {**action, "receipt_signature_hex": key.sign(message).hex()}
    unsigned = MarketEvent(book.bounty_ref, book.head_ref, now, freeze_json(action), key.public_bytes)
    return thaw_json(event_json(unsigned, key.sign(event_signing_bytes(unsigned))))


def step(book, action, key, now):
    raw = signed(book, action, key, now)
    event = parse_market_event(raw)
    assert isinstance(event, MarketEvent), event
    return raw, apply_market_event(book, ref_of(raw), event)


def play(raw_bounty, moves):
    """The signed events of a run in which every move is accepted, and the final book."""

    book = open_book(ref_of(raw_bounty), parse_bounty(raw_bounty))
    events = []
    for action, key, now in moves:
        raw, decision = step(book, action, key, now)
        assert not isinstance(decision, Reject), decision
        events.append(raw)
        book = decision.next_state
    return events, book


OPEN = ({"kind": "open"}, SPONSOR, 1)
WHOLE_RUN = [
    OPEN,
    (submit("z-alice"), ALICE, 5),
    (submit("a-bob", bond=60), BOB, 5),
    (verify("z-alice"), JUDGE, 6),
    (verify("a-bob"), JUDGE, 6),
    (challenge("c1", "z-alice"), BOB, 7),
    (resolve("c1", False), JUDGE, 8),
    ({"kind": "advance"}, BOB, LATE),
    ({"kind": "settle"}, BOB, LATE),
]


def read(raws, recorded_at=LATE):
    return tuple(RecordedEvent(ref_of(raw), parse_market_event(raw), recorded_at) for raw in raws)


def test_the_first_submission_is_paid_even_if_another_name_sorts_before_it():
    _events, book = play(bounty(), WHOLE_RUN)
    assert book.state.phase is BountyPhase.SETTLED
    assert dict(net_positions(book.effects)) == {
        SPONSOR.ref: -1000, ALICE.ref: 1000, BOB.ref: -20, "protocol:treasury": 20,
    }
    assert locked_atoms(book.state) == 0


def test_the_settlement_names_the_event_it_follows():
    events, book = play(bounty(), WHOLE_RUN)
    assert book.state.settlement_ref == ref_of(events[-2])


def test_every_order_of_the_events_replays_to_the_same_book():
    raw = bounty()
    events, book = play(raw, WHOLE_RUN[:5])
    applied = tuple(ref_of(event) for event in events)
    for order in itertools.permutations(read(events)):
        history = replay_bounty(ref_of(raw), parse_bounty(raw), order)
        assert (history.book, history.applied, history.refused) == (book, applied, ())


def test_a_longer_log_never_changes_what_a_shorter_one_decided():
    """Two pads extended the same bounty differently. Merging them in any order keeps every earlier decision."""

    raw = bounty()
    offer, bounty_ref = parse_bounty(raw), ref_of(raw)
    shared, book = play(raw, [OPEN])
    left, _ = step(book, submit("s1"), ALICE, 5)
    right, after_right = step(book, submit("s1", bond=60), BOB, 4)
    right_next, _ = step(after_right.next_state, verify("s1"), JUDGE, 6)
    too_small, refused = step(book, submit("s2", bond=49), BOB, 5)
    assert isinstance(refused, Reject)
    log = read([*shared, left, right, right_next, too_small])
    ends = set()
    for order in itertools.permutations(log):
        decided = ()
        for length in range(len(order) + 1):
            applied = replay_bounty(bounty_ref, offer, order[:length]).applied
            assert applied[: len(decided)] == decided
            decided = applied
        ends.add(decided)
    opened = ref_of(shared[0])
    assert ends == {(opened, ref_of(left)), (opened, ref_of(right), ref_of(right_next))}


def test_a_refused_event_does_not_block_a_later_valid_one():
    raw = bounty()
    shared, book = play(raw, [OPEN])
    bad, _ = step(book, submit("s1", bond=49), ALICE, 5)
    good, _ = step(book, submit("s1"), ALICE, 5)
    history = replay_bounty(ref_of(raw), parse_bounty(raw), read([*shared, bad, good]))
    assert history.applied == (ref_of(shared[0]), ref_of(good))
    assert [(r.event_ref, r.reason.code) for r in history.refused] == [(ref_of(bad), "INSUFFICIENT_AMOUNT")]


def shape_of(book):
    """A book without the refs that only say which path led to it."""

    state = book.state
    return (
        state.phase, state.escrow_locked.atoms, state.payable_submission_ids, book.last_time,
        tuple((s.submission_id, s.submitter_ref, s.status, s.bond_locked.atoms) for s in state.submissions),
        tuple((c.challenge_id, c.challenger_ref, c.status, c.deposit_locked.atoms) for c in state.challenges),
        net_positions(book.effects),
    )


def test_an_event_from_the_future_never_counts():
    """Signing a later time must not close the challenge window before it is over."""

    raw = bounty()
    shared, book = play(raw, [OPEN, (submit("s1"), ALICE, 5), (verify("s1"), JUDGE, 6)])
    early, accepted = step(book, {"kind": "advance"}, ALICE, LATE)
    assert accepted.next_state.state.phase is BountyPhase.PAYABLE
    dispute, _ = step(book, challenge("c1", "s1"), BOB, 7)
    log = (*read(shared), *read([early], recorded_at=LATE - 1), *read([dispute]))
    history = replay_bounty(ref_of(raw), parse_bounty(raw), log)
    assert history.applied[-1] == ref_of(dispute)
    assert [(r.event_ref, r.reason.code) for r in history.refused] == [(ref_of(early), "NOT_YET_HAPPENED")]
    on_time = replay_bounty(ref_of(raw), parse_bounty(raw), (*read(shared), *read([early], recorded_at=LATE)))
    assert on_time.applied[-1] == ref_of(early)


def test_money_adds_up_in_every_reachable_book():
    """Every sequence of these moves by either of two people: totals plus what is locked is always zero."""

    moves = [
        {"kind": "open"}, submit("s1"), submit("s2", bond=60), verify("s1"), verify("s1", False),
        challenge("c1", "s1"), resolve("c1", True), resolve("c1", False),
        {"kind": "advance"}, {"kind": "settle"}, {"kind": "cancel"},
    ]
    raw = bounty()
    seen = set()
    todo = [open_book(ref_of(raw), parse_bounty(raw))]
    phases, refusals = set(), 0
    while todo:
        book = todo.pop()
        phases.add(book.state.phase)
        assert sum(net_positions(book.effects).values()) + locked_atoms(book.state) == 0
        for action, key, now in itertools.product(moves, (SPONSOR, JUDGE), (5, LATE)):
            if now < book.last_time:
                continue
            _raw, decision = step(book, action, key, now)
            if isinstance(decision, Reject):
                refusals += 1
                continue
            following = decision.next_state
            shape = shape_of(following)
            if shape not in seen:
                seen.add(shape)
                todo.append(following)
    assert phases == set(BountyPhase)
    assert (len(seen), refusals) == (197, 6074)


@pytest.mark.parametrize("action, key", [
    ({"kind": "open"}, ALICE),
    ({"kind": "open"}, JUDGE),
])
def test_only_the_sponsor_opens(action, key):
    raw = bounty()
    _event, decision = step(open_book(ref_of(raw), parse_bounty(raw)), action, key, 1)
    assert decision.code == "POLICY_MISMATCH"


def test_only_the_sponsor_cancels_and_only_the_named_verifier_judges():
    _events, opened = play(bounty(), [OPEN])
    assert step(opened, {"kind": "cancel"}, ALICE, 5)[1].code == "POLICY_MISMATCH"
    assert step(opened, {"kind": "cancel"}, SPONSOR, 5)[1].next_state.state.phase is BountyPhase.CANCELED
    _events, submitted = play(bounty(), WHOLE_RUN[:2])
    for key in (SPONSOR, ALICE, BOB):
        assert step(submitted, verify("z-alice"), key, 6)[1].code == "INVALID_EVIDENCE"
    _events, challenged = play(bounty(), WHOLE_RUN[:6])
    for key in (SPONSOR, ALICE, BOB):
        assert step(challenged, resolve("c1", True), key, 8)[1].code == "POLICY_MISMATCH"


def test_a_verdict_counts_only_for_the_state_it_was_given_on():
    raw = bounty()
    events, submitted = play(raw, WHOLE_RUN[:2])
    receipt = signed(submitted, verify("z-alice"), JUDGE, 6)["action"]["receipt_signature_hex"]
    _more, later = play(raw, WHOLE_RUN[:3])
    moved = {**verify("z-alice"), "receipt_signature_hex": receipt}
    unsigned = MarketEvent(later.bounty_ref, later.head_ref, 6, freeze_json(moved), JUDGE.public_bytes)
    event = parse_market_event(thaw_json(event_json(unsigned, JUDGE.sign(event_signing_bytes(unsigned)))))
    assert apply_market_event(later, "sha256:" + "0" * 64, event).code == "INVALID_EVIDENCE"


@pytest.mark.parametrize("name", ["verify", "resolve"])
def test_judging_something_that_does_not_exist_is_refused(name):
    _events, opened = play(bounty(), [OPEN])
    action = verify("nobody") if name == "verify" else resolve("nothing", True)
    assert step(opened, action, JUDGE, 5)[1].code == "UNKNOWN_ENTITY"


def test_events_must_follow_the_head_of_their_own_bounty_and_time():
    events, book = play(bounty(), WHOLE_RUN[:2])
    _first, before = play(bounty(), [OPEN])
    stale, _ = step(before, submit("s9"), BOB, 6)
    assert apply_market_event(book, ref_of(stale), parse_market_event(stale)).code == "STALE_EVENT"
    other = open_book(ref_of(bounty(bounty_id="b2")), parse_bounty(bounty(bounty_id="b2")))
    foreign = signed(other, {"kind": "open"}, SPONSOR, 9)
    assert apply_market_event(book, ref_of(foreign), parse_market_event(foreign)).code == "WRONG_BOUNTY"
    assert step(book, submit("s9"), BOB, 4)[1].code == "TIME_WENT_BACK"


def changed_values(value):
    if isinstance(value, bool):
        return [not value]
    if isinstance(value, int):
        return [value + 1, True, float(value)]
    if isinstance(value, str):
        return [value + "x", value[:-1], value.upper() + " ", None]
    if isinstance(value, list):
        return [[*value, value[0]], [], None] if value else [[EVIDENCE], None]
    return [None]


def test_no_field_can_be_changed_after_signing():
    raw = bounty()
    events, _book = play(raw, WHOLE_RUN)
    tried = 0
    for event in events:
        assert isinstance(parse_market_event(event), MarketEvent)
        for part in (None, "action"):
            target = event if part is None else event["action"]
            for name, value in target.items():
                if isinstance(value, dict):
                    continue
                options = [v for v in changed_values(value) if v != value or type(v) is not type(value)]
                for changed in [{**target, name: v} for v in options] + [
                    {k: v for k, v in target.items() if k != name}, {**target, "extra": 1}
                ]:
                    forged = changed if part is None else {**event, "action": changed}
                    assert isinstance(parse_market_event(forged), Reject), forged
                    with pytest.raises(ValidationError):
                        validate_object(forged)
                    tried += 1
    assert tried > 300


@pytest.mark.parametrize("bad", [
    None, [], "x", {}, {"schema": "popperpad/market/event/v1"},
    {**bounty(), "extra": 1}, bounty(asset=""), bounty(asset=5), bounty(payout_rule="sponsor_decides"),
    bounty(reward_atoms=0), bounty(reward_atoms=-1), bounty(reward_atoms=1.0), bounty(reward_atoms=True),
    bounty(reward_atoms=2**128), bounty(deadline_epoch_s=-1), bounty(deadline_epoch_s=2**64),
    bounty(sponsor_ref="alice"), bounty(claim_ref=CLAIM + "\n"), bounty(context_ref=""),
    bounty(accepted_recipe_refs=[]), bounty(accepted_recipe_refs=[RECIPE, RECIPE]),
    bounty(accepted_recipe_refs=[RECIPE, CLAIM]), bounty(accepted_verifier_refs="x"),
    bounty(slashable_findings=[]), bounty(slashable_findings=[1]), bounty(treasury_ref=""),
    bounty(bounty_id="no spaces"), bounty(bounty_id=""), bounty(terms=None), bounty(policy=[]),
    bounty(schema="popperpad/market/bounty/v2"),
])
def test_malformed_bounties_are_refused(bad):
    refused = parse_bounty(bad)
    assert isinstance(refused, Reject) and refused.code == "INVALID_BOUNTY"


def test_a_well_formed_bounty_is_read_exactly():
    assert parse_bounty(bounty(context_ref=EVIDENCE)) == Bounty(
        terms=BountyTerms(
            bounty_id="b1", sponsor_ref=SPONSOR.ref, claim_ref=CLAIM, context_ref=EVIDENCE, reward=Amount(1000),
            minimum_submission_bond=Amount(50), deadline_epoch_s=DEADLINE, challenge_window_seconds=WINDOW,
            accepted_recipe_refs=frozenset({RECIPE}), accepted_verifier_refs=frozenset({JUDGE.ref}),
        ),
        policy=MarketPolicy(
            minimum_bounty=Amount(1), minimum_submission_bond=Amount(10), minimum_challenge_deposit=Amount(20),
            slashable_findings=frozenset({"fake_evidence"}), treasury_ref="protocol:treasury",
            challenge_resolution_seconds=RESOLUTION, version="popperpad/market-policy/v1",
        ),
        asset="USD-cents",
    )


@pytest.mark.parametrize("action", [
    None, {}, {"kind": "steal"}, {"kind": "open", "extra": 1}, {"kind": ["open"]},
    {**submit("s1"), "bond_atoms": -1}, {**submit("s1"), "bond_atoms": True}, {**submit("s1"), "submission_id": ""},
    {**submit("s1"), "evidence_refs": [EVIDENCE, CLAIM]}, {**submit("s1"), "evidence_refs": ["x"]},
    {**submit("s1"), "recipe_ref": "x"},
    {**verify("s1"), "accepted": 1, "receipt_signature_hex": "0" * 128},
    {**verify("s1"), "receipt_signature_hex": "0" * 127}, {**verify("s1"), "receipt_signature_hex": "F" * 128},
    {**resolve("c1", True), "upheld": "true", "receipt_signature_hex": "0" * 128},
])
def test_malformed_actions_are_refused_even_when_signed(action):
    unsigned = MarketEvent(CLAIM, CLAIM, 5, freeze_json(action), ALICE.public_bytes)
    raw = thaw_json(event_json(unsigned, ALICE.sign(event_signing_bytes(unsigned))))
    assert parse_market_event(raw).code == "INVALID_EVENT"


def test_a_reward_below_the_policy_minimum_is_raised_to_it():
    raw = bounty(reward_atoms=10, minimum_bounty_atoms=70)
    _events, opened = play(raw, [OPEN])
    assert locked_atoms(opened.state) == 70
    _events, settled = play(raw, [*WHOLE_RUN[:2], WHOLE_RUN[3], *WHOLE_RUN[-2:]])
    assert dict(net_positions(settled.effects)) == {SPONSOR.ref: -70, ALICE.ref: 70}


@pytest.fixture
def pad(tmp_path):
    pad = PopperPad(root=tmp_path / "pad")
    pad.init()
    return pad


@pytest.fixture
def stored(pad):
    recipe = pad.put_object({
        "schema": "popperpad/recipe/v1", "recipe_id": "r", "verdict_on_pass": "refute",
        "argv": ["${PYTHON}", "-c", "print('found')"], "expect": {"exit_code": 0},
    }).obj_ref
    claim = pad.put_object({
        "schema": "popperpad/hypothesis/v1", "hypothesis_id": "h", "title": "t",
        "statement": {"lang": "text", "body": "x"}, "check_recipe_refs": [recipe],
    }).obj_ref
    evidence = pad.run_hypothesis(claim, context_ref=None, mode="refute").evidence_refs[0]
    return {"recipe": recipe, "claim": claim, "evidence": evidence}


def pad_submit(stored, name, bond=50):
    return {**submit(name, bond, stored["evidence"]), "recipe_ref": stored["recipe"]}


def test_a_pad_records_a_bounty_and_every_later_reader_sees_it(pad, stored):
    market = Market(pad)
    opened = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1)
    ref = opened.history.book.bounty_ref
    market.post(ref, pad_submit(stored, "s1"), ALICE, now=5)
    last = market.post(ref, verify("s1", False), JUDGE, now=6)
    assert last.failure_code == "VERIFIER_REJECTED"
    assert Market(PopperPad(root=pad.root)).history(ref) == last.history
    assert market.histories() == {ref: last.history}
    assert pad.doctor(strict=True).ok


def test_money_movements_are_committed_with_the_event_that_causes_them(pad, stored, tmp_path):
    market = Market(pad)
    ref = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book.bounty_ref
    market.post(ref, pad_submit(stored, "s1"), ALICE, now=5)
    rejected = market.post(ref, verify("s1", False), JUDGE, now=6)
    effects = Outbox(log=pad.log, journal_path=tmp_path / "journal").pending().effects
    payloads = [thaw_json(effect.payload) for effect in effects]
    assert {(p["kind"], p["account_ref"], p["amount_atoms"], p["asset"]) for p in payloads} == {
        ("lock_escrow", SPONSOR.ref, 1000, "USD-cents"),
        ("lock_submission_bond", ALICE.ref, 50, "USD-cents"),
        ("refund_submission_bond", ALICE.ref, 50, "USD-cents"),
    }
    refund = next(p for p in payloads if p["kind"] == "refund_submission_bond")
    assert (refund["bounty_ref"], refund["event_ref"]) == (ref, rejected.event_ref)


def test_a_refused_post_records_nothing(pad, stored):
    market = Market(pad)
    ref = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book.bounty_ref
    before = pad.log.path.read_bytes()
    missing = "sha256:" + "0" * 64
    for action, key, now in [
        (pad_submit(stored, "s1", bond=1), ALICE, 5),
        ({**pad_submit(stored, "s1"), "evidence_refs": [missing]}, ALICE, 5),
        ({**pad_submit(stored, "s1"), "evidence_refs": [stored["claim"]]}, ALICE, 5),
        ({**pad_submit(stored, "s1"), "artifact_refs": [missing]}, ALICE, 5),
        (verify("s1"), JUDGE, 5),
        ({"kind": "cancel"}, ALICE, 5),
        ({"kind": "steal"}, ALICE, 5),
        (pad_submit(stored, "s1"), ALICE, 0),
    ]:
        with pytest.raises(ValidationError):
            market.post(ref, action, key, now=now)
    for raw in (
        bounty(missing, stored["recipe"]), bounty(stored["claim"], missing), bounty(stored["recipe"], stored["recipe"]),
        bounty(stored["claim"], stored["recipe"], context_ref=stored["claim"]), bounty(stored["claim"], stored["recipe"]),
    ):
        with pytest.raises(ValidationError):
            market.open(raw, SPONSOR, now=1)
    with pytest.raises(ValidationError):
        market.post(missing, {"kind": "advance"}, ALICE, now=5)
    assert pad.log.path.read_bytes() == before


def test_two_writers_cannot_both_extend_the_same_event(pad, stored, monkeypatch):
    market = Market(pad)
    ref = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book.bounty_ref
    read_log = Market._recorded

    def read_then_lose_the_race(self):
        recorded = read_log(self)
        monkeypatch.setattr(Market, "_recorded", read_log)
        Market(PopperPad(root=pad.root)).post(ref, pad_submit(stored, "bob"), BOB, now=5)
        return recorded

    monkeypatch.setattr(Market, "_recorded", read_then_lose_the_race)
    with pytest.raises(ValidationError, match="commit conflict"):
        market.post(ref, pad_submit(stored, "alice"), ALICE, now=5)
    assert [s.submission_id for s in market.history(ref).book.state.submissions] == ["bob"]


@pytest.mark.parametrize("created_at", ["1970-01-01T00:00:04Z", "yesterday"])
def test_a_pad_ignores_an_event_it_recorded_before_the_time_it_claims(pad, stored, created_at):
    market = Market(pad)
    book = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book
    pad.commit_values(objects=(signed(book, pad_submit(stored, "s1"), ALICE, 5),), created_at=created_at)
    assert [refused.reason.code for refused in market.history(book.bounty_ref).refused] == ["NOT_YET_HAPPENED"]


def test_a_pad_accepts_an_event_recorded_at_the_time_it_claims(pad, stored):
    market = Market(pad)
    book = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book
    pad.commit_values(objects=(signed(book, pad_submit(stored, "s1"), ALICE, 5),), created_at="1970-01-01T00:00:05Z")
    assert len(market.history(book.bounty_ref).applied) == 2


def test_the_doctor_reports_market_objects_that_point_nowhere(pad):
    raw, elsewhere = bounty(context_ref=EVIDENCE), bounty(bounty_id="b2")
    pad.put_object(raw)
    action = {**submit("s1"), "artifact_refs": [CLAIM]}
    pad.put_object(signed(open_book(ref_of(elsewhere), parse_bounty(elsewhere)), action, ALICE, 5))
    where = [issue["where"].split(" ")[0] for issue in pad.doctor(strict=False).issues]
    assert where == [
        "bounty.terms.claim_ref", "bounty.terms.accepted_recipe_refs", "bounty.terms.context_ref",
        "market_event.bounty_ref", "market_event.action.evidence_refs", "market_event.action.artifact_refs",
    ]


def test_an_event_recorded_twice_counts_once(pad, stored):
    market = Market(pad)
    book = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book
    refused = signed(book, pad_submit(stored, "s1", bond=1), ALICE, 5)
    pad.put_object(refused)
    pad.put_object(refused)
    assert [r.event_ref for r in market.history(book.bounty_ref).refused] == [ref_of(refused)]


def test_a_key_file_is_private_and_never_replaced(tmp_path):
    path = tmp_path / "key.pem"
    key = MarketKey.create(path)
    if os.name == "posix":
        assert stat.S_IMODE(path.stat().st_mode) == 0o600
    assert MarketKey.load(path).ref == key.ref
    with pytest.raises(FileExistsError):
        MarketKey.create(path)
    assert MarketKey.load(path).ref == key.ref


def test_only_an_ed25519_key_can_be_loaded(tmp_path):
    other = X25519PrivateKey.generate().private_bytes(Encoding.PEM, PrivateFormat.PKCS8, NoEncryption())
    (tmp_path / "key.pem").write_bytes(other)
    with pytest.raises(ValidationError, match="Ed25519"):
        MarketKey.load(tmp_path / "key.pem")


def run(capsys, pad, *args):
    code = cli.main(["--pad", str(pad.root), "market", *args])
    return code, json.loads(capsys.readouterr().out)


def test_a_bounty_from_the_command_line(pad, stored, tmp_path, capsys, monkeypatch):
    keys = {}
    for name in ("sponsor", "alice", "judge"):
        code, made = run(capsys, pad, "keygen", "--out", str(tmp_path / name))
        assert code == 0
        keys[name] = made["account_ref"]
        assert run(capsys, pad, "account", "--key", str(tmp_path / name)) == (0, {"ok": True, "account_ref": made["account_ref"]})
    raw = bounty(stored["claim"], stored["recipe"], sponsor_ref=keys["sponsor"], accepted_verifier_refs=[keys["judge"]])
    (tmp_path / "bounty.json").write_text(json.dumps(raw))
    clock = [1]
    monkeypatch.setattr("popperpad.market_book.time.time", lambda: clock[0])

    def act(name, who, *args):
        return run(capsys, pad, name, "--key", str(tmp_path / who), *args)

    code, opened = act("open", "sponsor", "--bounty", str(tmp_path / "bounty.json"))
    ref = opened["bounty"]["bounty_ref"]
    assert (code, opened["bounty"]["phase"]) == (0, "open")
    hand_in = ("--recipe", stored["recipe"], "--verifier", keys["judge"], "--evidence", stored["evidence"])
    assert act("submit", "alice", ref, *hand_in, "--bond", "1")[0] == 1
    assert act("submit", "alice", ref, *hand_in, "--bond", "50")[1]["bounty"]["submissions"][0]["submission_id"] == "s1"
    assert act("verify", "alice", ref, "s1", "--accept")[0] == 1
    assert act("verify", "judge", ref, "s1", "--accept")[1]["outcome"] == "accepted"
    dispute = ("--finding", "fake_evidence", "--evidence", stored["evidence"], "--deposit", "20")
    assert act("challenge", "sponsor", ref, "s1", *dispute)[1]["bounty"]["challenges"][0]["challenge_id"] == "c1"
    assert act("resolve", "judge", ref, "c1", "--reject")[1]["outcome"] == "CHALLENGE_REJECTED"
    clock[0] = LATE
    assert act("cancel", "sponsor", ref)[0] == 1
    assert act("advance", "alice", ref)[1]["bounty"]["phase"] == "payable"
    code, settled = act("settle", "alice", ref)
    assert (code, settled["bounty"]["phase"], settled["bounty"]["locked_atoms"]) == (0, "settled", 0)
    assert settled["bounty"]["net_atoms"] == {keys["sponsor"]: -1020, keys["alice"]: 1000, "protocol:treasury": 20}
    assert run(capsys, pad, "show") == run(capsys, pad, "show", ref) == (0, {"ok": True, "bounties": [settled["bounty"]]})
    assert run(capsys, pad, "show", "sha256:" + "0" * 64)[0] == 1
