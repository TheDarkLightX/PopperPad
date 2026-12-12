"""Loopback exercises use generated keys, an injected clock and tiny arithmetic."""
import json
import os
import sys
import threading
from contextlib import contextmanager
from dataclasses import asdict

import pytest

from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import decode
from popperpad.core.peer_exchange import Caps
from popperpad.core.peer_reader import result_for
from popperpad.peer.client import Client, Refused, discover, science
from popperpad.peer.content import cached
from popperpad.peer.endpoint import Endpoint
from popperpad.peer.identity import initialize, load_key, service_key
from popperpad.peer.transport import Address, Server
from popperpad.peer.worker import Controls, work
from popperpad.science import principal


def now():
    return 100


def client(link):
    return Client(link, clock=now, timeout=300)


@contextmanager
def serving(home, routes=()):
    endpoint = Endpoint(home, routes=routes, clock=now)
    with Server(home, "127.0.0.1", 0, endpoint) as server:
        server.timeout_seconds = 300
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
        thread.start()
        try:
            yield client(server.link)
        finally:
            server.shutdown()
            thread.join()


def rank():
    return {"kind": "compute", "question": "Least n congruent to 6 mod 7?",
            "domain": [0, 32], "combine": "ordered-cover",
            "predicate": {"op": "mod-equals", "modulus": 7, "remainder": 6}}


def submit(peer, key, action, **body):
    return peer.submit(peer.prepare(key, action, body))


def order(peer, key, worker, mode, amount, spec=None):
    raw = peer.prepare(key, "post", {"worker": worker, "amount": amount, "mode": mode,
                       "topic": "number-theory", "record": science(key, peer.address.key, spec or rank())}, 7200)
    return peer.submit(raw)["job"]


# Linux wait4 can include the parent's resident pages before exec. The
# full-suite process is larger than the isolated peer suite (128 MiB in CI).
CAPS = Caps(100, 5, int(os.getenv("POPPERPAD_TEST_WORKER_MIB", "256")) << 20, 1800)


@pytest.mark.skipif(sys.platform not in ("linux", "darwin"), reason="POSIX child")
def test_first_trip_discovery_outbound_work_and_cold_reopen(tmp_path):
    publisher, worker, entry, mirror = (tmp_path / n for n in ("pub", "worker", "entry", "mirror"))
    initialize(publisher)
    issuer = principal(service_key(publisher))
    who = initialize(worker)
    initialize(entry)
    initialize(mirror)
    author = load_key(publisher)
    with serving(entry, (("number-theory", issuer),)) as directory, serving(publisher) as source:
        job = order(source, author, who, "gift", 0)
        assert discover(directory, "number-theory").offers == ()
        source_link = Address.parse(str(source.address))
        directory.announce(service_key(publisher), "number-theory", source_link, 1)
        found = discover(directory, "number-theory")
        assert found.offers == ((source_link, job),)
        peer = client(found.offers[0][0])
        assert peer.order(job).terms.problem.target == 6
        with pytest.raises(ValueError, match="enable"):
            work(peer, worker, job, CAPS, mode="gift", minimum=0, sensor=lambda: True)
        submit(source, author, "role", person=who, role="worker")
        controls = Controls(worker)
        controls.set("enable")
        with pytest.raises(ValueError, match="held"):
            work(peer, worker, job, CAPS, mode="gift", minimum=0, sensor=lambda: None)
        receipt = work(peer, worker, job, CAPS, mode="gift", minimum=0, sensor=lambda: True)
        assert receipt["amount"] == 0 and receipt["worker"] == who
        assert controls.status()["last"]["checked"] == 32
        verified = source.result(job)
        assert decode(verified.answer)["output"] == {"witness": 6}
        assert receipt["answer"] == sha256_bytes(verified.answer)
        verified.mirror(mirror)
        with pytest.raises(PermissionError, match="TLS"):
            client(Address(who, source_link.host, source_link.port)).lookup("number-theory")
        assert source.lookup("number-theory")[0] == ()
        assert not peer.call("current", job=job, attempt=receipt["attempt"])["current"]
    with serving(mirror) as other:
        # The original holder and directory are down. No key, CAS or prior response is passed.
        reopened = client(other.address).fetch(verified.citation.bundle, reverse=True)
        disconnected = client(source_link)
        budget = disconnected.remaining
        copy, holder = disconnected.fallback(verified.citation.bundle, (other.address,))
        assert copy == verified and holder == other.address and 0 < disconnected.remaining < budget
        with pytest.raises(ValueError, match="distinct"):
            disconnected.fallback(verified.citation.bundle, (source_link,))
        assert reopened == verified == cached(mirror, verified.citation.bundle)
        reopened.export(tmp_path / "export")
        assert json.loads((tmp_path / "export/options.json").read_bytes())["offers"] == {
            verified.citation.claim: [decode(verified.answer)]}
    with serving(publisher) as recovered:
        assert recovered.result(job) == verified


