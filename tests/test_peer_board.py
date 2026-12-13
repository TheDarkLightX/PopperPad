"""Pool workflows use temporary keys, disposable files and no peer service."""
from __future__ import annotations

import json
import os
import shutil
import socket
import sqlite3
import sys
from pathlib import Path

import pytest

from popperpad.cli import main
from popperpad.core import peer_board as rules
from popperpad.core.codec import canonical_json_bytes as encode
from popperpad.core.peer_codec import decode
from popperpad.peer import cli, identity, pool_auto, share_worker
from popperpad.peer.pool_files import Board, location
from popperpad.peer.pool_store import opened

pytestmark = pytest.mark.skipif(sys.platform not in ("linux", "darwin"), reason="POSIX sharing")
LIMITS = ["--steps", "100", "--cpu-seconds", "5", "--memory-mib",
          os.environ.get("POPPERPAD_TEST_WORKER_MIB", "512"), "--wall-seconds", "1800"]


def forbidden(*args, **kwargs):
    pytest.fail("no such authority in this workflow")


@pytest.fixture
def send(tmp_path, capsys, monkeypatch):
    monkeypatch.chdir(tmp_path)
    for name in ("initialize", "load_key", "service_key", "Client", "Endpoint", "work", "Requests"):
        monkeypatch.setattr(cli, name, forbidden)
    monkeypatch.setattr(socket, "socket", forbidden)

    def run(owner, *args, fail=False):
        status = main(["peershare", "--home", str(tmp_path / owner), *map(str, args)])
        data = capsys.readouterr()
        assert not Path("popperpad_data").exists()
        if fail:
            assert status == 1 and not data.out, data
            return json.loads(data.err)["error"]
        assert status == 0 and not data.err, data
        return json.loads(data.out)
    return run


def make_pool(send):
    first = send("reader", "ask", "square", "--squares", 65)["request"]
    second = send("reader", "ask", "rank", "--equals", 3, "--stop", 4)["request"]
    pid = send("reader", "pool", "create", "public", "--need", 4, "square",
               "--need", 6, "rank")["pool"]
    page = ("public", pid)
    a = send("a", "pool", "join", *page, "--steps", 6, "--pledge", 10)
    b = send("b", "pool", "join", *page, "--steps", 4)
    return first, second, page, a["peer"], b["peer"]


def earned(send):
    first, second, page, a, b = make_pool(send)
    report = send("b", "pool", "answer", *page, "--rank", 3)
    assert report["request"] == second and report["verified_points"] == 6
    complete = send("a", "pool", "answer", *page, "--pair", 1, 8, "--issue-complete")
    assert complete["request"] == first and complete["verified_points"] == 10
    assert complete["pending"] == 0 and complete["provisional"][a]["awards"] == [[b, 6]]
    assert complete["issued"]["retained"] == 4 and not complete["ran"]
    return page, a, b, complete


def test_automatic_tally_charge_and_recover_missing_output(send, monkeypatch):
    monkeypatch.setattr(share_worker, "solve", forbidden)
    page, a, b, complete = earned(send)
    view = complete["view"]
    grant = complete["issued"]["ref"]
    proof = send("reader", "pool", "verify", *page, a, "--grant", grant)
    assert proof["awards"] == [[b, 6]]
    assert not Path("reader").exists()
    answer = send("reader", "pool", "result", *page, complete["request"], "--against", "square", "--out", "out")
    assert answer["verified"] and send("reader", "check", "out", "--against", "square")["verified"]
    assert send("reader", "pool", "result", *page, complete["request"], "--against", "rank", fail=True)
    assert send("a", "pool", "issue", *page, "--tally", complete["tally"])["replayed"]
    board = Board.read(Path("public"), page[1])
    path = board.result_path(view, a)
    saved = path.read_bytes()
    path.unlink()
    assert send("reader", "pool", "verify", *page, a, fail=True)
    assert send("a", "pool", "answer", *page, "--pair", 1, 8)["replayed"]
    assert path.read_bytes() == saved
    board.grant_path(a).unlink()
    assert send("a", "pool", "issue", *page, "--tally", complete["tally"])["ref"] == grant
    send("reader", "ask", "help", "--equals", 2, "--stop", 4)
    assert send("b", "pool", "redeem", *page, a, grant, "help", "--max-charge", 3, fail=True)
    assert send("a", "pool", "redeem", *page, a, grant, "help", "--max-charge", 4, fail=True)
    order = send("b", "pool", "redeem", *page, a, grant, "help", "--max-charge", 4)
    ticket = order["ticket"]
    assert send("b", "pool", "redeem", *page, a, grant, "help", "--max-charge", 4) == order
    assert send("a", "pool", "return", *page, ticket, "--rank", 3, fail=True)
    assert send("b", "pool", "return", *page, ticket, "--rank", 2, fail=True)
    assert not board.delivery_path(ticket).exists()
    paid = send("a", "pool", "return", *page, ticket, "--rank", 2)
    assert paid["remaining_at_delivery"] == 2 and not paid["replayed"]
    saved = board.delivery_path(ticket).read_bytes()
    board.delivery_path(ticket).unlink()
    again = send("a", "pool", "return", *page, ticket, "--rank", 2)
    assert again["replayed"] and board.delivery_path(ticket).read_bytes() == saved
    assert send("b", "pool", "receipt", *page, a, grant, ticket, "--against", "rank", fail=True)
    checked = send("b", "pool", "receipt", *page, a, grant, ticket, "--against", "help")
    assert checked["verified"] and checked["output"] == {"witness": 2} and checked["holder"] == b
    more = send("b", "pool", "redeem", *page, a, grant, "rank", "--max-charge", 4)
    assert "insufficient" in send("a", "pool", "return", *page, more["ticket"], "--rank", 3, fail=True)


