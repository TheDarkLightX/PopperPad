"""The isolated model treats a local observation as an input, never a wire field."""
from __future__ import annotations

import os
import subprocess
from dataclasses import replace
from pathlib import Path

import pytest
from test_peer_settlement import Market
from test_peer_value import check_offer, sample

from models.peer_market import book, init_terms, replay
from models.peer_market import settlement as ledger
from models.peer_market.evidence import check_task, report
from popperpad.core.codec import canonical_hash
from popperpad.core.codec import canonical_json_bytes as encode
from popperpad.core.peer_codec import decode

TYPE = "1 + 2 = 2 + 1"
TERM = b"Nat.add_comm 1 2\n"
OTHER = "True ∧ 1 = 1"
PROOF = b"And.intro True.intro rfl"


def review():
    return {"kind": "lean-review", "statement": TYPE, "candidate": TERM.decode(),
            "checker": init_terms.CHECKER}


def find():
    return {"kind": "lean-proof", "statement": OTHER, "checker": init_terms.CHECKER}


def market():
    m = Market()
    m.contract = replace(m.contract, allow_init=True)
    m.start = book.start(m.contract)
    return m


def claim(m, cell, now, who, observation):
    task = decode(cell.offer)["task"]
    body = report(task, observation.term, now, local=observation)
    return m.action(cell, who, now, "claim", body, observation.term)


def exchange(observe, policy):
    # No buyer, key, contract or reservation exists when the reader first checks.
    volunteered = observe(TYPE, TERM)
    m = market()
    reserve = m.reserve(m.start.unspent[0], 1, review(), 10, m.b)
    held = ledger.direct(m.start, 1, reserve)
    payment = claim(m, held.unspent[0], 2, m.b, volunteered)
    actions = (payment,)
    journal = ledger.prepare(held, 2, actions, policy, local=(volunteered,))
    # Neither the signature, original proof nor a byte-perfect prepared
    # statement replaces the independent verifier's own observation.
    with pytest.raises(ValueError, match="independent"):
        ledger.accept(held, 2, actions, policy, journal)
    with pytest.raises(ValueError, match="independent"):
        ledger.accept(held, 2, actions, policy, journal, local=(decode(journal),))
    with pytest.raises(ValueError, match="observation slots"):
        ledger.accept(held, 2, actions, policy, journal, local=(volunteered, None))

    checked = observe(TYPE, TERM)
    assert volunteered is not checked
    paid = ledger.accept(held, 2, actions, policy, journal, local=(checked,))
    assert paid.funds(m.b) == paid.supply == 10 and held.funds(m.b) == 0
    assert paid == ledger.direct(held, 2, payment, local=checked)
    with pytest.raises(ValueError, match="spent"):
        ledger.accept(paid, 2, actions, policy, journal, local=(checked,))

    # The checker redeems the same credits at another provider. This time
    # there's an open proof request with no preselected term.
    order = m.reserve(paid.unspent[0], 3, find(), 10)
    ticket, = ledger.direct(paid, 3, order).unspent
    supplied = observe(OTHER, PROOF)
    result = claim(m, ticket, 3, m.c, supplied)
    actions = (order, result)
    journal = ledger.prepare(paid, 3, actions, policy, local=(None, supplied))
    with pytest.raises(ValueError, match="unexpected local"):
        ledger.accept(paid, 3, actions, policy, journal, local=(checked, supplied))
    with pytest.raises(ValueError, match="differs"):
        ledger.accept(paid, 3, actions, policy, journal, local=(None, checked))
    independent = observe(OTHER, PROOF)
    final = ledger.accept(paid, 3, actions, policy, journal, local=(None, independent))
    assert final.funds(m.c) == final.supply == 10 and final.funds(m.b) == 0


@pytest.mark.parametrize("policy", ledger.POLICIES)
def test_conditional_model_with_synthetic_observations(policy):
    exchange(init_terms.Observation, policy)


def test_replay_with_real_pinned_reader():
    if not (os.getenv("POPPERPAD_BUNDLE_BIN") and os.getenv("POPPERPAD_TEST_LEAN")):
        if os.getenv("POPPERPAD_REQUIRE_INIT"):
            pytest.fail("the qualification job requires both pinned executables")
        pytest.skip("requires the Rust bundle reader and pinned Lean")
    reader = Path(os.environ["POPPERPAD_BUNDLE_BIN"])
    lean = Path(os.environ["POPPERPAD_TEST_LEAN"])

    def observe(statement, term):
        return replay.check(reader, lean, statement, term)

    exchange(observe, "inputs")
    for statement, wrong in (
        ("0 = 1", b"rfl"),
        ("Nonempty Bool", b"Nonempty.intro (Classical.choice (Nonempty.intro true))"),
        (TYPE, b"sorry"),
    ):
        with pytest.raises(ValueError, match="no exact positive"):
            observe(statement, wrong)


def test_old_domains_cannot_start_paying_for_init():
    m = Market()
    v1 = {name: getattr(m.contract, name) for name in ("network", "address", "asset", "grants")}
    assert m.contract.book == canonical_hash("popperpad/model/external/genesis/1", v1)
    assert replace(m.contract, allow_init=True).book != m.contract.book
    with pytest.raises(ValueError, match="profile"):
        book.start(replace(m.contract, allow_init=1))
    old = book.Group(m.contract.network, tuple(sorted(m.users)), 3, 1, m.contract.grants)
    for original in (m.contract, old):
        m.contract = original
        start = book.start(original)
        reserve = m.reserve(start.unspent[0], 1, review(), 10, m.b)
        with pytest.raises(ValueError, match="unsupported service"):
            book.propose(start, reserve.command, 1)
        with pytest.raises(ValueError, match="unexpected local"):
            book.propose(start, reserve.command, 1, local=init_terms.Observation(TYPE, TERM))


