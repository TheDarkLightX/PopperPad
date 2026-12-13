"""Observe one-time use and unrelated updates in the external ledger model."""
from __future__ import annotations

import hashlib
import json
import sys
from dataclasses import replace
from pathlib import Path

from peer_decisions import domain, lower


def competing():
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    from models.peer_market import book, settlement
    from models.peer_market.evidence import report
    from popperpad.core.codec import canonical_json_bytes as encode
    from popperpad.core.codec import sha256_bytes as ref
    from popperpad.core.peer_reader import READER_POLICY
    from popperpad.peer.identity import sign
    from popperpad.peer.publication import publish
    from popperpad.science import principal

    keys = {principal(k): k for k in (Ed25519PrivateKey.generate() for _ in range(3))}
    buyer, bob, carol = keys
    opening = book.Contract(ref(b"net"), ref(b"one"), ref(b"asset"), ((buyer, 1), (buyer, 1)))
    data = encode(publish({"kind": "two-squares", "n": 65, "question": "65"}, [1, 8]).parts())
    task = {"kind": "check", "artifact": ref(data), "pay_rejections": False, "checker": READER_POLICY}

    def act(cell, actor, verb, body, tick, evidence=b""):
        return settlement.Action(encode(sign(keys[actor], book.COMMAND, {
            "domain": book.COMMAND, "book": opening.book, "input": cell.key,
            "tick": tick, "action": verb, "body": body, "actor": actor,
        })), evidence)

    state = book.start(opening)
    for source in state.unspent:
        action = act(source, buyer, "reserve", {"price": 1, "provider": None,
                     "task": task, "until": 4}, 1)
        state = settlement.direct(state, 1, action)
    left, right = state.unspent
    review = report(task, data, 2)
    claim = act(left, bob, "claim", review, 2, data)
    other = act(left, carol, "claim", review, 2, data)
    separate = act(right, carol, "claim", review, 2, data)
    states = (state, *(settlement.direct(state, 2, a) for a in (claim, other, separate)))
    journals = [settlement.prepare(state, 2, (claim,), p) for p in settlement.POLICIES]
    shape = (2, 4, 2, 2, 2, 2, 2)
    reference, observed = [], []
    for mode, prior, domain_ok, now, payload, statement, subject in domain(shape):
        # Independent two-input model. Bob claims the left credit. The four
        # histories are empty, same claim, other claimant on it, and disjoint.
        paid = bool(domain_ok and now and payload and statement and subject and
                    (prior == 0 or (mode == 1 and prior == 3)))
        bob_before, carol_before = int(domain_ok and prior == 1), int(domain_ok and prior >= 2)
        reference.append(4 * (bob_before + int(paid)) + 2 * carol_before + int(paid))
        current = states[prior]
        if not domain_ok:
            # Present the signed action to a distinct pinned contract with its own genesis.
            current = book.start(replace(opening, address=ref(b"second")))
        journal = journals[mode]
        op = claim if subject else other
        if not payload:
            op = replace(op, evidence=b"different")
        credited = 0
        result = current
        try:
            result = settlement.accept(current, 2 if now else 4, (op,), settlement.POLICIES[mode],
                                       journal if statement else journal[:-1])
            credited = 1
        except ValueError:
            pass
        if result.supply != 2 or len(result.retired) != len(current.retired) + credited:
            raise ValueError("unexpected ledger effect")
        if not domain_ok and (credited or result != current):
            raise ValueError("cross-domain effect")
        observed.append(4 * result.funds(bob) + 2 * result.funds(carol) + credited)
    return shape, reference, observed


def compare_settlement(binary, directory, check, interval):
    here = Path(__file__).resolve()
    root = here.parents[1]
    sys.path.insert(0, str(root))
    from models.peer_market import book, evidence, init_terms, settlement
    from popperpad.core import peer_codec, peer_reader

    files = [here, here.with_name("peer_decisions.py"), here.with_name("check_peer_search.py")]
    for module in (book, evidence, init_terms, settlement, peer_codec, peer_reader):
        path = root.joinpath(*module.__name__.split(".")).with_suffix(".py")
        if module in (peer_codec, peer_reader):
            path = root / "src" / path.relative_to(root)
        if path.read_bytes() != Path(module.__file__).read_bytes():
            raise ValueError("different settlement dependency")
        files.append(path)
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
    shape, direct, actual = competing()
    packet = {"sources": hashes, "shape": shape, "reference": direct, "observed": actual}
    (directory / "settlement.observed.json").write_text(json.dumps(packet, sort_keys=True), encoding="utf-8")
    if direct != actual:
        raise ValueError("settlement effect differs from model")
    # 4 -> 9 gives Bob another credit on the spent input. 7 -> 2 drops a
    # valid payment solely because a different credit has been consumed.
    for name, mutation in (("repeat-credit", (4, 9)), ("stall-disjoint", (7, 2))):
        check(binary, directory, name, [interval(0, n - 1) for n in shape], [interval(0, 9)],
              lower(shape, direct, actual, mutation))
