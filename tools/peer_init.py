"""Exact service decision over conditional local Init observations.

No compiler runs here. The hosted proof test exercises the real replay path.
"""
from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

from peer_decisions import domain, lower

# Review versus find, same versus alternate proof, provider, before expiry,
# unspent escrow, claimed policy and the independently supplied observation.
SHAPE = (2, 2, 2, 2, 2, 2, 5)


def decisions():
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

    from models.peer_market import book, init_terms, settlement
    from popperpad.core.codec import canonical_json_bytes as encode
    from popperpad.core.codec import sha256_bytes as ref
    from popperpad.peer.identity import sign
    from popperpad.science import principal

    keys = {principal(k): k for k in (Ed25519PrivateKey.generate() for _ in range(3))}
    buyer, seller, other = keys
    contract = book.Contract(ref(b"test net"), ref(b"test contract"), ref(b"unit"),
                             ((buyer, 1),), allow_init=True)
    statement, proof, alternate = "1 = 1", b"rfl", b"rfl\n"
    policy = init_terms.CHECKER
    start = book.start(contract)

    def act(cell, actor, action, tick, body, payload=b""):
        command = encode(sign(keys[actor], book.COMMAND, {
            "domain": book.COMMAND, "book": contract.book, "input": cell.key,
            "tick": tick, "action": action, "body": body, "actor": actor,
        }))
        return settlement.Action(command, payload)

    def claim(cell, kind, who, tick, candidate, checker):
        # Construct the signed assertion independently of the service verifier.
        body = {"verdict": "valid", "checker": checker, "kind": kind,
                "statement": ref(statement.encode()), "artifact": ref(candidate)}
        return act(cell, who, "claim", tick, body, candidate)

    states = []
    for kind in ("lean-proof", "lean-review"):
        task = {"kind": kind, "checker": policy, "statement": statement}
        if kind == "lean-review":
            task["candidate"] = proof.decode()
        offer = {"price": 1, "provider": seller, "until": 3, "task": task}
        live = settlement.direct(start, 1, act(start.unspent[0], buyer, "reserve", 1, offer))
        cell, = live.unspent
        paid = settlement.direct(live, 2, claim(cell, kind, seller, 2, proof, policy),
                                 local=init_terms.Observation(statement, proof))
        if paid.funds(seller) != 1:
            raise ValueError("missing positive control")
        states.append((kind, cell, paid, live))

    answers = []
    for review, changed, allowed, early, fresh, checker, seen in domain(SHAPE):
        kind, cell, paid, live = states[review]
        state = live if fresh else paid
        now = 2 if early else 3
        candidate = alternate if changed else proof
        actor = seller if allowed else other
        request = claim(cell, kind, actor, now, candidate, policy if checker else "other")
        observation = (
            None,
            init_terms.expected_output(statement, candidate),
            init_terms.Observation("1  = 1", candidate),
            init_terms.Observation(statement, proof if changed else alternate),
            init_terms.Observation(statement, candidate),
        )[seen]
        try:
            result = settlement.direct(state, now, request, local=observation)
        except ValueError:
            answers.append(0)
        else:
            if (result.funds(actor) != state.funds(actor) + 1 or result.supply != 1
                    or result.retired != state.retired | {cell.key}):
                raise ValueError("an accepted Init claim had the wrong effect")
            answers.append(1)
    return answers


def comparison(observed, negative):
    # Compare an independently written predicate to a checked lowering of
    # the actual Python effects. The deliberate faults change one rule each.
    table = lower(SHAPE, observed, observed, (0, 1))

    def build(e, variant, *inputs):
        if variant == "candidate":
            return table(e, variant, *inputs)
        review, changed, provider, early, fresh, policy, seen = inputs
        one, zero = e("Int", "1"), e("Int", "0")
        ok = e("Eq", seen, e("Int", "4"))
        if variant == "wrong" and negative == "trust-remote":
            ok = e("Select", e("Eq", seen, one), e("Eq", one, one), ok)
        if not (variant == "wrong" and negative == "swap-candidate"):
            mismatch = e("And", e("Eq", review, one), e("Eq", changed, one))
            ok = e("And", ok, e("Not", mismatch))
        for value in (provider, early, fresh, policy):
            ok = e("And", ok, e("Eq", value, one))
        return [e("Select", ok, one, zero)]

    return build


def compare_init(binary, directory, check, interval):
    here = Path(__file__).resolve()
    root = here.parents[1]
    sys.path.insert(0, str(root))
    from models.peer_market import book, evidence, init_terms, settlement
    from popperpad.core import codec, peer_codec
    from popperpad.peer import identity

    files = [here, here.with_name("peer_decisions.py"), here.with_name("check_peer_search.py")]
    for module in (book, evidence, init_terms, settlement, codec, peer_codec, identity):
        base = root if module.__name__.startswith("models.") else root / "src"
        path = base.joinpath(*module.__name__.split(".")).with_suffix(".py")
        if path.read_bytes() != Path(module.__file__).read_bytes():
            raise ValueError("different Init model dependency")
        files.append(path)
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
    observed = decisions()
    record = {"sources": hashes, "shape": SHAPE, "observed": observed}
    (directory / "init.observed.json").write_text(json.dumps(record, sort_keys=True), encoding="utf-8")
    for negative in ("trust-remote", "swap-candidate"):
        check(binary, directory, negative, [interval(0, n-1) for n in SHAPE],
              [interval(0, 1)], comparison(observed, negative))
