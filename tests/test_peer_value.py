"""Qualification of an isolated exchange experiment using disposable keys."""
from __future__ import annotations

import json
from dataclasses import replace
from itertools import permutations

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from models.peer_market import book, reciprocity
from models.peer_market.evidence import RETRIEVAL, report, review
from popperpad.cli import main
from popperpad.core.codec import canonical_json_bytes as encode
from popperpad.core.codec import sha256_bytes as ref
from popperpad.core.peer_codec import MAX_INT, decode, digest
from popperpad.core.peer_reader import READER_POLICY, envelope, read_problem, result_for
from popperpad.peer.identity import sign
from popperpad.peer.publication import publish
from popperpad.science import principal


def sample():
    parts = publish({"kind": "two-squares", "question": "65", "n": 65}, [1, 8]).parts()
    return encode(parts)


def check_offer(candidate, negative=False):
    return {"kind": "check", "artifact": ref(candidate), "pay_rejections": negative, "checker": READER_POLICY}


def compute(candidate):
    return {"kind": "compute", "claim": digest(decode(candidate)["science"]), "checker": READER_POLICY}


def storage(data, period):
    return {"kind": "storage", "object": ref(data), "period": period, "challenge": ref(b"request challenge"),
            "bytes": len(data), "checker": RETRIEVAL}


def terms(task, price, provider=None, until=10):
    return {"task": task, "price": price, "provider": provider, "until": until}


def keys(count):
    entries = [Ed25519PrivateKey.generate() for _ in range(count)]
    return {principal(k): k for k in entries}


class Panel:
    def __init__(self):
        self.voters = keys(4)
        self.users = keys(4)
        self.a, self.b, self.c, self.d = self.users
        self.group = book.Group(ref(b"isolated example"), tuple(sorted(self.voters)), 3, 1, ((self.a, 10),))
        self.origin = book.start(self.group)
        self.initial, = self.origin.unspent
        self.math = sample()
        self.task = check_offer(self.math)

    def command(self, cell, who, action, body, tick=1):
        return encode(sign(self.users[who], book.COMMAND, {
            "domain": book.COMMAND, "book": self.group.book, "input": cell.key, "tick": tick,
            "action": action, "body": body, "actor": who,
        }))

    def votes(self, proposal, voters=None):
        chosen = self.group.members[:3] if voters is None else voters
        return tuple((k, self.voters[k].sign(proposal.message)) for k in chosen)

    def submit(self, state, cmd, tick, data=b"", received=b""):
        proposal = book.propose(state, cmd, tick, data, received)
        after = book.apply(state, cmd, tick, self.votes(proposal), data, received)
        assert after.supply == state.supply
        return after, proposal.outputs[0]

    def reserve(self, state, cell, task, price, tick=1, provider=None, until=10):
        cmd = self.command(cell, cell.owner, "reserve", terms(task, price, provider, until), tick)
        return self.submit(state, cmd, tick)


def test_anonymous_check_then_retrospective_award_storage_and_cpu(tmp_path, capsys):
    # The checked proof and its publication precede the entire group.
    path, home = tmp_path / "public", tmp_path / "no-reader-account"
    args = ["peer", "--home", str(home)]
    assert main([*args, "share", str(path), "--squares", "65", "--pair", "1", "8"]) == 0
    root = json.loads(capsys.readouterr().out)["citation"]["bundle"]
    assert main([*args, "check", str(path), root]) == 0
    assert json.loads(capsys.readouterr().out)["verified"] and not home.exists()
    candidate = path.read_bytes()
    assert review(candidate) == "valid"
    p = Panel()
    p.math, p.task = candidate, check_offer(candidate)
    assert p.task["artifact"] == ref(path.read_bytes())
    assert p.origin.funds(p.b) == 0 and review(p.math) == "valid"
    assert review(p.math) == "valid" and p.origin.funds(p.a) == 10
    held, ticket = p.reserve(p.origin, p.initial, p.task, 10, provider=p.b)
    assert held.funds(p.a) == held.funds(p.b) == 0
    result = report(p.task, p.math, 2)
    award = p.command(ticket, p.b, "claim", result, 2)
    earned, credit = p.submit(held, award, 2, p.math)
    assert earned.funds(p.b) == 10 and review(p.math) == "valid"
    with pytest.raises(ValueError, match="spent"):
        p.submit(earned, award, 2, p.math)

    data = b"opaque test fragment"
    task = storage(data, 4)
    held, ticket = p.reserve(earned, credit, task, 4, 3, p.c)
    assert held.funds(p.b) == 6 and held.supply == 10
    evidence = report(task, data, 4)
    request = p.command(ticket, p.c, "claim", evidence, 4)
    ack = p.users[p.b].sign(book.acknowledgement(request))
    stored, _ = p.submit(held, request, 4, data, ack)
    assert stored.funds(p.c) == 4 and stored.funds(p.b) == 6
    change, = (c for c in stored.unspent if c.owner == p.b)

    problem = sample()
    job = compute(problem)
    held, ticket = p.reserve(stored, change, job, 6, 5)
    # Open award. No grant or group membership for the responder.
    cmd = p.command(ticket, p.d, "claim", report(job, problem, 6), 6)
    paid, _ = p.submit(held, cmd, 6, problem)
    assert [paid.funds(k) for k in p.users] == [0, 0, 4, 6]
    assert paid.supply == 10 and all(c.offer is None for c in paid.unspent)
    assert review(path.read_bytes()) == "valid" and not home.exists()


