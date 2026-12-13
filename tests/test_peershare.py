"""Peershare files authorize only a local replay. Execution needs separate consent."""
from __future__ import annotations

import json
import os
import socket
import subprocess
import sys

import pytest

from popperpad.cli import main
from popperpad.core.codec import canonical_json_bytes
from popperpad.core.peer_codec import decode, digest
from popperpad.core.peer_reader import MAX_RECORD, result_for
from popperpad.peer import cli, peershare, share_worker
from popperpad.peer.identity import exclusive
from popperpad.peer.worker import Controls

pytestmark = pytest.mark.skipif(sys.platform not in ("linux", "darwin"), reason="POSIX file access")
LIMITS = ["--steps", "100", "--cpu-seconds", "5", "--memory-mib",
          os.environ.get("POPPERPAD_TEST_WORKER_MIB", "512"), "--wall-seconds", "1800"]


def forbidden(*args, **kwargs):
    pytest.fail("unexpected capability")


@pytest.fixture
def send(tmp_path, capsys, monkeypatch):
    monkeypatch.chdir(tmp_path)
    for name in ("initialize", "identity", "load_key", "service_key", "Client", "Endpoint",
                 "archive", "Requests", "work", "Controls"):
        monkeypatch.setattr(cli, name, forbidden)
    monkeypatch.setattr(socket, "socket", forbidden)

    def run(who, *args, fail=False):
        status = main(["peershare", "--home", str(tmp_path / who), *map(str, args)])
        data = capsys.readouterr()
        assert not (tmp_path / "popperpad_data").exists()
        if fail:
            assert status == 1 and not data.out, data
            return json.loads(data.err)["error"]
        assert status == 0 and not data.err, data.err
        return json.loads(data.out)

    return run


def test_readers_and_manual_answers_need_no_worker_key_or_roster(send, tmp_path, monkeypatch):
    monkeypatch.setattr(subprocess, "Popen", forbidden)
    task = send("alice", "ask", "q", "--squares", 65)
    key = task["request"]
    other = send("alice", "ask", "q2", "--squares", 65)["request"]
    assert key != other and task["steps"] == 6
    assert task["statement"]["n"] == 65 and "question" not in task["statement"]
    assert send("bob", "inspect", "q", key) == task
    assert send("bob", "inspect", "q", other, fail=True)

    monkeypatch.setattr(peershare, "Ed25519PrivateKey", None)
    one = send("bob", "answer", "q", key, "a", "--pair", 1, 8)
    two = send("carol", "answer", "q", key, "b", "--pair", 4, 7)
    assert one["citation"]["claim"] == two["citation"]["claim"] == key
    assert one["citation"]["bundle"] != two["citation"]["bundle"]
    for filename, answer in (("a", one), ("b", two)):
        assert send("alice", "check", filename, "--request", key) == answer
        assert send("alice", "check", filename, "--against", "q") == answer
        assert send("alice", "check", filename, "--against", "q2", fail=True)
        assert send("stranger", "check", filename, "--root", answer["citation"]["bundle"]) == answer
        assert send("alice", "check", filename, "--request", other, fail=True)
    assert send("carol", "check", "a", "--root", two["citation"]["bundle"], fail=True)
    assert send("bob", "answer", "q", key, "a", "--pair", 4, 7, fail=True)
    assert send("bob", "answer", "q", key, "c", "--pair", 1, 7, fail=True)
    assert send("alice", "check", "a", "--request", key) == one
    assert {p.name for p in tmp_path.iterdir()} == {"q", "q2", "a", "b"}


@pytest.mark.parametrize(("args", "result", "wrong"), [
    ("--mod 7 6 --start 7 --stop 21", "--rank 13", "--rank 20"),
    ("--equals 21 --start 7 --stop 21", "--empty", "--rank 21"),
    ("--equals 0 --stop 100", "--rank 0", "--empty"),
    ("--squares 65", "--pair 4 7", "--empty"),
])
def test_exact_predicate_or_no_output(send, tmp_path, args, result, wrong):
    key = send("alice", "ask", "q", *args.split())["request"]
    assert send("reader", "answer", "q", key, "a", *wrong.split(), fail=True)
    assert not (tmp_path / "a").exists()
    accepted = send("reader", "answer", "q", key, "a", *result.split())
    assert send("visitor", "check", "a", "--request", key) == accepted
    obj = decode((tmp_path / "a").read_bytes())
    obj["answer"]["output"]["witness"] = 99
    (tmp_path / "a").write_bytes(canonical_json_bytes(obj))
    assert send("visitor", "check", "a", "--request", key, fail=True)