def test_independent_views_partial_issue_and_refusals(send, monkeypatch):
    monkeypatch.setattr(share_worker, "solve", forbidden)
    first, _, page, a, b = make_pool(send)
    before = send("reader", "pool", "status", *page)
    assert before["verified"] == 0 and before["pending"] == 2
    assert not Path("reader").exists()
    assert send("a", "pool", "issue", *page, "--tally", before["tally"], fail=True)
    assert send("b", "pool", "join", *page, "--steps", 4, "--pledge", 20, fail=True)
    partial = send("b", "pool", "answer", *page, "--rank", 3, "--view", before["view"])
    assert send("a", "pool", "issue", *page, "--tally", before["tally"], fail=True)
    issued = send("a", "pool", "issue", *page, "--tally", partial["tally"])
    assert issued["awards"] == [[b, 10]]
    later = send("a", "pool", "answer", *page, "--pair", 4, 7)
    assert send("a", "pool", "issue", *page, "--tally", later["tally"], fail=True)
    assert send("reader", "pool", "verify", *page, a)["awards"] == [[b, 10]]
    send("c", "pool", "join", *page, "--steps", 6)
    now = send("reader", "pool", "status", *page)
    assert now["view"] != partial["view"] and now["verified"] == 0
    assert send("reader", "pool", "status", *page, "--view", partial["view"])["verified"] == 2
    assert send("b", "pool", "answer", *page, "--view", now["view"], "--rank", 3, fail=True)
    assert send("reader", "pool", "status", "public", first, fail=True)
    board = Board.read(Path("public"), page[1])
    path = board.result_path(partial["view"], b)
    raw = path.read_bytes()
    original = board.observe(partial["view"])
    with pytest.raises(ValueError):
        rules.tally(board.page, original, (raw, raw))
    with pytest.raises(ValueError):
        rules.tally(board.page, board.observe(), (raw,))
    changed = decode(raw)
    changed["parts"]["answer"]["output"]["witness"] = 1
    path.write_bytes(encode(changed))
    assert send("reader", "pool", "verify", *page, a, fail=True)
    assert send("reader", "pool", "status", *page, "--view", partial["view"], fail=True)
    path.unlink()
    path.symlink_to(Path("rank").resolve())
    assert send("reader", "pool", "verify", *page, a, fail=True)


def test_public_only_and_no_unintended_worker(send, tmp_path, monkeypatch):
    monkeypatch.setattr(share_worker, "solve", forbidden)
    for path in ("q", "other"):
        send("reader", "ask", path, "--squares", 65)
    assert send("reader", "pool", "create", "bad", "--need", 1, "q", "--need", 1, "other", fail=True)
    assert not Path("bad").exists()
    assert send("reader", "pool", "create", "reader/public", "--need", 1, "q", fail=True)
    with pytest.raises(ValueError):
        location(tmp_path / "public" / "private", tmp_path / "public")
    pid = send("reader", "pool", "create", "public", "--need", 1, "q")["pool"]
    page = ("public", pid)
    assert not send("reader", "pool", "status", *page)["offers"]
    assert send("guest", "pool", "assist", *page, *LIMITS, fail=True)
    assert not list(Path("public").glob("offer-*"))
    send("a", "pool", "join", *page, "--steps", 6)
    assert send("a", "pool", "assist", *page, *LIMITS, fail=True)
    send("a", "worker", "enable")
    assert send("a", "pool", "assist", *page, *LIMITS, "--min-offers", 2)["reason"] == "waiting for offers"
    assert send("a", "pool", "assist", *page, *LIMITS, "--steps", 5, fail=True)
    send("a", "worker", "pause")
    assert send("a", "pool", "assist", *page, *LIMITS, fail=True)
    with opened(tmp_path / "a"):
        assert send("a", "pool", "answer", *page, "--pair", 4, 7, fail=True)
    assert not Path("a/key.pem").exists()
    assert not Path("public/pool-key.pem").exists()
    Path("a/pool/service.sqlite").unlink()
    assert send("a", "pool", "answer", *page, "--pair", 4, 7, fail=True)
    assert not Path("a/pool/service.sqlite").exists()


