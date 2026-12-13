"""External settlement is modeled as a pure operation on one canonical state."""
from __future__ import annotations

from dataclasses import replace
from itertools import permutations

import pytest
from test_peer_value import check_offer, compute, keys, sample, storage, terms

from models.peer_market import book
from models.peer_market import settlement as ledger
from models.peer_market.evidence import report, review
from popperpad.core.codec import canonical_json_bytes as encode
from popperpad.core.codec import sha256_bytes as ref
from popperpad.core.peer_codec import decode
from popperpad.peer import peershare
from popperpad.peer.identity import sign
from popperpad.peer.publication import share


class Market:
    def __init__(self, count=1):
        self.users = keys(4)
        self.a, self.b, self.c, self.d = self.users
        self.contract = book.Contract(ref(b"network"), ref(b"contract"), ref(b"unit"), ((self.a, 10),) * count)
        self.start = book.start(self.contract)

    def action(self, source, actor, tick, verb, body, data=b""):
        command = encode(sign(self.users[actor], book.COMMAND, {
            "domain": book.COMMAND, "book": self.contract.book, "input": source.key,
            "tick": tick, "action": verb, "body": body, "actor": actor,
        }))
        return ledger.Action(command, data)

    def reserve(self, cell, tick, task, price, provider=None):
        return self.action(cell, cell.owner, tick, "reserve", terms(task, price, provider))

    def claim(self, cell, tick, who, data):
        task = decode(cell.offer)["task"]
        return self.action(cell, who, tick, "claim", report(task, data, tick), data)


def apply(state, tick, policy, *actions):
    """Every batch must agree exactly with the straightforward sequence."""
    journal = ledger.prepare(state, tick, actions, policy)
    out = ledger.accept(state, tick, actions, policy, journal)
    baseline = state
    for action in actions:
        baseline = ledger.direct(baseline, tick, action)
    assert out == baseline and out.supply == state.supply
    assert len(out.retired) == len(state.retired) + len(actions)
    return out


@pytest.mark.parametrize("policy", ledger.POLICIES)
def test_answer_before_any_contract_then_credits_for_review_storage_and_compute(tmp_path, policy):
    q, a = tmp_path / "q", tmp_path / "a"
    pin = peershare.ask({"kind": "two-squares", "question": "65", "n": 65}, q)["request"]
    share(peershare.answer(q.read_bytes(), pin, [1, 8]), a)
    assert peershare.against(a, q).citation.claim == pin
    public = a.read_bytes()
    assert review(public) == "valid"

    m = Market()
    reserve = m.reserve(m.start.unspent[0], 1, check_offer(public), 10, m.b)
    before = ledger.direct(m.start, 1, reserve)
    payment = m.claim(before.unspent[0], 1, m.b, public)
    paid = apply(m.start, 1, policy, reserve, payment)
    assert paid.funds(m.b) == 10
    with pytest.raises(ValueError):
        ledger.prepare(m.start, 1, (payment, reserve), policy)
    with pytest.raises(ValueError):
        ledger.prepare(m.start, 1, (reserve, payment, payment), policy)

    fragment = b"example ciphertext"
    second = m.reserve(paid.unspent[0], 2, storage(fragment, 3), 4, m.c)
    held = apply(paid, 2, policy, second)
    escrow, = (c for c in held.unspent if c.offer)
    retrieval = m.claim(escrow, 3, m.c, fragment)
    with pytest.raises(ValueError, match="unconfirmed"):
        ledger.prepare(held, 3, (retrieval,), policy)
    storage_receipt = m.users[m.b].sign(book.acknowledgement(retrieval.command))
    retrieval = replace(retrieval, received=storage_receipt)
    change, = (c for c in held.unspent if not c.offer)
    output = sample()
    job = m.reserve(change, 3, compute(output), 6)
    prepared = ledger.direct(held, 3, job)
    ticket, = (c for c in prepared.unspent if c.key != escrow.key)
    result = m.claim(ticket, 3, m.d, output)
    final = apply(held, 3, policy, job, retrieval, result)
    assert [final.funds(k) for k in m.users] == [0, 0, 4, 6]
    assert review(public) == "valid"
    assert not list(tmp_path.glob("*.pem"))


@pytest.mark.parametrize("policy", ledger.POLICIES)
def test_two_valid_statements_can_conflict_but_only_one_clears(policy):
    m = Market()
    origin, = m.start.unspent
    for first, second in permutations([
        m.reserve(origin, 1, check_offer(sample()), 10, m.b),
        m.reserve(origin, 1, compute(sample()), 10, m.c),
    ]):
        left = ledger.prepare(m.start, 1, (first,), policy)
        right = ledger.prepare(m.start, 1, (second,), policy)
        assert left != right
        assert ledger.accept(m.start, 1, (second,), policy, right).supply == 10
        state = ledger.accept(m.start, 1, (first,), policy, left)
        for action, journal in ((first, left), (second, right)):
            with pytest.raises(ValueError, match="spent"):
                ledger.accept(state, 1, (action,), policy, journal)
        assert state.supply == 10 and state.retired == {origin.key}