def test_exact_terms_even_when_report_digests_are_equal(monkeypatch):
    # This changes only the report digests. Nothing here simulates a
    # cryptographically trustworthy ledger after a general break.
    monkeypatch.setattr(init_terms, "sha256_bytes", lambda _: "sha256:" + "0"*64)
    local = init_terms.Observation(TYPE, TERM)
    assert report(review(), TERM, 1, local=local)["verdict"] == "valid"
    trimmed = TERM[:-1]
    for task, payload, observed in (
        ({**review(), "statement": TYPE+" "}, TERM, local),
        ({**review(), "candidate": trimmed.decode()}, TERM, local),
        (review(), trimmed, local),
        (review(), trimmed, init_terms.Observation(TYPE, trimmed)),
        (review(), TERM, init_terms.Observation(OTHER, TERM)),
        (review(), TERM, init_terms.Observation(TYPE, trimmed)),
        (find(), PROOF, local),
    ):
        with pytest.raises(ValueError):
            report(task, payload, 1, local=observed)


def test_untrusted_reports_and_inputs_have_no_authority():
    local = init_terms.Observation(TYPE, TERM)
    wire = init_terms.expected_output(TYPE, TERM)
    task = review()
    for imitation in (None, True, wire, decode(wire), {"statement": TYPE, "term": TERM}):
        with pytest.raises(ValueError, match="independent"):
            report(task, TERM, 1, local=imitation)
    with pytest.raises(ValueError, match="differs"):
        report(task, wire, 1, local=local)
    with pytest.raises(ValueError, match="exact action bytes"):
        ledger.Action(b"command", local)
    with pytest.raises(ValueError, match="unexpected local"):
        report(check_offer(sample()), sample(), 1, local=local)

    for wrong in (
        {**task, "checker": "other"}, {**task, "candidate": ""}, {**task, "candidate": None},
        {**task, "candidate": "rfl\n\n"}, {**task, "candidate": "α"},
        {**task, "candidate": "x"*4097}, {**task, "statement": "α"*2049},
        {**task, "statement": "x\n"}, {**task, "statement": False}, {**task, "verified": True},
        {**task, "binary": "/trusted/lean"}, {**find(), "candidate": TERM.decode()},
    ):
        with pytest.raises(ValueError):
            check_task(wrong, allow_init=True)


def test_signed_report_cannot_choose_the_program_or_replace_a_local_check():
    m = market()
    reserve = m.reserve(m.start.unspent[0], 1, review(), 10, m.b)
    held = ledger.direct(m.start, 1, reserve)
    ticket, = held.unspent
    local = init_terms.Observation(TYPE, TERM)
    payment = claim(m, ticket, 2, m.b, local)
    with pytest.raises(ValueError, match="independent"):
        ledger.direct(held, 2, payment)
    with pytest.raises(ValueError, match="differs"):
        ledger.direct(held, 2, replace(payment, evidence=TERM[:-1]), local=local)
    receipt = decode(init_terms.expected_output(TYPE, TERM))
    for body in (receipt, {**decode(payment.command)["body"], "checker": "other"}):
        with pytest.raises(ValueError, match="wrong report"):
            ledger.direct(held, 2, m.action(ticket, m.b, 2, "claim", body, TERM), local=local)
    with pytest.raises(ValueError, match="wrong provider"):
        ledger.direct(held, 2, claim(m, ticket, 2, m.c, local), local=local)
    with pytest.raises(ValueError, match="wrong group or round"):
        ledger.direct(held, 3, payment, local=local)
    with pytest.raises(ValueError, match="expired"):
        ledger.direct(held, 10, claim(m, ticket, 10, m.b, local), local=local)
    assert held.funds(m.b) == 0


def test_reader_requires_canonical_local_output_and_success(monkeypatch, tmp_path):
    reader, lean = tmp_path/"reader", tmp_path/"lean"
    success = init_terms.expected_output(TYPE, TERM)
    doc = decode(success)

    def observe(code, output):
        def execute(argv, **settings):
            assert argv == [reader, "check-proof", lean, TYPE]
            assert settings["env"] == {} and settings["input"] == TERM and settings["timeout"] == 65
            if code is None:
                raise subprocess.TimeoutExpired(argv, 65)
            return subprocess.CompletedProcess(argv, code, output)
        monkeypatch.setattr(replay.subprocess, "run", execute)
        return replay.check(reader, lean, TYPE, TERM)

    with pytest.raises(ValueError, match="absolute"):
        replay.check(Path("reader"), lean, TYPE, TERM)
    with pytest.raises(ValueError, match="absolute"):
        replay.check(reader, Path("lean"), TYPE, TERM)
    assert observe(0, success) == init_terms.Observation(TYPE, TERM)
    for code, raw in (
        (1, success), (None, success), (0, b""), (0, success*2),
        (0, encode({**doc, "verified": False})), (0, encode({**doc, "verified": 1})),
        (0, encode({**doc, "axioms": ["propext"]})), (0, encode({**doc, "checker": "other"})),
        (0, encode({**doc, "statement": {**doc["statement"], "lean_commit": "unreviewed"}})),
        (0, init_terms.expected_output(OTHER, TERM)), (0, init_terms.expected_output(TYPE, TERM[:-1])),
    ):
        with pytest.raises(ValueError):
            observe(code, raw)
