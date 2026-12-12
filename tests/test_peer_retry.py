"""The retry record is local evidence. A fresh signed challenge is required for each round trip."""
import json
from dataclasses import asdict

import pytest
from test_peer_roundtrip import CAPS, now, rank, submit

from popperpad.cli import main
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.peer_codec import decode, digest
from popperpad.core.peer_reader import result_for
from popperpad.core.peer_receipt import REPLY, check_ack
from popperpad.peer import cli
from popperpad.peer.client import Client, Unconfirmed, science
from popperpad.peer.endpoint import Endpoint
from popperpad.peer.identity import exclusive, initialize, load_key, service_key, sign
from popperpad.peer.requests import Requests
from popperpad.peer.transport import Address


def local(endpoint):
    client = Client(Address(endpoint.key_id, "127.0.0.1", 1), clock=now)

    def exchange(peer, packet):
        assert peer == endpoint.key_id
        return decode(canonical_json_bytes(endpoint.handle(decode(canonical_json_bytes(packet)))))

    exchange.remaining = 1 << 20
    client._exchange = exchange
    return client


def test_disconnect_after_accept_reload_verify_and_resubmit(tmp_path):
    initialize(tmp_path / "issuer", 9)
    worker = initialize(tmp_path / "worker")
    author = load_key(tmp_path / "issuer")
    operator = load_key(tmp_path / "worker")
    source = Endpoint(tmp_path / "issuer", clock=now)
    client = local(source)
    issuer = source.key_id
    submit(client, author, "role", person=worker, role="worker")
    raw = client.prepare(author, "post", {"mode": "credit", "amount": 6, "worker": worker,
                         "topic": "math", "record": science(author, issuer, rank())}, 7200)
    job = client.submit(raw)["job"]
    grant = submit(client, operator, "claim", job=job, mode="credit",
                   amount=6, limit=0, caps=asdict(CAPS))
    ref = {"job": job, "attempt": grant["attempt"]}
    submit(client, operator, "start", **ref)
    answer = result_for(client.order(job).terms.problem, 6)
    finish = client.prepare(operator, "finish", {**ref, "answer": answer})
    save = tmp_path / "worker/requests"
    sent = []

    def lose(peer, packet):
        sent.append(source.handle(packet))
        assert sent[-1]["value"]["receipt"]["phase"] == "complete"
        raise TimeoutError("connection lost")

    client._exchange = lose
    with pytest.raises(Unconfirmed) as error:
        client.submit(finish, save=save, publication=raw)
    request = error.value.request_id
    assert request == sha256_bytes(finish)
    saved = Requests(save)
    assert saved.recent(1)[0]["status"] == "unconfirmed"
    cmd, context, proof = saved.read(request)
    assert cmd.raw == finish and context == raw and proof is None
    head = sent[0]["value"]["head"]
    restarted = local(Endpoint(tmp_path / "issuer", clock=now, expected_head=head))
    receipt = restarted.submit(cmd.raw, save=save, publication=context)
    assert restarted.submit(cmd.raw, save=save, publication=context) == receipt
    assert submit(restarted, operator, "account", other=issuer)["credit"] == 6
    assert submit(restarted, author, "account", other=worker)["credit"] == 3
    proof = saved.read(request)[2]
    assert saved.recent(1)[0]["status"] == "recorded"
    ack = check_ack(proof, issuer, request)
    assert ack["head"] == head and ack["receipt"] == receipt
    with pytest.raises(ValueError):
        check_ack(proof, worker, request)
    with pytest.raises(ValueError):
        check_ack(proof, issuer, job)
    for key, changed in [("challenge", worker), ("publication", None), ("format", "v9")]:
        with pytest.raises(ValueError):
            check_ack(canonical_json_bytes({**decode(proof), key: changed}), issuer, request)
    # A genuine issuer signature on other terms still fails against the publication and result.
    for name, value in [("amount", 0), ("mode", "barter"), ("answer", job), ("attempt", job)]:
        doc = decode(proof)
        doc["reply"]["value"]["receipt"][name] = value
        doc["reply"].pop("signature")
        doc["reply"] = sign(service_key(tmp_path / "issuer"), REPLY, doc["reply"])
        with pytest.raises(ValueError):
            check_ack(canonical_json_bytes(doc), issuer, request)


def test_receipt_conflict_does_not_replace_first_proof(tmp_path):
    home = tmp_path / "issuer"
    initialize(home)
    author = load_key(home)
    client = local(Endpoint(home, clock=now))
    raw = client.prepare(author, "role", {"person": "ab" * 32, "role": "both"})
    save = home / "requests"
    client.submit(raw, save=save)
    saved = Requests(save)
    command, _, proof = saved.read(sha256_bytes(raw))
    doc = decode(proof)
    reply = doc["reply"]
    reply["value"]["head"] = digest({"different": True})
    reply.pop("signature")
    with pytest.raises(ValueError, match="conflicting"):
        saved.confirm(command, None, doc["challenge"], sign(service_key(home), REPLY, reply))
    assert saved.read(command.binding)[2] == proof
    assert check_ack(proof, client.address.key, command.binding)["receipt"] == command.body()


def test_cli_init_post_inspect_cancel_and_check_without_private_key(tmp_path, capsys, monkeypatch):
    home = tmp_path / "local"
    reader = tmp_path / "never-created"

    def run(*args, directory=home, ok=True):
        result = main(["peer", "--home", str(directory), *map(str, args)])
        out = capsys.readouterr()
        assert result == (0 if ok else 1), out.err
        return json.loads(out.out if ok else out.err)

    created = run("init", "--credits", 5)
    issuer = created["issuer"]
    assert created["key"] != issuer
    assert run("id") == {"key": created["key"], "issuer": issuer, "profile": "combined"}
    assert run("worker", "status")["state"] == "disabled"
    client = local(Endpoint(home, clock=now))
    monkeypatch.setattr(cli, "Client", lambda address, **kwargs: client)
    link = str(client.address)
    post = run("post", link, "math", "--mode", "credit", "--amount", 5, "--squares", 65)
    job = post["job"]
    assert run("balance", link)["credit"] == 0
    assert run("find", link, "math", directory=reader)["offers"] == [{"peer": link, "job": job}]
    assert run("show", link, job, directory=reader)["record"]["spec"]["n"] == 65
    assert run("retry", link, job) == post
    assert run("requests")["requests"][0]["request"] == job
    assert "insufficient_credit" in run("post", link, "math", "--mode", "credit", "--amount", 5,
                                       "--squares", 65, ok=False)["error"]
    assert run("requests", "--limit", 1)["requests"][0]["status"] == "refused"
    assert run("cancel", link, job)["phase"] == "cancelled"
    assert run("balance", link)["credit"] == 5
    copy = tmp_path / "receipt"
    local_ack = run("receipt", job, "--export", copy)
    assert run("check-receipt", copy, "--request", job, "--issuer", issuer, directory=reader) == local_ack
    assert not reader.exists()
    assert "unrequested" in run("check-receipt", copy, "--request", sha256_bytes(b"no"), "--issuer",
                               issuer, directory=reader, ok=False)["error"]


def test_private_state_and_exclusive_local_roles(tmp_path):
    home = tmp_path / "device"
    initialize(home)
    with exclusive(home, "server"), exclusive(home, "worker"):
        for kind in ("server", "worker"):
            with pytest.raises(ValueError, match="already active"), exclusive(home, kind):
                pytest.fail("second holder")
    home.chmod(0o755)
    with pytest.raises(PermissionError):
        load_key(home)
    with pytest.raises(PermissionError):
        Requests(home / "requests")
