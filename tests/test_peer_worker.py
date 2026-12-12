"""Real small Linux/Darwin children, generated peers and injected control readings."""
import subprocess
import sys
import time
from dataclasses import replace
from pathlib import Path

import pytest
from test_peer_roundtrip import CAPS, now, order, rank, serving, submit

from popperpad.core.peer_codec import decode
from popperpad.core.peer_exchange import Selection
from popperpad.core.peer_receipt import check_ack
from popperpad.peer import execution, worker
from popperpad.peer.client import Client, runtime_id
from popperpad.peer.identity import initialize, load_key
from popperpad.peer.requests import Requests
from popperpad.peer.worker import Controls, work

pytestmark = pytest.mark.skipif(sys.platform not in ("linux", "darwin"), reason="POSIX child")


def job_setup(home, device):
    issuer = initialize(home, 12)
    key = load_key(home)
    seller = initialize(device)
    controls = Controls(device)
    controls.set("enable")
    return issuer, key, seller, controls


def test_match_one_paid_witness_measured_and_independently_rechecked(tmp_path):
    issuer_home, device = tmp_path / "source", tmp_path / "seller"
    issuer, key, seller, controls = job_setup(issuer_home, device)
    pick = Selection("number-theory", issuer, seller, "credit", 5, runtime_id(), CAPS.steps, "squares")
    with serving(issuer_home) as peer:
        submit(peer, key, "role", person=seller, role="worker")
        assert peer.match(pick) is None
        gift = order(peer, key, seller, "gift", 0)
        problem = {"kind": "two-squares", "question": "Find a and b", "n": 65}
        first = order(peer, key, seller, "credit", 5, problem)
        assert peer.match(pick).order.job == first
        for mismatch in (replace(pick, publisher="ab" * 32), replace(pick, minimum=6),
                         replace(pick, worker="ab" * 32), replace(pick, topic="another"),
                         replace(pick, kind="rank"), replace(pick, steps=1)):
            assert peer.match(mismatch) is None
        before = peer.remaining
        receipt = work(peer, device, None, CAPS, selector=pick, mode="credit", minimum=5, sensor=lambda: True)
        usage = receipt["usage"]
        assert usage["application_bytes"] == before - peer.remaining > 0
        assert 0 < usage["peak_rss_bytes"] <= CAPS.memory_bytes
        assert 0 <= usage["cpu_us"] <= CAPS.cpu_seconds * 1_000_000
        assert 0 < usage["through_exit_us"] <= CAPS.wall_seconds * 1_000_000
        assert controls.status()["last"]["usage"] == usage
        assert peer.lookup("number-theory")[0] == (gift,)
        assert peer.match(pick) is None
        assert submit(peer, load_key(device), "account", other=issuer)["credit"] == 5
        verified = peer.result(first)
        assert decode(verified.answer)["output"]["witness"] == [1, 8]
    proof = Requests(device / "requests").read(receipt["request"])[2]
    offline = check_ack(proof, peer.address.key, receipt["request"])
    assert offline["receipt"]["answer"] == verified.citation.result


