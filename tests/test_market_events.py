"""Signed market events: who may do what, one replay for every order, and money that adds up."""
from __future__ import annotations

import contextlib
import itertools
import json
import os
import stat

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, NoEncryption, PrivateFormat

from popperpad import cli
from popperpad.core import market_events
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.ed25519_keys import has_no_holder
from popperpad.core.imports import SignatureAlgorithm, TrustedSigner, bundle_signer_ref
from popperpad.core.market import BountyPhase, BountyTerms, MarketPolicy
from popperpad.core.market_events import (
    LAST_RECORDABLE_SECOND,
    MAX_ENTRIES,
    MAX_TEXT,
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
from popperpad.core.verifier import verify_ed25519_signature
from popperpad.core.verifier_receipts import ReceiptSignatureAlgorithm, TrustedVerifierV1, verifier_key_ref
from popperpad.keys import SigningKey
from popperpad.market_book import Market
from popperpad.outbox import Outbox
from popperpad.pad import PopperPad
from popperpad.refs import ValidationError
from popperpad.validate import validate_object

CLAIM, RECIPE, EVIDENCE = ("sha256:" + c * 64 for c in "abc")
SPONSOR, ALICE, BOB, JUDGE = (SigningKey(Ed25519PrivateKey.from_private_bytes(bytes([n] * 32))) for n in range(1, 5))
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
        assert step(submitted, verify("z-alice"), key, 6)[1].code == "POLICY_MISMATCH"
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


def entries_and_texts():
    """Every list and every free text that a bounty or an event can hold."""

    refs, words = [f"sha256:{n:064x}" for n in range(MAX_ENTRIES + 1)], [f"{n:03}" for n in range(MAX_ENTRIES + 1)]
    word = "x" * (MAX_TEXT + 1)
    for name in ("accepted_recipe_refs", "accepted_verifier_refs"):
        yield {name: refs[1:]}, {name: refs}, None
    yield {"slashable_findings": words[1:]}, {"slashable_findings": words}, None
    yield {"slashable_findings": [word[1:]]}, {"slashable_findings": [word]}, None
    for name in ("asset", "treasury_ref"):
        yield {name: word[1:]}, {name: word}, None
    for name in ("evidence_refs", "artifact_refs"):
        yield {name: refs[1:]}, {name: refs}, submit("s1")
    yield {"evidence_refs": refs[1:]}, {"evidence_refs": refs}, challenge("c1", "s1")
    receipt = {"receipt_signature_hex": "0" * 128}
    for action, names in (
        (submit("s1"), ["submission_id"]), ({**verify("s1"), **receipt}, ["submission_id"]),
        (challenge("c1", "s1"), ["challenge_id", "submission_id", "finding_kind"]),
        ({**resolve("c1", True), **receipt}, ["challenge_id"]),
    ):
        for name in names:
            yield {name: word[1:]}, {name: word}, action


@pytest.mark.parametrize("largest, too_large, action", [*entries_and_texts()])
def test_every_list_and_text_is_bounded(largest, too_large, action):
    """Otherwise one event could make every later read of its bounty slow."""

    book = open_book(ref_of(bounty()), parse_bounty(bounty()))
    for change, accepted in ((largest, True), (too_large, False)):
        raw = bounty(**change) if action is None else signed_as_is(book, {**action, **change})
        parsed = parse_bounty(raw) if action is None else parse_market_event(raw)
        assert isinstance(parsed, Bounty | MarketEvent) is accepted, parsed
        assert accepted or parsed.code == ("INVALID_BOUNTY" if action is None else "INVALID_EVENT")
        validated = pytest.raises(ValidationError) if not accepted else contextlib.nullcontext()
        with validated:
            validate_object(raw)


def signed_as_is(book, action):
    unsigned = MarketEvent(book.bounty_ref, book.head_ref, 5, freeze_json(action), ALICE.public_bytes)
    return thaw_json(event_json(unsigned, ALICE.sign(event_signing_bytes(unsigned))))


def test_a_stranger_cannot_make_a_reader_hash_the_whole_state(monkeypatch):
    _events, book = play(bounty(), WHOLE_RUN[:2])
    states_hashed = []
    for name in ("verdict_statement", "submission_verifier_statement", "challenge_verifier_statement"):
        original = getattr(market_events, name)
        monkeypatch.setattr(
            market_events, name, lambda *args, call=original: states_hashed.append(1) or call(*args)
        )
    raw = signed(book, verify("z-alice"), BOB, 6)
    states_hashed.clear()
    assert apply_market_event(book, ref_of(raw), parse_market_event(raw)).code == "POLICY_MISMATCH"
    assert states_hashed == []


@pytest.mark.parametrize("changes", [
    {"deadline_epoch_s": LAST_RECORDABLE_SECOND},
    {"challenge_window_seconds": 2**64 - 1},
    {"challenge_resolution_seconds": 2**64 - 1},
    {"deadline_epoch_s": LAST_RECORDABLE_SECOND - WINDOW - RESOLUTION},
])
def test_terms_whose_money_could_never_be_released_are_refused(changes):
    assert parse_bounty(bounty(**changes)).code == "INVALID_BOUNTY"


def test_the_latest_allowed_terms_release_their_money_in_a_pad(pad, stored):
    deadline = LAST_RECORDABLE_SECOND - WINDOW - RESOLUTION - 1
    raw = bounty(stored["claim"], stored["recipe"], deadline_epoch_s=deadline)
    book = Market(pad).open(raw, SPONSOR, now=1).history.book
    moves = [(pad_submit(stored, "s1"), ALICE, 5), (verify("s1"), JUDGE, 6),
             ({**challenge("c1", "s1"), "evidence_refs": [stored["evidence"]]}, BOB, deadline + WINDOW),
             ({"kind": "advance"}, ALICE, LAST_RECORDABLE_SECOND), ({"kind": "settle"}, ALICE, LAST_RECORDABLE_SECOND)]
    for action, key, now in moves:
        event = signed(book, action, key, now)
        book = apply_market_event(book, ref_of(event), parse_market_event(event)).next_state
        pad.commit_values(objects=(event,), created_at="9999-12-31T23:59:59Z")
    read_back = Market(pad).history(book.bounty_ref).book
    assert (read_back.state.phase, locked_atoms(read_back.state)) == (BountyPhase.SETTLED, 0)


def small_order_encodings():
    """Every 32-byte spelling of a point whose order divides eight, computed from the curve equation."""

    p = 2**255 - 19
    d = -121665 * pow(121666, -1, p) % p

    def roots(square):
        root = pow(square, (p + 3) // 8, p)
        candidates = {root, root * pow(2, (p - 1) // 4, p) % p}
        return {sign * value % p for value in candidates if value * value % p == square % p for sign in (1, -1)}

    # -x^2 + y^2 = 1 + d x^2 y^2. Doubling gives the identity (0, 1) for y = 1 and -1, one of those for
    # y = 0, and a point with y = 0 where x^2 = -y^2, that is where d y^4 + 2 y^2 = 1.
    order_eight = {y for root in roots(1 + d) for y in roots((root - 1) * pow(d, -1, p))}
    ys = {1, p - 1, 0} | order_eight
    assert len(ys) == 5
    return {(y + sign * 2**255).to_bytes(32, "little")
            for value in ys for y in (value, value + p) if y < 2**255 for sign in (0, 1)}


def test_a_key_that_anyone_can_sign_for_is_no_account():
    weak = small_order_encodings()
    assert len(weak) == 14
    identity, constant = bytes([1]) + bytes(31), bytes([1]) + bytes(63)
    assert verify_ed25519_signature(public_key=identity, signature=constant, message=b"any message at all")
    book = open_book(ref_of(bounty()), parse_bounty(bounty()))
    unsigned = MarketEvent(book.bounty_ref, book.head_ref, 5, freeze_json({"kind": "open"}), identity)
    assert parse_market_event(thaw_json(event_json(unsigned, constant))).code == "INVALID_EVENT"
    for public_key in weak:
        assert has_no_holder(public_key)
        for make, algorithm, name in (
            (TrustedSigner, SignatureAlgorithm.ED25519, bundle_signer_ref),
            (TrustedVerifierV1, ReceiptSignatureAlgorithm.ED25519, verifier_key_ref),
        ):
            with pytest.raises(ValueError, match="anyone can sign"):
                make(name(algorithm=algorithm, public_key=public_key), algorithm, public_key)
        for position in range(32):
            changed = bytearray(public_key)
            changed[position] ^= 2
            assert not has_no_holder(bytes(changed)) or bytes(changed) in weak
    assert not any(has_no_holder(key.public_bytes) for key in (SPONSOR, ALICE, BOB, JUDGE))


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
    assert [*market.recorded().bounties] == [ref]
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
    read_log = Market.recorded

    def read_then_lose_the_race(self):
        recorded = read_log(self)
        monkeypatch.setattr(Market, "recorded", read_log)
        Market(PopperPad(root=pad.root)).post(ref, pad_submit(stored, "bob"), BOB, now=5)
        return recorded

    monkeypatch.setattr(Market, "recorded", read_then_lose_the_race)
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


def test_an_event_a_slow_clock_refused_counts_once_it_is_recorded_again(pad, stored):
    market = Market(pad)
    book = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book
    early, rival = signed(book, pad_submit(stored, "s1"), ALICE, 5), signed(book, pad_submit(stored, "s2"), BOB, 5)
    pad.commit_values(objects=(early,), created_at="1970-01-01T00:00:04Z")
    pad.commit_values(objects=(early,), created_at="1970-01-01T00:00:06Z")
    assert market.history(book.bounty_ref).applied[1:] == (ref_of(early),)
    pad.commit_values(objects=(rival,), created_at="1970-01-01T00:00:07Z")
    pad.commit_values(objects=(early,), created_at="1970-01-01T00:00:08Z")
    assert market.history(book.bounty_ref).applied[1:] == (ref_of(early),)


def test_a_blob_with_the_same_bytes_hides_nothing(pad, stored):
    market = Market(pad)
    raw = bounty(stored["claim"], stored["recipe"])
    pad.put_blob(canonical_json_bytes(raw), media_type="application/json")
    book = market.open(raw, SPONSOR, now=1).history.book
    event = signed(book, pad_submit(stored, "s1"), ALICE, 5)
    pad.put_blob(canonical_json_bytes(event), media_type="application/json")
    assert len(market.history(book.bounty_ref).applied) == 1
    pad.put_object(event)
    for twin in (event, pad.get_object(stored["evidence"])):
        pad.put_blob(canonical_json_bytes(twin), media_type="application/json")
    assert market.history(book.bounty_ref).applied[1:] == (ref_of(event),)
    assert market.post(book.bounty_ref, pad_submit(stored, "s2"), BOB, now=6).history.refused == ()
    evidence = {**pad.get_object(stored["evidence"]), "created_at": "2026-01-02T00:00:00Z"}
    pad.put_blob(canonical_json_bytes(evidence), media_type="application/json")
    later = {**pad_submit(stored, "s3"), "evidence_refs": [pad.put_object(evidence).obj_ref]}
    assert market.post(book.bounty_ref, later, BOB, now=7).history.refused == ()


def test_an_unsigned_copy_of_the_terms_does_not_stop_the_sponsor(pad, stored):
    raw = bounty(stored["claim"], stored["recipe"])
    pad.put_object(raw)
    assert Market(pad).history(ref_of(raw)).book.state.phase is BountyPhase.DRAFT
    assert Market(pad).open(raw, SPONSOR, now=1).history.book.state.phase is BountyPhase.OPEN
    with pytest.raises(ValidationError, match="already open"):
        Market(pad).open(raw, SPONSOR, now=1)
    assert [record.get("obj_ref") for record in pad.log.iter_records()].count(ref_of(raw)) == 1
    assert pad.doctor(strict=True).ok


def test_nothing_is_posted_at_a_time_the_pad_has_not_reached(pad, stored, monkeypatch):
    """The event and the log record that dates it read the clock once, so it cannot step back between them."""

    clock = iter([10, 9, 8, 7, 6, 5, 4, 3])
    monkeypatch.setattr("popperpad.market_book.time.time", lambda: next(clock))
    market = Market(pad)
    posted = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR)
    assert market.history(posted.history.book.bounty_ref) == posted.history
    assert [*pad.log.iter_records()][-1]["created_at"] == "1970-01-01T00:00:10Z"
    before = pad.log.path.read_bytes()
    with pytest.raises(ValidationError, match="NOT_YET_HAPPENED"):
        market.post(posted.history.book.bounty_ref, pad_submit(stored, "s1"), ALICE, now=100)
    assert pad.log.path.read_bytes() == before


def test_a_damaged_event_is_named(pad, stored):
    market = Market(pad)
    ref = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book.bounty_ref
    posted = market.post(ref, pad_submit(stored, "s1"), ALICE, now=5)
    path = pad.cas._path_for_ref(posted.event_ref)
    path.chmod(0o600)
    path.write_bytes(b"{}")
    with pytest.raises(ValidationError, match=posted.event_ref):
        market.history(ref)
    path.unlink()
    with pytest.raises(ValidationError, match=posted.event_ref):
        market.recorded()


def test_a_log_edited_by_hand_is_not_read(pad, stored):
    market = Market(pad)
    ref = market.open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=1).history.book.bounty_ref
    whole = pad.log.path.read_text()
    created_at = json.loads(whole.splitlines()[-1])["created_at"]
    pad.log.path.write_text(whole.replace(created_at, "2090-01-01T00:00:00Z"))
    with pytest.raises(ValidationError, match="log corruption"):
        market.history(ref)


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
    assert {r.event_ref for r in market.history(book.bounty_ref).refused} == {ref_of(refused)}
    accepted = signed(book, pad_submit(stored, "s2"), ALICE, 5)
    pad.put_object(accepted)
    pad.put_object(accepted)
    assert market.history(book.bounty_ref).applied[1:] == (ref_of(accepted),)


def test_a_key_file_is_private_and_never_replaced(tmp_path):
    path = tmp_path / "key.pem"
    key = SigningKey.create(path)
    if os.name == "posix":
        assert stat.S_IMODE(path.stat().st_mode) == 0o600
    assert SigningKey.load(path).ref == key.ref
    with pytest.raises(FileExistsError):
        SigningKey.create(path)
    assert SigningKey.load(path).ref == key.ref


def test_only_an_ed25519_key_can_be_loaded(tmp_path):
    other = X25519PrivateKey.generate().private_bytes(Encoding.PEM, PrivateFormat.PKCS8, NoEncryption())
    (tmp_path / "key.pem").write_bytes(other)
    with pytest.raises(ValidationError, match="Ed25519"):
        SigningKey.load(tmp_path / "key.pem")
    (tmp_path / "key.pem").write_text("not a key")
    with pytest.raises(ValidationError, match="PEM"):
        SigningKey.load(tmp_path / "key.pem")


def test_show_says_what_became_of_every_event(pad, stored, capsys):
    market = Market(pad)
    terms = bounty(stored["claim"], stored["recipe"], minimum_challenge_deposit_atoms=0)
    book = market.open(terms, SPONSOR, now=1).history.book
    early, cheap = signed(book, pad_submit(stored, "s1"), ALICE, 5), signed(book, pad_submit(stored, "s2", bond=1), BOB, 5)
    pad.commit_values(objects=(early, cheap), created_at="1970-01-01T00:00:04Z")
    pad.commit_values(objects=(early,), created_at="1970-01-01T00:00:06Z")
    rival = signed(book, pad_submit(stored, "s3"), BOB, 5)
    later = market.history(book.bounty_ref).book
    raw, decision = step(later, pad_submit(stored, "s4"), BOB, 7)
    orphan = signed(decision.next_state, pad_submit(stored, "s5"), BOB, 8)
    for clock in ("09", "10"):
        pad.commit_values(objects=(rival, orphan), created_at=f"1970-01-01T00:00:{clock}Z")
    code, result = run(capsys, pad, "show")
    [shown] = result["bounties"]
    assert (code, shown["events"][1:]) == (0, [ref_of(early)])
    assert {refused["event_ref"] for refused in shown["refused_events"]} == {ref_of(cheap)}
    assert shown["untried_events"] == [ref_of(rival), ref_of(orphan)]
    # What it prints is what the rules ask for: a deposit of nothing is refused.
    assert shown["minimum_challenge_deposit_atoms"] == 1


def run(capsys, pad, *args):
    code = cli.main(["--pad", str(pad.root), "market", *args])
    return code, json.loads(capsys.readouterr().out)


@pytest.mark.parametrize("text", [
    b"", b"{", b"\xff", b"[" * 100_000, b'{"reward_atoms": ' + b"9" * 5000 + b"}", b"[1]", b"NaN",
])
def test_a_file_that_holds_no_terms_is_an_error_not_a_crash(pad, tmp_path, capsys, text):
    SigningKey.create(tmp_path / "key")
    (tmp_path / "bounty.json").write_bytes(text)
    code, result = run(capsys, pad, "open", "--key", str(tmp_path / "key"), "--bounty", str(tmp_path / "bounty.json"))
    assert (code, result["ok"]) == (1, False)
    assert ("is not JSON" in result["error"]) is (text not in (b"[1]", b"NaN"))


def test_a_key_can_be_made_without_making_a_pad(tmp_path, capsys):
    pad = PopperPad(root=tmp_path / "pad")
    code, made = run(capsys, pad, "keygen", "--out", str(tmp_path / "key"))
    assert run(capsys, pad, "account", "--key", str(tmp_path / "key")) == (code, made)
    assert not pad.root.exists()


def test_show_says_when_the_last_event_is_later_than_the_readers_clock(pad, stored, capsys, monkeypatch):
    monkeypatch.setattr("popperpad.market_book.time.time", lambda: 50)
    Market(pad).open(bounty(stored["claim"], stored["recipe"]), SPONSOR, now=40)
    for now, ahead in ((39, True), (40, False), (41, False)):
        monkeypatch.setattr("popperpad.cli_market.time.time", lambda now=now: now)
        shown = run(capsys, pad, "show")[1]["bounties"][0]
        assert (shown["last_event_epoch_s"], shown["last_event_is_in_the_future"]) == (40, ahead)


def test_show_prints_the_amounts_that_are_enforced(pad, stored, capsys):
    raw = bounty(stored["claim"], stored["recipe"], minimum_bounty_atoms=5000, minimum_submission_bond_atoms=70)
    ref = Market(pad).open(raw, SPONSOR, now=1).history.book.bounty_ref
    Market(pad).post(ref, pad_submit(stored, "s1", bond=70), ALICE, now=5)
    Market(pad).post(ref, verify("s1"), JUDGE, now=6)
    for name, now in (("c1", 7), ("c2", DEADLINE + WINDOW - 5)):
        dispute = {**challenge(name, "s1"), "evidence_refs": [stored["evidence"]]}
        Market(pad).post(ref, dispute, BOB, now=now)
        shown = run(capsys, pad, "show", ref)[1]["bounties"][0]
        Market(pad).post(ref, resolve(name, False), JUDGE, now=now)
    assert shown["reward_atoms"] == 5000
    assert (shown["minimum_submission_bond_atoms"], shown["minimum_challenge_deposit_atoms"]) == (70, 20)
    # The window ends at 150. An early challenge must be judged by then, a late one within the resolution time.
    assert [c["judge_by_epoch_s"] for c in shown["challenges"]] == [DEADLINE + WINDOW, DEADLINE + WINDOW - 5 + RESOLUTION]


def test_a_missing_file_is_an_error_not_a_crash(pad, tmp_path, capsys):
    SigningKey.create(tmp_path / "key")
    for key, terms in (("absent", "key"), ("key", "absent"), (".", "key"), ("key", ".")):
        code, result = run(capsys, pad, "open", "--key", str(tmp_path / key), "--bounty", str(tmp_path / terms))
        assert (code, result["ok"]) == (1, False) and result["error"]


def test_a_bounty_from_the_command_line(pad, stored, tmp_path, capsys, monkeypatch):
    keys = {}
    for name in ("sponsor", "alice", "judge"):
        code, made = run(capsys, pad, "keygen", "--out", str(tmp_path / name))
        assert code == 0
        keys[name] = made["account_ref"]
        assert run(capsys, pad, "account", "--key", str(tmp_path / name)) == (0, made)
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
    shown = {"ok": True, "bounties": [{**settled["bounty"], "untried_events": []}], "unreadable": {}}
    assert run(capsys, pad, "show") == run(capsys, pad, "show", ref) == (0, shown)
    assert run(capsys, pad, "show", "sha256:" + "0" * 64)[0] == 1