def test_disjoint_stale_snapshot_and_rebased_batch():
    m = Market(8)
    task = compute(sample())
    actions = tuple(m.reserve(c, 1, task, 5, m.c) for c in m.start.unspent)
    fresh = apply(m.start, 1, "snapshot", *actions)
    assert apply(m.start, 1, "inputs", *reversed(actions)) == fresh
    for policy in ledger.POLICIES:
        statements = [ledger.prepare(m.start, 1, (a,), policy) for a in actions]
        state, retries = m.start, 0
        for action, journal in zip(actions, statements, strict=True):
            try:
                state = ledger.accept(state, 1, (action,), policy, journal)
            except ValueError as failure:
                assert "stale" in str(failure)
                retries += 1
                state = apply(state, 1, policy, action)
        assert retries == (7 if policy == "snapshot" else 0)
        assert state == fresh
        one = ledger.prepare(m.start, 1, actions, policy)
        with pytest.raises(ValueError, match="stale"):
            ledger.accept(m.start, 1, actions[::-1], policy, one)


def test_every_order_of_two_conflicts_two_independents():
    m = Market(3)
    task = check_offer(sample())
    a, b, c = m.start.unspent
    entries = [m.reserve(a, 1, task, 1), m.reserve(a, 1, task, 2),
               m.reserve(b, 1, task, 3), m.reserve(c, 1, task, 4)]
    journals = {op: ledger.prepare(m.start, 1, (op,), "inputs") for op in entries}
    for length in range(1, 5):
        for order in permutations(entries, length):
            state = m.start
            for action in order:
                if decode(action.command)["input"] in state.retired:
                    with pytest.raises(ValueError, match="spent"):
                        ledger.accept(state, 1, (action,), "inputs", journals[action])
                else:
                    state = ledger.accept(state, 1, (action,), "inputs", journals[action])
            assert state.supply == 30
            assert state.retired == {decode(op.command)["input"] for op in order}


@pytest.mark.parametrize("policy", ledger.POLICIES)
def test_bound_profiles_rounds_and_replays(policy):
    m = Market()
    action = m.reserve(m.start.unspent[0], 3, check_offer(sample()), 7, m.b)
    journal = ledger.prepare(m.start, 3, (action,), policy)
    doc = decode(journal)
    for field in doc:
        with pytest.raises(ValueError):
            ledger.accept(m.start, 3, (action,), policy, encode({**doc, field: None}))
    for field in ("network", "address", "asset"):
        other = book.start(replace(m.contract, **{field: ref(b"different")}))
        with pytest.raises(ValueError, match="group"):
            ledger.accept(other, 3, (action,), policy, journal)
    for wrong in (b"", b"verified", b" " + journal, journal[:-1], b"x"*1025):
        with pytest.raises(ValueError):
            ledger.accept(m.start, 3, (action,), policy, wrong)
    for invalid in ((), (action,) * (ledger.LIMIT+1), (action.command,)):
        with pytest.raises(ValueError):
            ledger.accept(m.start, 3, invalid, policy, journal)
    with pytest.raises(ValueError):
        ledger.accept(m.start, 3, (action,), "snapshot" if policy == "inputs" else "inputs", journal)
    with pytest.raises(ValueError):
        ledger.accept(m.start, 4, (action,), policy, journal)
    with pytest.raises(ValueError):
        ledger.accept(m.start, 3, (replace(action, evidence=b"x"),), policy, journal)
    with pytest.raises(ValueError, match="profile"):
        book.apply(m.start, action.command, 3, ())
    offline = book.start(book.Group(ref(b"opening"), tuple(sorted(m.users)), 3, 1, m.contract.grants))
    with pytest.raises(ValueError, match="external"):
        ledger.accept(offline, 3, (action,), policy, journal)


def test_failed_batch_and_expiry_change_nothing_else():
    m = Market(2)
    data = sample()
    a, b = [m.reserve(cell, 1, check_offer(data), 10) for cell in m.start.unspent]
    held = apply(m.start, 1, "inputs", a, b)
    one, two = held.unspent
    valid = m.claim(one, 9, m.b, data)
    stale = ledger.prepare(held, 9, (valid,), "inputs")
    with pytest.raises(ValueError):
        ledger.accept(held, 10, (valid,), "inputs", stale)
    with pytest.raises(ValueError):
        ledger.prepare(held, 9, (valid, replace(m.claim(two, 9, m.c, data), evidence=b"x")), "inputs")
    refund = m.action(one, m.a, 10, "refund", {})
    settled = apply(held, 10, "inputs", refund)
    with pytest.raises(ValueError, match="reversal"):
        ledger.prepare(settled, 9, (m.claim(two, 9, m.c, data),), "inputs")
    assert not held.funds(m.b) and settled.funds(m.a) == 10


@pytest.mark.parametrize("policy", ledger.POLICIES)
def test_fresh_signatures_at_the_claim_and_refund_boundary(policy):
    m = Market()
    data = sample()
    lock = m.reserve(m.start.unspent[0], 1, check_offer(data), 10, m.b)
    held = apply(m.start, 1, policy, lock)
    ticket, = held.unspent
    until = decode(ticket.offer)["until"]
    early = m.claim(ticket, until - 1, m.b, data)
    assert apply(held, until - 1, policy, early).funds(m.b) == 10
    with pytest.raises(ValueError, match="refund not authorized"):
        refund = m.action(ticket, m.a, until - 1, "refund", {})
        ledger.prepare(held, until - 1, (refund,), policy)

    for now in (until, until + 1):
        fresh = m.claim(ticket, now, m.b, data)
        assert decode(fresh.command)["tick"] == now
        with pytest.raises(ValueError, match="ineligible or expired claim"):
            ledger.prepare(held, now, (fresh,), policy)
        refund = m.action(ticket, m.a, now, "refund", {})
        assert apply(held, now, policy, refund).funds(m.a) == 10
        journal = ledger.prepare(held, now, (refund,), policy)
        with pytest.raises(ValueError, match="ineligible or expired claim"):
            ledger.accept(held, now, (fresh,), policy, journal)
