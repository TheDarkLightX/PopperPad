"""Exercise the enforcement and spend boundaries without starting a service."""
from threading import Event

import pytest
from popperpad.core.codec import sha256_bytes

# Adjacent values distinguish the owner cap from its first refused request.
CAP, ABOVE = range(1, 3)


def test_pauses_backs_off_and_stops_at_owner_envelope():
    from popperpad.worker_service import Budget, Signals, WorkerService

    class Sensors:
        signals = Signals(False, False, False)

        def read(self):
            return self.signals

    class Host:
        events = []

        def start(self, work, budget, *, idle):
            self.events.append(("start", work, budget, idle))
            return self

        def set_paused(self, paused):
            self.events.append(("pause", paused))

        def stop(self):
            self.events.append(("stop",))

    sensors, host = Sensors(), Host()
    limits = Budget(CAP, CAP, CAP, CAP)
    controller = WorkerService(limits, sensors, host)
    for amount in (Budget(ABOVE, CAP, CAP, CAP), Budget(CAP, ABOVE, CAP, CAP),
                   Budget(CAP, CAP, ABOVE, CAP), Budget(CAP, CAP, CAP, ABOVE)):
        with pytest.raises(ValueError, match="cap"):
            controller.offer("too-large", amount)
    assert not host.events
    sensors.signals = Signals(True, False, False)
    assert not controller.offer("foreground", limits)
    sensors.signals = Signals(False, True, False)
    assert not controller.offer("battery", limits)
    sensors.signals = Signals(False, False, True)
    assert not controller.offer("heat", limits)
    sensors.signals = Signals(False, False, False)
    assert controller.offer("allowed", limits)
    assert host.events == [("start", "allowed", limits, True)]
    for blocked in (Signals(True, False, False), Signals(False, True, False),
                    Signals(False, False, True), Signals(None, False, False)):
        sensors.signals = blocked
        controller.poll()
        assert host.events[-1] == ("pause", True)
        sensors.signals = Signals(False, False, False)
        controller.poll()
        assert host.events[-1] == ("pause", False)
    controller.stop()
    controller.stop()
    assert host.events.count(("stop",)) == 1
    assert not controller.offer("after-stop", limits)


def test_worker_loop_stops_when_collection_fails():
    from popperpad.worker_service import Budget, Signals, WorkerService, WorkOffer

    class IdleHost:
        stopped = False

        def read(self):
            return Signals(False, False, False)

        def start(self, work, budget, *, idle):
            assert idle
            return self

        def stop(self):
            self.stopped = True

    class PollSignal(Event):
        def wait(self, timeout=None):
            # Advance to the next poll without sleeping in this fixture.
            return self.is_set()

    def collect(active):
        assert active is host
        raise OSError("collection interrupted")

    host = IdleHost()
    budget = Budget(CAP, CAP, CAP, CAP)
    controller = WorkerService(budget, host, host)
    with pytest.raises(OSError, match="collection interrupted"):
        controller.run(lambda: WorkOffer("rank recovery", budget), collect, PollSignal(), CAP)
    assert host.stopped, "worker loop did not stop the active child"
    assert not controller.offer("after-stop", budget)


def test_capacity_reconciles_after_lost_response(tmp_path):
    from popperpad.capacity import CapacityBroker, CapacityLine, CapacityRequest, Provisioned

    class Provider:
        accepted = {}
        calls = []
        lookups = []

        def lookup(self, identity):
            self.lookups.append(identity)
            return self.accepted.get(identity)

        def provision(self, identity, request):
            self.calls.append(identity)
            self.accepted[identity] = Provisioned("allocation", request.ceiling)
            raise TimeoutError("provider response lost")

    request = CapacityRequest("team", sha256_bytes(b"approved-image"), "funded-slot", CAP)
    budget = CapacityLine("team", sha256_bytes(b"approved-image"), CAP, CAP)
    path = tmp_path / "billing.sqlite"
    broker, provider = CapacityBroker(path, (budget,)), Provider()
    with pytest.raises(PermissionError, match="scope|image"):
        broker.reconcile(CapacityRequest("private", request.image, request.reservation, CAP), provider)
    with pytest.raises(PermissionError, match="scope|image"):
        broker.reconcile(CapacityRequest(request.scope, sha256_bytes(b"unapproved-image"), request.reservation, CAP), provider)
    with pytest.raises(ValueError, match="budget"):
        broker.reconcile(CapacityRequest(request.scope, request.image, request.reservation, ABOVE), provider)
    assert not provider.calls
    with pytest.raises(TimeoutError, match="response lost"):
        broker.reconcile(request, provider)
    restored = CapacityBroker(path, (budget,))
    receipt = restored.reconcile(request, provider)
    assert receipt == Provisioned("allocation", CAP)
    assert provider.lookups == [provider.calls[0]] * ABOVE
    assert restored.reconcile(request, provider) == receipt
    assert len(provider.calls) == CAP
    # The second request costs nothing. Only the reservation count can refuse it.
    with pytest.raises(ValueError, match="capacity"):
        restored.reconcile(CapacityRequest(request.scope, request.image, "unreserved", 0), provider)
    with pytest.raises(ValueError, match="different terms"):
        restored.reconcile(CapacityRequest(request.scope, request.image, request.reservation, ABOVE), provider)
    assert restored.billing() == (receipt,)


def test_platform_signals_and_transport_budget_follow_owner_caps(tmp_path):
    from popperpad.core.codec import canonical_json_bytes
    from popperpad.worker_service import LinuxSensors, MeteredExchange, Signals

    online, heat = tmp_path / "online", tmp_path / "temperature"
    owner_heat = ABOVE
    online.write_text("1\n")
    heat.write_text(f"{owner_heat - 1}\n")
    sensors = LinuxSensors(online, heat, owner_heat, lambda: False)
    assert sensors.read() == Signals(False, False, False)
    online.write_text("0\n")
    assert sensors.read() == Signals(False, True, False)
    heat.write_text(f"{owner_heat}\n")
    assert sensors.read() == Signals(False, True, True)
    online.write_text("unknown")
    assert not sensors.read().idle

    request, reply = {"signed": "request"}, {"signed": "reply"}
    request_bytes, reply_bytes = map(canonical_json_bytes, (request, reply))
    calls = []

    def wire(peer, payload, *, receive_at_most):
        calls.append((peer, payload, receive_at_most))
        return reply_bytes

    cap = len(request_bytes) + len(reply_bytes)
    exchange = MeteredExchange(cap, wire)
    assert exchange("pinned-peer", request) == reply
    assert calls == [("pinned-peer", request_bytes, len(reply_bytes))]
    with pytest.raises(ValueError, match="network"):
        exchange("pinned-peer", request)
    assert len(calls) == CAP