def test_bounded_file_and_signature_before_accessing_worker(send, tmp_path, monkeypatch):
    key = send("alice", "ask", "q", "--squares", 65)["request"]
    monkeypatch.setattr(share_worker, "execute", forbidden)
    monkeypatch.setattr(share_worker, "Controls", forbidden)
    (tmp_path / "link").symlink_to("q")
    (tmp_path / "oversize").write_bytes(b"x" * (MAX_RECORD + 1))
    os.mkfifo("fifo")
    obj = decode((tmp_path / "q").read_bytes())
    obj["spec"]["n"] = 10
    (tmp_path / "changed").write_bytes(canonical_json_bytes(obj))
    for name in ("link", "oversize", "fifo", "changed"):
        pin = digest(obj) if name == "changed" else key
        assert send("bob", "solve", name, pin, "out", *LIMITS, fail=True)
    assert send("bob", "solve", "q", key, "out", "--steps", "5", *LIMITS[2:], fail=True)
    monkeypatch.setattr(share_worker, "sha256_bytes", lambda _: "sha256:" + "c" * 64)
    assert "kernel" in send("bob", "solve", "q", key, "out", *LIMITS, fail=True)
    assert not (tmp_path / "out").exists() and not (tmp_path / "bob").exists()


def test_team_enable_cannot_launch_or_be_changed_by_public_requests(send, tmp_path, monkeypatch):
    key = send("alice", "ask", "q", "--squares", 65)["request"]
    monkeypatch.setattr(share_worker, "execute", forbidden)
    home = tmp_path / "bob"
    home.mkdir(mode=0o700)
    team = Controls(home)
    team.set("enable")
    run = ("bob", "solve", "q", key, "a", *LIMITS)
    assert send("bob", "worker", "status") == {"state": "disabled", "last": None}
    assert send(*run, fail=True)
    send("bob", "worker", "enable")
    with exclusive(home, "worker"):
        assert "already active" in send(*run, fail=True)
    monkeypatch.setattr(share_worker, "clear", lambda: None)
    assert "held" in send(*run, fail=True)
    send("bob", "worker", "pause")
    assert send(*run, fail=True)
    send("bob", "worker", "disable")
    assert send(*run, fail=True)
    assert team.status() == {"state": "enabled", "last": None}
    assert not (tmp_path / "a").exists()


@pytest.mark.parametrize("stop", ["disable", "cancel", "deadline", "wrong"])
def test_control_after_launch_cannot_publish_invalid_or_cancelled_work(send, tmp_path, monkeypatch, stop):
    request = send("alice", "ask", "q", "--squares", 65)["request"]
    send("bob", "worker", "enable")
    controls = Controls(tmp_path / "bob" / "peershare")
    monkeypatch.setattr(share_worker, "clear", lambda: True)
    monkeypatch.setattr(share_worker, "POLL", 0)

    def pretend(source, problem, caps, home, deadline, allowed, progress):
        allowed()
        progress("computing", 2)
        if stop in {"disable", "cancel"}:
            controls.set(stop)
        if stop == "deadline":
            monkeypatch.setattr(share_worker, "time", type("Clock", (), {"monotonic": lambda: deadline}))
        pair = [1, 7] if stop == "wrong" else [1, 8]
        return result_for(problem, pair), {}

    monkeypatch.setattr(share_worker, "execute", pretend)
    assert send("bob", "solve", "q", request, "a", *LIMITS, fail=True)
    assert controls.status()["last"]["status"] == "stopped"
    assert not (tmp_path / "a").exists()


