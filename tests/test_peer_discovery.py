"""Only fresh, signed, explicitly enabled introductions enter the lookup budget."""
import sqlite3
import time
from contextlib import closing
from dataclasses import replace

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.core.codec import canonical_json_bytes
from popperpad.core.peer_codec import MAX_FRAME
from popperpad.peer.client import Client, discover
from popperpad.peer.discovery import ANNOUNCEMENT, MAX_ROUTES, Directory, inspect
from popperpad.peer.identity import sign
from popperpad.peer.transport import Address, receive
from popperpad.science import principal
from popperpad.worker_service import MeteredExchange


def record(key, entry, *, seq=1, topic="math", host="127.0.0.1", port=9):
    address = Address(principal(key), host, port)
    return sign(key, ANNOUNCEMENT, {"domain": ANNOUNCEMENT, "entry": entry, "holder": address.key,
                                    "link": str(address), "topic": topic, "seq": seq, "issued": 10, "expires": 110})


def test_persistent_high_water_and_quarantine_only_the_conflicting_holder(tmp_path):
    a, b, c = (Ed25519PrivateKey.generate() for _ in range(3))
    entry = principal(a)
    permits = (("math", principal(b)), ("math", principal(c)))
    book = Directory(tmp_path, entry, permits)
    first, other = record(b, entry), record(c, entry)
    for item in (first, first, other):
        book.publish(item, 15)
    assert len(book.find("math", 15)) == 2
    with pytest.raises(ValueError, match="conflicting"):
        book.publish(record(b, entry, port=10), 15)
    cold = Directory(tmp_path, entry, permits)
    assert cold.find("math", 15) == [other]
    with pytest.raises(ValueError, match="conflicting"):
        cold.publish(first, 15)
    newer = record(b, entry, seq=2)
    cold.publish(newer, 15)
    with pytest.raises(ValueError, match="superseded"):
        cold.publish(first, 15)
    assert len(cold.find("math", 109)) == 2
    assert cold.find("math", 110) == cold.find("math", 9) == []
    assert Directory(tmp_path, entry, ()).find("math", 21) == []
    with closing(sqlite3.connect(cold.path)) as db, db:
        db.execute("UPDATE routes SET announcement=? WHERE holder=?", (canonical_json_bytes(first), principal(b)))
    assert cold.find("math", 15) == [other]
    with pytest.raises(ValueError, match="authorized"):
        cold.publish(record(b, entry, topic="different"), 15)
    with pytest.raises(ValueError):
        inspect(first, principal(c), "math", 15)
    with pytest.raises(ValueError):
        inspect({**first, "seq": 3}, entry, "math", 15)
    with pytest.raises(ValueError):
        Directory(tmp_path, entry, tuple((f"t{i}", entry) for i in range(MAX_ROUTES + 1)))


def test_discovery_does_not_forward_outside_local_network_or_follow_a_second_hop(monkeypatch):
    keys = [Ed25519PrivateKey.generate() for _ in range(4)]
    key = principal(keys[0])
    peer = Client(Address(key, "127.0.0.1", 1), clock=lambda: 20)
    routes = [record(keys[1], key, host="192.0.2.5"), record(keys[2], key),
              record(keys[3], key, host="127.0.0.2"), record(keys[2], key)]
    monkeypatch.setattr(peer, "lookup", lambda _: ((), routes))
    visits = []

    def follow(address, name, slots):
        visits.append((address.host, name, slots))
        return ()

    monkeypatch.setattr(peer, "follow", follow)
    assert discover(peer, "math").missed == 3
    assert visits == [("127.0.0.1", "math", 3)]
    visits.clear()
    assert discover(peer, "math", network="127.0.0.0/24").missed == 2
    assert [host for host, _, _ in visits] == ["127.0.0.1", "127.0.0.2"]


def test_application_byte_budget_is_shared_across_introductions():
    calls = []

    def wire(peer, request, *, receive_at_most):
        calls.append((peer, receive_at_most))
        if peer == "unreachable":
            raise TimeoutError
        return b"{}\n"

    exchange = MeteredExchange(200, wire)
    assert exchange("entry", {}) == {}
    with pytest.raises(TimeoutError):
        exchange.bounded_call("unreachable", {}, maximum=70, wire=wire)
    assert exchange.remaining == 124
    assert exchange.bounded_call("other", {}, maximum=100, wire=wire) == {}
    assert exchange.remaining == 118
    with pytest.raises(ValueError, match="network budget"):
        exchange.bounded_call("over", {}, maximum=3, wire=wire)
    assert exchange.remaining == 118
    assert calls == [("entry", 197), ("unreachable", 67), ("other", 97)]


@pytest.mark.parametrize("length", [0, 101, MAX_FRAME + 1])
def test_receive_checks_header_against_budget_before_payload(length):
    class Wire:
        remaining = length.to_bytes(4, "big")

        def settimeout(self, timeout):
            assert 0 < timeout <= 1000

        def recv(self, size):
            assert self.remaining, "payload read before validating the advertised length"
            chunk, self.remaining = self.remaining[:1], self.remaining[1:]
            return chunk

    with pytest.raises(ValueError, match="frame size"):
        receive(Wire(), 100, time.monotonic() + 1000)


def test_ip_links_are_exact_and_numeric():
    v6 = Address("11" * 32, "::1", 65535)
    assert Address.parse(str(v6)) == v6
    for bad in ("localhost", "0.0.0.0", "224.0.1.1", "127.1", "127.0.0.1/path", "::ffff:127.0.0.1"):
        with pytest.raises(ValueError):
            replace(v6, host=bad)
    for bad in (str(v6) + "/", str(v6).replace("65535", "00"), str(v6).replace("::1", "0::1")):
        with pytest.raises(ValueError):
            Address.parse(bad)