def test_copies_agree_offline_and_restart_after_sensor_hold(send, tmp_path, monkeypatch):
    first, _, page, a, _ = make_pool(send)
    shutil.copytree("public", "copy")
    common = send("reader", "pool", "status", *page)
    assert common == send("reader", "pool", "status", "copy", page[1])
    send("a", "worker", "enable")
    monkeypatch.setattr(share_worker, "clear", lambda: False)
    monkeypatch.setattr(share_worker, "execute", forbidden)
    assert "held" in send("a", "pool", "assist", *page, *LIMITS, fail=True)
    assert "--retry" in send("a", "pool", "assist", *page, *LIMITS, fail=True)
    assert "held" in send("a", "pool", "assist", *page, *LIMITS, "--retry", fail=True)
    with opened(tmp_path / "a") as store:
        assert store.get("grant", page[1]) is None
    assert not list(Path("public").glob("result-*"))
    posted = send("a", "pool", "answer", *page, "--pair", 1, 8)
    assert posted["request"] == first and posted["verified"] == 1 and not posted["ran"]
    remote = Board.read(Path("copy"), page[1])
    entry = remote.result_path(posted["view"], a)
    shutil.copyfile(Path("public") / entry.name, entry)
    assert send("reader", "pool", "status", "copy", page[1])["verified_points"] == 4


def test_real_bounded_assist_and_paid_service(send, monkeypatch):
    monkeypatch.setattr(share_worker, "clear", lambda: True)
    _, _, page, a, b = make_pool(send)
    send("b", "worker", "enable")
    report = send("b", "pool", "assist", *page, *LIMITS)
    assert report["ran"] and report["verified_points"] == 6
    assert not send("b", "pool", "assist", *page, *LIMITS)["ran"]
    issued = send("a", "pool", "answer", *page, "--pair", 1, 8, "--issue-complete")["issued"]
    ticket = send("b", "pool", "redeem", *page, a, issued["ref"], "rank", "--max-charge", 4)["ticket"]
    send("a", "worker", "enable")
    delivered = send("a", "pool", "serve", *page, ticket, *LIMITS)
    assert delivered["ran"] and delivered["holder"] == b
    check = send("reader", "pool", "receipt", *page, a, issued["ref"], ticket, "--against", "rank")
    assert check["verified"] and check["remaining_at_delivery"] == 2


def test_automatic_commit_requires_every_requested_job(send):
    for i in range(3):
        send("reader", "ask", f"q{i}", "--equals", i, "--stop", i + 1)
    pid = send("reader", "pool", "create", "public", "--need", 3, "q0", "--need", 2, "q1",
               "--need", 1, "q2", "--slots", 2)["pool"]
    page = ("public", pid)
    who = send("a", "pool", "join", *page, "--steps", 2, "--pledge", 10)["peer"]
    send("b", "pool", "join", *page, "--steps", 1)
    send("b", "pool", "answer", *page, "--rank", 0)
    done = send("a", "pool", "answer", *page, "--rank", 1, "--issue-complete")
    assert done["pending"] == 0 and done["unassigned"] == 1 and "issued" not in done
    assert done["provisional"][who]["awards"]
    assert not Board.read(Path("public"), pid).grant_path(who).exists()