@pytest.mark.parametrize(("args", "answer"), [
    ("--squares 65", [1, 8]), ("--mod 7 6 --start 7 --stop 20", 13),
    ("--equals 20 --stop 20", None),
])
def test_real_disconnected_worker_and_independent_check(send, tmp_path, monkeypatch, args, answer):
    key = send("alice", "ask", "q", *args.split())["request"]
    monkeypatch.setattr(share_worker, "clear", lambda: True)
    send("bob", "worker", "enable")
    report = send("bob", "solve", "q", key, "out", *LIMITS)
    usage = report.pop("usage")
    assert usage["application_bytes"] == 0 and usage["peak_rss_bytes"] > 0
    assert send("bob", "worker", "status")["last"]["usage"] == usage
    assert send("bob", "worker", "disable")["state"] == "disabled"
    assert not list((tmp_path / "bob").rglob("*.pem"))
    assert not (tmp_path / "alice").exists()
    assert send("alice", "check", "out", "--request", key, "--export", "native") == report
    assert report["verified"] and report["output"] == {"witness": answer}
    binary = os.getenv("POPPERPAD_BUNDLE_BIN")
    if binary:
        native = json.loads(subprocess.check_output(
            [binary, "check-dir", "native/bundle", "native/options.json"], timeout=30))
        assert native["citation"]["bundle_root"] == report["citation"]["bundle"]
        assert native["claims"] == [{"claim_ref": key, "status": "exact",
                                     "reason": "replay_verified", "outcome": report["output"]}]


def test_local_priority_rotates_after_verified_help_without_creating_authority(send, tmp_path, monkeypatch):
    monkeypatch.setattr(subprocess, "Popen", forbidden)
    monkeypatch.setattr(share_worker, "control", forbidden)
    monkeypatch.setattr(share_worker, "solve", forbidden)
    a = send("alex", "ask", "q1", "--squares", 25)["request"]
    b = send("bob", "ask", "q2", "--squares", 10)["request"]
    large = send("other", "ask", "q3", "--squares", 1000)["request"]
    old = send("me", "ask", "old", "--squares", 65)["request"]
    send("bob", "answer", "old", old, "a", "--pair", 1, 8)
    order = ["--want", "alex", "q1", a, "--want", "bob", "q2", b]
    work = ["me", "plan", "--steps", 6, "--want", "other", "q3", large]
    assert send(*work, *order, "--turn", 0)["selected"][0]["label"] == "alex"
    credit = ["--helped-by", "bob", "a", old]
    for t in range(8):
        plan = send(*work, *order, *credit, "--turn", t)
        assert plan["eligible"] == 2 and plan["skipped"] == ["other"]
        assert len(plan["selected"]) == 1
        contact = plan["selected"][0]
        assert contact["request"] == (a if t == 3 else b)
        assert contact["contributions"] == int(t != 3)
        assert plan["due"] == {3: "alex", 7: "bob"}.get(t)
        assert plan["score_loss"] == int(t == 3)
        if t == 3:
            assert plan == send(*work, *order[4:], *order[:4], *credit, "--turn", t)
    assert not (tmp_path / "me").exists()

    assert send(*work, *order, *credit, *credit, "--turn", 0, fail=True)
    assert send(*work, *order, *order, "--turn", 0, fail=True)
    assert send(*work, *order, "--helped-by", "bob", "a", a, "--turn", 0, fail=True)
    again = send("me", "ask", "again", "--squares", 65)["request"]
    send("alex", "answer", "again", again, "a2", "--pair", 4, 7)
    assert send(*work, *order, *credit, "--helped-by", "alex", "a2", again, "--turn", 0, fail=True)
    assert send(*work, *order, "--turn", 0, "--want", "dan", "q1", a, fail=True)
    assert send(*work, *order, "--turn", 0, "--want", "bob", "old", old, fail=True)
    (tmp_path / "a").write_bytes(b"{}\n")
    assert send(*work, *order, *credit, "--turn", 0, fail=True)


def test_retained_question_is_checked_even_after_a_positive_digest_review(send, tmp_path, monkeypatch):
    original = send("alice", "ask", "q", "--squares", 65)["request"]
    other = send("other", "ask", "r", "--squares", 25)["request"]
    send("bob", "answer", "r", other, "a", "--pair", 3, 4)
    different = peershare.response(tmp_path / "a", other)
    assert different.citation.claim != original
    # Isolate the extra condition by giving it a prechecked but unrelated bundle.
    monkeypatch.setattr(peershare, "response", lambda *args: different)
    reason = send("alice", "check", "a", "--against", "q", "--export", "out", fail=True)
    assert "bytes" in reason and not (tmp_path / "out").exists()
    (tmp_path / "link").symlink_to("r")
    assert send("alice", "check", "a", "--against", "link", fail=True)