def test_claim_or_refund_at_most_once_even_under_reordering():
    p = Panel()
    held, ticket = p.reserve(p.origin, p.initial, p.task, 9)
    a = p.command(ticket, p.b, "claim", report(p.task, p.math, 9), 9)
    b = p.command(ticket, p.c, "claim", report(p.task, p.math, 9), 9)
    c = p.command(ticket, p.a, "refund", {}, 10)
    conflicting = [(a, 9, p.math), (b, 9, p.math), (c, 10, b"")]
    # Even if all certificates were somehow delivered to the same reader,
    # no ordering would allow a second use of its consumed input.
    for first, *rest in permutations(conflicting):
        state, _ = p.submit(held, *first)
        for other in [first, *rest]:
            with pytest.raises(ValueError, match="spent"):
                p.submit(state, *other)
        assert state.supply == 10
        assert state.funds(p.a) == (10 if first[0] == c else 1)
    proposals = [book.propose(held, *item) for item in conflicting]
    locks = book.lock((), proposals[0])
    assert book.lock(locks, proposals[0]) == locks
    for proposal in proposals[1:]:
        with pytest.raises(ValueError, match="already voted"):
            book.lock(locks, proposal)
    with pytest.raises(ValueError, match="expired"):
        p.submit(held, p.command(ticket, p.b, "claim", report(p.task, p.math, 10), 10), 10, p.math)
    with pytest.raises(ValueError, match="refund"):
        p.submit(held, p.command(ticket, p.a, "refund", {}, 9), 9)


def test_decisive_rejection_qualifies_only_under_explicit_terms():
    p = Panel()
    parts = decode(p.math)
    problem = read_problem(encode(parts["science"]))
    parts["answer"] = result_for(problem, [1, 7])
    assert review(encode(parts)) == "unknown"  # stale envelope
    parts["manifest"] = envelope(problem.claim, digest(parts["answer"]), "bad-pair", "today")
    rejected = encode(parts)
    assert review(rejected) == "checked-rejection"
    task = check_offer(rejected, True)
    answer = report(task, rejected, 2)
    for req in (check_offer(rejected), compute(rejected)):
        held, ticket = p.reserve(p.origin, p.initial, req, 10)
        with pytest.raises(ValueError):
            p.submit(held, p.command(ticket, p.b, "claim", answer, 2), 2, rejected)
    held, ticket = p.reserve(p.origin, p.initial, task, 10)
    paid, _ = p.submit(held, p.command(ticket, p.b, "claim", answer, 2), 2, rejected)
    assert paid.funds(p.b) == 10
    parts["answer"]["output"]["witness"] = [1, 8]  # stale hash, no mathematical verdict
    for broken in (b"", b"compiler unavailable", b"{}\n", encode(parts), encode({"verified": True})):
        assert review(broken) == "unknown"
        with pytest.raises(ValueError):
            report(check_offer(broken, True), broken, 2)


def test_bound_to_buyer_provider_exact_task_and_artifact():
    p = Panel()
    for bad in (terms(p.task, 0), terms(p.task, True), terms(p.task, 11), terms(p.task, 6, p.a),
                terms(p.task, 1, until=1), terms({**p.task, "checker": ref(b"other")}, 1)):
        with pytest.raises(ValueError):
            p.submit(p.origin, p.command(p.initial, p.a, "reserve", bad), 1)
    with pytest.raises(ValueError):
        p.submit(p.origin, p.command(p.initial, p.b, "reserve", terms(p.task, 10)), 1)
    held, ticket = p.reserve(p.origin, p.initial, p.task, 10, provider=p.b)
    exact = report(p.task, p.math, 2)
    other = sample()
    for who, result, raw in (
        (p.b, exact, other), (p.c, exact, p.math), (p.a, exact, p.math),
        (p.b, {**exact, "verdict": "checked-rejection"}, p.math),
        (p.b, report(check_offer(other), other, 2), other),
    ):
        with pytest.raises(ValueError):
            p.submit(held, p.command(ticket, who, "claim", result, 2), 2, raw)
    with pytest.raises(ValueError):
        report(compute(other), p.math, 2)