def test_paid_receipt_lost_and_worker_respend(tmp_path):
    issuer = initialize(tmp_path / "pub", 20)
    who = initialize(tmp_path / "worker")
    author, seller = (load_key(tmp_path / n) for n in ("pub", "worker"))
    with serving(tmp_path / "pub") as peer:
        submit(peer, author, "role", person=who, role="both")
        job = order(peer, author, who, "credit", 12)
        assert submit(peer, author, "account", other=who)["credit"] == 8
        with pytest.raises(Refused, match="insufficient_credit"):
            order(peer, author, who, "credit", 9)
        with pytest.raises(Refused, match="terms_changed"):
            submit(peer, seller, "claim", job=job, mode="gift", amount=0, limit=0, caps=asdict(CAPS))
        grant = submit(peer, seller, "claim", job=job, mode="credit", amount=12, limit=0, caps=asdict(CAPS))
        ref = {"job": job, "attempt": grant["attempt"]}
        submit(peer, seller, "start", **ref)
        problem = peer.order(job).terms.problem
        with pytest.raises(Refused, match="invalid_evidence"):
            submit(peer, seller, "finish", **ref, answer=result_for(problem, 7))
        assert submit(peer, seller, "account", other=issuer)["credit"] == 0
        raw = peer.prepare(seller, "finish", {**ref, "answer": result_for(problem, 6)})
        first = peer.submit(raw)
        first["amount"] = 300
        assert peer.submit(raw)["amount"] == 12
    with serving(tmp_path / "pub") as peer:
        assert peer.submit(raw)["amount"] == 12
        assert submit(peer, seller, "account", other=issuer)["credit"] == 12
        new_job = order(peer, seller, issuer, "credit", 5)
        assert submit(peer, seller, "account", other=issuer)["credit"] == 7
        submit(peer, seller, "cancel", job=new_job)
        assert submit(peer, seller, "account", other=issuer)["credit"] == 12
        assert submit(peer, author, "account", other=who)["credit"] == 8


def test_barter_limit_and_reversal_without_tokens(tmp_path):
    initialize(tmp_path / "pub")
    initialize(tmp_path / "worker")
    a, b = (load_key(tmp_path / n) for n in ("pub", "worker"))
    spec = {"kind": "two-squares", "question": "Sum to 65", "n": 65}
    with serving(tmp_path / "pub") as peer:
        submit(peer, a, "role", person=principal(b), role="both")
        for buyer, seller, amount, limit in ((a, b, 7, 7), (b, a, 7, 0)):
            job = order(peer, buyer, principal(seller), "barter", amount, spec)
            with pytest.raises(Refused, match="pair_busy"):
                order(peer, seller, principal(buyer), "barter", 1)
            args = {"job": job, "mode": "barter", "amount": amount, "caps": asdict(CAPS)}
            if buyer == a:
                with pytest.raises(Refused, match="debt_limit"):
                    submit(peer, seller, "claim", **args, limit=6)
            grant = submit(peer, seller, "claim", **args, limit=limit)
            ref = {"job": job, "attempt": grant["attempt"]}
            submit(peer, seller, "start", **ref)
            answer = result_for(peer.order(job).terms.problem, [1, 8])
            submit(peer, seller, "finish", answer=answer, **ref)
            account = submit(peer, seller, "account", other=principal(buyer))
            assert (account["owed"], account["owe"], account["credit"]) == (limit, 0, 0)
            assert peer.result(job).answer == canonical_json_bytes(answer)
