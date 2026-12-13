from __future__ import annotations

from dataclasses import asdict, replace
from itertools import product

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.core.codec import canonical_json_bytes
from popperpad.core.peer_codec import MAX_INT, decode, digest
from popperpad.core.peer_control import Gate
from popperpad.core.peer_exchange import (
    Caps,
    Line,
    Member,
    View,
    authenticate,
    inspect_order,
    step,
)
from popperpad.core.peer_reader import check_answer, result_for
from popperpad.core.result import Accept, Reject
from popperpad.peer.client import Client, science
from popperpad.peer.identity import sign
from popperpad.peer.transport import Address
from popperpad.science import principal


@pytest.mark.parametrize("data", [
    b'{"a":-0}\n', b'{"a":0.1}\n', b'{"a":1e0}\n', b'{"a":1,"a":1}\n',
    b'{"a": null}\n', b'{}', b'{}{}\n', b'{"k":NaN}\n', b'[]\n', b'{"n":-1}\n',
    b'{"n":9007199254740992}\n', b'{"a":1,"\\u0061":1}\n', b'{"a":"\\udfff"}\n',
    b'{"a":"\xff"}\n', b'{"a":' + b'[' * 128 + b']' * 128 + b'}\n',
    b'{"a":[' + b'1,' * 2048 + b'2]}\n', b' ' * 65537,
])
def test_canonical_decoder(data):
    with pytest.raises(ValueError):
        decode(data)


def test_unknown_sensor_holds_and_manual_stop_latches():
    gate = Gate()
    for clear in (True, False, True, None, True):
        gate = gate.poll(clear=clear, live=True, control="enabled")
        assert not gate.permitted
    assert not gate.poll(clear=True, live=True, control="paused").permitted
    gate = gate.poll(clear=True, live=True, control="enabled")
    assert gate.permitted
    for action in ("disabled", "unknown", None):
        closed = gate.poll(clear=True, live=True, control=action)
        assert closed.stopped and not closed.poll(clear=True, live=True, control="enabled").permitted
    assert gate.poll(clear=True, live=False, control="enabled").stopped


class World:
    def __init__(self):
        self.buyer = Ed25519PrivateKey.generate()
        self.worker = Ed25519PrivateKey.generate()
        self.a, self.b = principal(self.buyer), principal(self.worker)
        self.issuer = principal(Ed25519PrivateKey.generate())
        self.api = Client(Address(self.issuer, "127.0.0.1", 1), clock=lambda: 100)
        user = Member("both", 1)
        self.initial = View("head", 3, 101, 0, user, user, user, 3, 3, Line(), None, self.a, 0)
        self.record = science(self.buyer, self.issuer, {
            "kind": "compute", "question": "Least rank equal to two",
            "domain": [0, 4], "combine": "ordered-cover", "predicate": {"op": "equals", "target": 2},
        })

    def cmd(self, action, **body):
        key = self.buyer if action in ("post", "cancel", "role") else self.worker
        return authenticate(self.api.prepare(key, action, body), self.issuer)

    def post(self, mode, amount):
        return self.cmd("post", record=self.record, topic="q", mode=mode, amount=amount, worker=self.b)

    def claim(self, cmd, limit=0):
        body = cmd.body()
        return self.cmd("claim", job=cmd.binding, mode=body["mode"], amount=body["amount"],
                        limit=limit, caps=asdict(Caps(4, 1, 128 << 20, 9)))