def test_automatic_request_and_offline_collection(send, tmp_path, monkeypatch):
    page, a, b, complete = earned(send)
    grant = complete["issued"]["ref"]
    board = Board.read(Path("public"), page[1])
    send("reader", "ask", "q", "--equals", 2, "--stop", 4)
    assert send("b", "pool", "request", *page, "q", "--max-charge", 3, fail=True)
    assert send("b", "pool", "request", *page, "q", "--provider", b, "--max-charge", 4, fail=True)
    assert not list(Path("public").glob("redeem-*"))
    with monkeypatch.context() as m:
        m.setattr(pool_auto, "publish", lambda *_: (_ for _ in ()).throw(OSError("interrupted")))
        assert send("b", "pool", "request", *page, "q", "--max-charge", 4, fail=True)
    automatic = send("b", "pool", "request", *page, "q", "--max-charge", 4)
    assert automatic["provider"] == a and automatic["grant"] == grant and automatic["replayed"]
    assert send("b", "pool", "request", *page, "q", "--max-charge", 1, fail=True)
    ticket = automatic["ticket"]
    retained = board.ticket_path(ticket).read_bytes()
    manual = send("b", "pool", "redeem", *page, a, grant, "q", "--max-charge", 4)
    assert manual["ticket"] == ticket and board.ticket_path(ticket).read_bytes() == retained
    assert send("b", "pool", "collect", *page, "q", fail=True)
    with opened(tmp_path / "a") as store:
        award = board.grant(a)
        order = rules.ticket(retained, award, board.page.runtime)
        store.db.execute("""CREATE TEMP TRIGGER interrupt BEFORE INSERT ON records
                         WHEN new.kind='delivery' BEGIN SELECT raise(ABORT,'power loss'); END""")
        data = decode(retained)
        from popperpad.peer import peershare

        answer = peershare.answer(encode(data["question"]), order.request, 2).parts()
        with pytest.raises(sqlite3.IntegrityError):
            store.deliver(award, order, answer)
        assert store.spent(order) == 0 and store.get("delivery", ticket) is None
    paid = send("a", "pool", "return", *page, ticket, "--rank", 2)
    assert paid["remaining_at_delivery"] == 2
    delivery = board.delivery_path(ticket)
    previous = delivery.read_bytes()
    delivery.unlink()
    monkeypatch.setattr(share_worker, "solve", forbidden)
    assert send("a", "pool", "next", *page, *LIMITS)["replayed"]
    assert delivery.read_bytes() == previous
    assert send("a", "pool", "next", *page, *LIMITS)["reason"] == "no eligible service"
    # The original holder needs neither a signing key nor a public ticket to read its receipt.
    board.ticket_path(ticket).unlink()
    monkeypatch.setattr(identity, "sign", forbidden)
    monkeypatch.setattr(pool_auto, "opened", forbidden)
    result = send("b", "pool", "collect", *page, "q", "--out", "got")
    assert result["verified"] and result["remaining_at_delivery"] == 2
    assert send("reader", "check", "got", "--against", "q")["verified"]
    assert send("b", "pool", "collect", *page, "rank", fail=True)


def test_multiple_pledges_require_a_local_choice_even_when_one_grant_is_missing(send):
    _, _, page, a, _ = make_pool(send)
    # A third offer cannot do the four or six step jobs, but may pledge service.
    c = send("c", "pool", "join", *page, "--steps", 1, "--pledge", 20)["peer"]
    send("b", "pool", "answer", *page, "--rank", 3)
    send("a", "pool", "answer", *page, "--pair", 4, 7, "--issue-complete")
    send("reader", "ask", "new", "--equals", 0, "--stop", 1)
    assert "--provider" in send("b", "pool", "request", *page, "new", "--max-charge", 1, fail=True)
    assert not list(Path("public").glob("redeem-*"))
    ok = send("b", "pool", "request", *page, "new", "--provider", a, "--max-charge", 1)
    assert ok["provider"] == a and not ok["replayed"]
    assert send("b", "pool", "request", *page, "new", "--provider", c, "--max-charge", 1, fail=True)


def test_real_next_one_smallest_affordable_ticket(send, monkeypatch):
    monkeypatch.setattr(share_worker, "clear", lambda: True)
    page, _, _, _ = earned(send)
    for n in (5, 2, 3):
        send("reader", "ask", f"q{n}", "--equals", 1, "--stop", n)
        send("b", "pool", "request", *page, f"q{n}", "--max-charge", n)
    assert send("a", "pool", "next", *page, *LIMITS, fail=True)
    send("a", "worker", "enable")
    first = send("a", "pool", "next", *page, *LIMITS)
    assert first["ran"] and first["price"] == 2
    assert send("b", "pool", "collect", *page, "q2")["remaining_at_delivery"] == 4
    assert send("b", "pool", "collect", *page, "q5", fail=True)
    second = send("a", "pool", "next", *page, *LIMITS)
    assert second["ran"] and second["price"] == 3
    assert not send("a", "pool", "next", *page, *LIMITS)["ran"]
    assert send("b", "pool", "collect", *page, "q3")["remaining_at_delivery"] == 1