@pytest.mark.parametrize("control", ["pause", "cancel", "disable"])
def test_owner_latch_after_first_useful_chunk(tmp_path, monkeypatch, control):
    source, device = tmp_path / "issuer", tmp_path / "worker"
    issuer, key, seller, controls = job_setup(source, device)
    steps = 16384 + 7
    caps = replace(CAPS, steps=steps)
    problem = {**rank(), "domain": [0, steps], "predicate": {"op": "equals", "target": steps - 1}}
    events = []
    clears = []
    original = Controls.mark

    def mark(self, attempt, status, count):
        original(self, attempt, status, count)
        events.append((status, count))
        if status == "computing" and 0 < count < steps and events.count((status, count)) == 1:
            controls.set(control)
            time.sleep(worker.POLL)
        if status == "held":
            assert controls.status()["last"]["status"] == "held"
            assert count == 16384
            controls.set("resume")

    def sensor():
        if ("held", 16384) in events:
            clears.append(time.monotonic())
        return True

    monkeypatch.setattr(Controls, "mark", mark)
    with serving(source) as peer:
        submit(peer, key, "role", person=seller, role="worker")
        job = order(peer, key, seller, "credit", 3, problem)
        if control == "pause":
            work(peer, device, job, caps, mode="credit", minimum=3, sensor=sensor)
            assert events.index(("held", 16384)) < events.index(("complete", steps))
            assert len(clears) >= 2 and clears[1] - clears[0] >= worker.POLL
            assert decode(peer.result(job).answer)["output"]["witness"] == steps - 1
            assert submit(peer, load_key(device), "account", other=issuer)["credit"] == 3
        else:
            with pytest.raises(ValueError, match="worker stopped"):
                work(peer, device, job, caps, mode="credit", minimum=3, sensor=sensor)
            assert events[-1] == ("stopped", 16384)
            assert controls.read() == (("disabled" if control == "disable" else "enabled"), 1)
            assert peer.order(job).phase == "open"
            assert submit(peer, load_key(device), "account", other=issuer)["credit"] == 0
            submit(peer, key, "cancel", job=job)
            assert submit(peer, key, "account", other=seller)["credit"] == 12


def test_decline_over_budget_missing_witness_and_stale_start(tmp_path, monkeypatch):
    source, device = tmp_path / "issuer", tmp_path / "worker"
    issuer, key, seller, controls = job_setup(source, device)
    with serving(source) as peer:
        submit(peer, key, "role", person=seller, role="worker")
        job = order(peer, key, seller, "credit", 6, {"kind": "two-squares", "question": "find", "n": 3})
        with pytest.raises(ValueError, match="network budget"):
            work(peer, device, job, replace(CAPS, network_bytes=30), mode="credit", minimum=0)
        tiny = Client(peer.address, clock=now, budget=30)
        with pytest.raises(ValueError, match="network budget"):
            work(tiny, device, job, replace(CAPS, network_bytes=30), mode="credit", minimum=0)
        assert controls.status()["last"] is None
        with pytest.raises(ValueError, match="positive witness"):
            work(peer, device, job, CAPS, mode="credit", minimum=6, sensor=lambda: True)
        assert peer.order(job).phase == "open"
        assert controls.status()["last"]["status"] == "stopped"

        def refuse_current(op, **_):
            assert op == "current"
            return {"current": False}

        with monkeypatch.context() as m:
            original = peer.call
            m.setattr(peer, "call", lambda op, **kw: refuse_current(op) if op == "current" else original(op, **kw))
            m.setattr(execution, "_child", lambda *args: pytest.fail("stale grant spawned a child"))
            with pytest.raises(ValueError, match="no longer current"):
                work(peer, device, job, CAPS, mode="credit", minimum=6, sensor=lambda: True)
        assert peer.order(job).phase == "open"
        assert submit(peer, load_key(device), "account", other=issuer)["credit"] == 0


def test_closed_child_handshake_without_a_work_permit(tmp_path):
    # Keep stderr visible in the isolated startup test. Production suppresses
    # child stderr. EOF must end the child before any arithmetic is authorized.
    kernel = Path(execution.__file__).with_name("_kernel.py").read_text(encoding="utf-8")
    child = subprocess.run(
        [sys.executable, "-I", "-S", "-B", "-c", kernel, str(CAPS.cpu_seconds),
         str(CAPS.memory_bytes), '[0, 1, "equals", 0, null]'],
        close_fds=True, cwd=tmp_path, env={}, input=b"", capture_output=True, timeout=120, check=False,
    )
    assert child.returncode == 0, child.stderr.decode("utf-8", "replace")
    assert child.stdout == b"ready\n"
    assert list(tmp_path.iterdir()) == []