def test_reserve_and_cancel_against_arithmetic_spec():
    w = World()
    for mode, amount in product(("gift", "credit", "barter"), range(5)):
        if (mode == "gift") != (amount == 0):
            with pytest.raises(ValueError):
                w.post(mode, amount)
            continue
        order = w.post(mode, amount)
        cancel = w.cmd("cancel", job=order.binding)
        for cash in range(5):
            view = replace(w.initial, actor_credit=cash, buyer_credit=cash)
            posted = step(view, order)
            charge = amount if mode == "credit" else 0
            if cash < charge:
                assert posted == Reject("insufficient_credit")
                continue
            assert isinstance(posted, Accept)
            assert sum(e.before - e.after for e in posted.effects) == charge
            assert all(e.principal == w.a for e in posted.effects)
            line = posted.next_state.line
            held = replace(view, deal=posted.next_state.deal, actor_credit=cash-charge,
                           buyer_credit=cash-charge, line=line[2] if line else Line())
            closed = step(held, cancel)
            assert sum(e.after - e.before for e in closed.effects) == charge
            assert closed.next_state.deal.phase == "cancelled"
            if mode == "barter":
                assert held.line.pending == order.binding
                assert closed.next_state.line[2].pending is None
            assert step(replace(held, deal=closed.next_state.deal), cancel) == Reject("unknown_or_closed")


def test_barter_full_bounded_netting_domain_and_both_orientations():
    w = World()
    for a, b, net in product(("a", "b"), ("a", "b"), range(-4, 5)):
        if a != b:
            assert Line(net).debt(a, b) == -Line(net).debt(b, a)
    for amount in (1, 2, 3):
        order = w.post("barter", amount)
        deal = step(w.initial, order).next_state.deal
        for limit in range(5):
            cmd = w.claim(order, limit)
            for debt in range(-4, 5):
                net = debt if w.a < w.b else -debt
                v = replace(w.initial, deal=deal, line=Line(net, order.binding))
                grant = step(v, cmd)
                if debt + amount > limit:
                    assert grant == Reject("debt_limit")
                    continue
                lease = grant.next_state.deal.lease
                ref = {"job": order.binding, "attempt": lease.attempt}
                live = step(replace(v, deal=grant.next_state.deal), w.cmd("start", **ref))
                answer = result_for(deal.terms.problem, 2)
                finish = w.cmd("finish", **ref, answer=answer)
                settled = step(replace(v, deal=live.next_state.deal), finish)
                assert settled.effects == ()
                line = settled.next_state.line[2]
                assert line.debt(w.a, w.b) == debt + amount
                assert line.pending is None
                assert isinstance(step(replace(v, deal=settled.next_state.deal, line=line), finish), Reject)


def test_checked_settlement_requires_exact_lease_and_all_authority_inputs():
    w = World()
    order = w.post("credit", 3)
    deal = step(w.initial, order).next_state.deal
    v = replace(w.initial, actor_credit=0, buyer_credit=0, deal=deal)
    grant = step(v, w.claim(order)).next_state.deal
    ref = {"job": order.binding, "attempt": grant.lease.attempt}
    start = w.cmd("start", **ref)
    live = step(replace(v, deal=grant), start).next_state.deal
    finish = w.cmd("finish", **ref, answer=result_for(deal.terms.problem, 2))
    wrong = w.cmd("finish", **ref, answer=result_for(deal.terms.problem, 3))
    for current, worker, sponsor, unexpired, started, exact in product((False, True), repeat=6):
        snapshot = replace(v, epoch=3 if current else 4, now=109 if unexpired else 110,
                           actor=Member("worker", 1 if worker else 2),
                           buyer=Member("requester", 1 if sponsor else 2),
                           deal=live if started else grant)
        before = repr(snapshot)
        result = step(snapshot, finish if exact else wrong)
        if all((current, worker, sponsor, unexpired, started, exact)):
            assert isinstance(result, Accept)
            assert [(e.principal, e.before, e.after) for e in result.effects] == [(w.b, 0, 3)]
        else:
            assert isinstance(result, Reject)
        assert repr(snapshot) == before
    assert step(replace(v, deal=live), start) == Reject("wrong_phase")
    assert step(replace(v, deal=grant), w.cmd("cancel", job=order.binding)) == Reject("lease_live")
    assert isinstance(step(replace(v, deal=grant, now=110), w.claim(order)), Accept)
    assert isinstance(step(replace(v, deal=live, actor_credit=MAX_INT), finish), Reject)


