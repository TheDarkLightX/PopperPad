"""Observe the isolated settlement model. No product or ledger writes."""

from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

from peer_decisions import domain, lower


def rewards():
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    from models.peer_market import book
    from models.peer_market.evidence import review
    from popperpad.core.codec import canonical_json_bytes as encode
    from popperpad.core.codec import sha256_bytes as ref
    from popperpad.core.peer_reader import READER_POLICY, envelope, read_problem, result_for
    from popperpad.peer.identity import sign
    from popperpad.peer.publication import publish
    from popperpad.science import principal

    actors = [Ed25519PrivateKey.generate() for _ in range(7)]
    payer, worker, other = actors[:3]
    voters = {principal(k): k for k in actors[3:]}
    group = book.Group(ref(b"test"), tuple(sorted(voters)), 3, 1, ((principal(payer), 1),))
    initial = book.start(group)
    source, = initial.unspent

    def cmd(key, cell, tick, action, body):
        return encode(sign(key, book.COMMAND, {
            "domain": book.COMMAND, "actor": principal(key), "book": group.book,
            "input": cell.key, "tick": tick, "action": action, "body": body,
        }))

    def votes(state, command, tick, data=b"", enough=True):
        plan = book.propose(state, command, tick, data)
        return tuple((k, voters[k].sign(plan.message)) for k in group.members[:3 if enough else 2])

    proof = publish({"kind": "two-squares", "n": 65, "question": "65"}, [1, 8]).parts()
    claim = proof["science"]
    problem = read_problem(encode(claim))
    wrong = result_for(problem, [2, 7])
    manifest = envelope(problem.claim, ref(encode(wrong)), "bad-pair", "today")
    inputs = (b"unavailable", encode(proof),
              encode({"science": claim, "answer": wrong, "manifest": manifest}))
    labels = ("unknown", "valid", "checked-rejection")
    # Compare the *joint result*. Free scientific status is visible for
    # every setting, including missing, refunded or declined offers.
    shape = (3, 2, 2, 3, 2, 2, 2, 2)
    expected, observed = [], []
    for verdict, negative, funded, who, live, exact, quorum, fresh in domain(shape):
        data = inputs[verdict]
        pays = ((verdict == 1 or (verdict == 2 and negative)) and funded
                and who != 2 and live and exact and quorum and fresh)
        expected.append(2*verdict + int(pays))

        status = review(data)
        state, cell = initial, source
        if funded:
            task = {"kind": "check", "checker": READER_POLICY, "pay_rejections": bool(negative),
                    "artifact": ref(data if exact else b"other")}
            reserve = cmd(payer, cell, 1, "reserve", {
                "provider": (None, principal(worker), principal(other))[who],
                "task": task, "price": 1, "until": 3,
            })
            state = book.apply(state, reserve, 1, votes(state, reserve, 1))
            cell, = state.unspent
            if not fresh:
                refund = cmd(payer, cell, 3, "refund", {})
                state = book.apply(state, refund, 3, votes(state, refund, 3))
        at = 2 if live else 3
        command = cmd(worker, cell, at, "claim", {"verdict": status, "artifact": ref(data)})
        try:
            signatures = votes(state, command, at, data, bool(quorum))
            state = book.apply(state, command, at, signatures, data)
        except ValueError:
            pass
        if state.supply != 1 or review(data) != status:
            raise ValueError("accounting or public verdict changed")
        observed.append(2*labels.index(status) + state.funds(principal(worker)))
    return shape, expected, observed


def compare_services(binary, directory, check, interval):
    here = Path(__file__).resolve()
    root = here.parents[1]
    sys.path.insert(0, str(root))
    from models.peer_market import book

    if Path(book.__file__).resolve() != root / "models/peer_market/book.py":
        raise ValueError("wrong service model")
    files = [here, *(here.with_name(name) for name in ("peer_decisions.py", "check_peer_search.py")),
             *sorted((root / "models/peer_market").glob("*.py"))]
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
    shape, direct, actual = rewards()
    record = {"sources": hashes, "shape": shape, "reference": direct, "observed": actual}
    (directory / "service.observed.json").write_text(json.dumps(record, sort_keys=True), encoding="utf-8")
    for name, mutation in (("gate-unpaid", (2, 0)), ("credit-without-award", (2, 3))):
        check(binary, directory, name, [interval(0, n - 1) for n in shape], [interval(0, 5)],
              lower(shape, direct, actual, mutation))
    if direct != actual:
        raise ValueError("model deviates from service payment predicate")