def test_storage_uses_verified_bytes_the_right_period_and_a_buyer_ack():
    p = Panel()
    data = b"encrypted interval"
    task = storage(data, 4)
    held, ticket = p.reserve(p.origin, p.initial, task, 10)
    evidence = report(task, data, 4)
    cmd = p.command(ticket, p.c, "claim", evidence, 4)
    receipt = p.users[p.a].sign(book.acknowledgement(cmd))
    for tick, payload, ack, item in (
        (4, data, b"", evidence), (4, data, p.users[p.b].sign(book.acknowledgement(cmd)), evidence),
        (3, data, receipt, evidence), (5, data, receipt, evidence), (4, b"different", receipt, evidence),
        (4, data, receipt, {**evidence, "challenge": ref(b"different")}),
    ):
        with pytest.raises(ValueError):
            p.submit(held, p.command(ticket, p.c, "claim", item, tick), tick, payload, ack)
    othercmd = p.command(ticket, p.b, "claim", evidence, 4)
    with pytest.raises(ValueError, match="unconfirmed"):
        p.submit(held, othercmd, 4, data, receipt)


def test_certificates_require_distinct_pinned_signers_and_exact_decisions():
    p = Panel()
    members = p.group.members
    for group in (
        replace(p.group, threshold=2), replace(p.group, threshold=4),
        replace(p.group, members=members[:3], threshold=2),
        replace(p.group, members=members[:3] + members[2:3]),
        replace(p.group, grants=((p.a, MAX_INT), (p.b, 1))),
    ):
        with pytest.raises(ValueError):
            book.start(group)
    cmd = p.command(p.initial, p.a, "reserve", terms(p.task, 10))
    plan = book.propose(p.origin, cmd, 1)
    votes = p.votes(plan)
    for invalid in (votes[:-1], votes[::-1], (votes[0], votes[0], votes[2]),
                    (*votes[:2], (p.a, p.users[p.a].sign(plan.message))),
                    (*votes[:2], (members[2], votes[0][1]))):
        with pytest.raises(ValueError):
            book.apply(p.origin, cmd, 1, invalid)
    successor = book.apply(p.origin, cmd, 1, votes)
    assert book.apply(p.origin, cmd, 1, p.votes(plan, members[1:])) == successor
    another = p.command(p.initial, p.a, "reserve", terms(p.task, 9))
    with pytest.raises(ValueError, match="certificate"):
        book.apply(p.origin, another, 1, votes)
    with pytest.raises(ValueError, match="group"):
        book.apply(book.start(replace(p.group, nonce=ref(b"other book"))), cmd, 1, votes)
    with pytest.raises(ValueError, match="round"):
        book.apply(p.origin, cmd, 2, votes)


def test_disjoint_inputs_commute_and_split_votes_can_stall():
    p = Panel()
    p.group = replace(p.group, grants=((p.a, 7), (p.b, 3)))
    origin = book.start(p.group)
    commands = [p.command(c, c.owner, "reserve", terms(p.task, c.amount)) for c in origin.unspent]
    held = []
    for order in permutations(commands):
        state = origin
        for cmd in order:
            state, _ = p.submit(state, cmd, 1)
        held.append(state)
    assert held[0] == held[1] and held[0].supply == 10
    left = book.propose(origin, commands[0], 1)
    right = book.propose(origin, p.command(origin.unspent[0], p.a, "reserve", terms(p.task, 6)), 1)
    # Two honest votes for each choice leave both below q=3, even with no failures.
    for plan, voters in ((left, p.group.members[:2]), (right, p.group.members[2:])):
        with pytest.raises(ValueError, match="quorum"):
            book.certificate(p.group, plan.message, p.votes(plan, voters))


def test_two_party_credit_has_a_veto_and_debt_can_clear_across_services():
    p = Panel()
    left, right = sorted([p.a, p.b])
    group = replace(p.group, members=(left, right), threshold=2)
    book.start(group)
    with pytest.raises(ValueError, match="quorum"):
        book.certificate(group, b"one signer", ((left, p.users[left].sign(b"one signer")),))
    line = reciprocity.start(left, right, 5, 2, ref(b"two peers"))
    message, _ = reciprocity.offer(line, left, 5, 1, p.task, p.math)
    sigs = tuple(p.users[k].sign(message) for k in (left, right))
    with pytest.raises(ValueError):
        reciprocity.accept(line, left, 5, 1, p.task, p.math, sigs[0], b"")
    owed = reciprocity.accept(line, left, 5, 1, p.task, p.math, *sigs)
    assert owed.net == 5
    with pytest.raises(ValueError, match="limit"):
        reciprocity.offer(owed, left, 1, 1, p.task, p.math)
    task = compute(p.math)
    with pytest.raises(ValueError):
        reciprocity.accept(owed, right, 5, 2, task, p.math, *sigs)
    next_message, _ = reciprocity.offer(owed, right, 5, 2, task, p.math)
    both = tuple(p.users[k].sign(next_message) for k in (left, right))
    cleared = reciprocity.accept(owed, right, 5, 2, task, p.math, *both)
    assert cleared.net == 0 and cleared.head != line.head
    with pytest.raises(ValueError):
        reciprocity.accept(cleared, left, 5, 1, p.task, p.math, *sigs)