def test_signed_terms_own_their_bytes_and_strict_identity():
    w = World()
    order = w.post("credit", 3)
    terms = inspect_order(order)
    w.record["spec"]["predicate"]["target"] = 7
    order.body()["record"]["spec"].clear()
    assert inspect_order(order) == terms and terms.problem.target == 2
    bad = decode(order.raw)
    bad["body"]["amount"] = 99
    with pytest.raises(ValueError, match="signature"):
        authenticate(canonical_json_bytes(bad), w.issuer)
    with pytest.raises(ValueError, match="issuer"):
        authenticate(order.raw, w.b)
    for bad_number in (True, "3", 0, None):
        bad["body"]["amount"] = bad_number
        bad.pop("signature", None)
        signed = sign(w.buyer, bad["domain"], bad)
        with pytest.raises(ValueError):
            inspect_order(authenticate(canonical_json_bytes(signed), w.issuer))
    partial = result_for(terms.problem, None)
    partial["checked_stop"] = 1
    with pytest.raises(ValueError, match="incomplete"):
        check_answer(terms.problem, order.body()["record"], partial)
    assert digest(order.body()["record"]) == terms.problem.claim


def test_squares_requires_mathematical_witness():
    w = World()
    w.record = science(w.buyer, w.issuer, {"kind": "two-squares", "question": "Represent 25", "n": 25})
    problem = inspect_order(w.post("gift", 0)).problem
    check_answer(problem, w.record, result_for(problem, [3, 4]))
    for invalid in (None, [4, 3], [3, 5], [False, 5], 25):
        with pytest.raises(ValueError):
            check_answer(problem, w.record, result_for(problem, invalid))


@pytest.mark.parametrize("mode,amount", [("credit", 3), ("barter", 3), ("gift", 0)])
def test_upgrade_does_not_rebind_signed_work_or_change_the_agreed_transfer(mode, amount):
    from popperpad.core.peer_exchange import can_work
    from popperpad.peer.client import runtime_id

    w = World()
    # Actual SHA-256 of the arithmetic program at 63ae4bd.
    previous = "sha256:dd6acd9100fe53cd05d472dd934ec903214ce8675183925e995ee9d1cc88fa8c"
    current = runtime_id()
    assert current != previous
    record = {k: v for k, v in w.record.items() if k != "signature"}
    results = []
    for runtime, other in ((previous, current), (current, previous)):
        subject = {**record, "spec": {**record["spec"], "runtime": runtime}}
        w.record = sign(w.buyer, subject["format"], subject)
        order = w.post(mode, amount)
        terms = inspect_order(order)
        limit = amount if mode == "barter" else 0
        consent = dict(who=w.b, mode=mode, minimum=amount, limit=limit,
                       caps=Caps(4, 1, 128 << 20, 9), now=101)
        can_work(terms, runtime=runtime, **consent)
        with pytest.raises(ValueError, match="runtime"):
            can_work(terms, runtime=other, **consent)
        posted = step(w.initial, order)
        held = posted.next_state
        cash = 3 - (amount if mode == "credit" else 0)
        v = replace(w.initial, deal=held.deal, actor_credit=0, buyer_credit=cash,
                    line=held.line[2] if held.line else Line())
        claim = step(v, w.claim(order, limit)).next_state.deal
        ref = dict(job=order.binding, attempt=claim.lease.attempt)
        live = step(replace(v, deal=claim), w.cmd("start", **ref)).next_state.deal
        state = replace(v, deal=live)
        answer = result_for(terms.problem, 2)
        for altered in ({**answer, "runtime": other}, {**answer, "checked_stop": 3}):
            assert step(state, w.cmd("finish", **ref, answer=altered)) == Reject("invalid_evidence")
        command = w.cmd("finish", **ref, answer=answer)
        done = step(state, command)
        assert isinstance(done, Accept)
        assert step(replace(v, deal=done.next_state.deal), command) == Reject("unknown_or_closed")
        line = done.next_state.line
        results.append((posted.effects, done.effects, line, done.next_state.deal.phase))
        assert sum(e.after - e.before for e in done.effects) == 3 - cash
        if mode == "barter":
            assert line[2].debt(w.a, w.b) == amount and line[2].pending is None
        else:
            assert line is None
    assert results[0] == results[1]
