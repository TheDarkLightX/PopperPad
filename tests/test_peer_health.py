"""Synthetic sensor samples never opt in a host or start work."""
from argparse import Namespace
from dataclasses import replace

import pytest

from popperpad.core.peer_control import Readings
from popperpad.peer import cli, health, worker


def test_pressure_must_be_explicit_and_finite():
    info = "MemAvailable:    2097152 kB\n"
    assert health._linux_memory(info, "some avg10=0.05 \nfull avg10=0.10 avg60=0.02") == (2 << 30, 10)
    for psi in ["some avg10=0.00 ", "full avg10=nan ", "full avg10=-0.01 ", "full avg10=0.100 "]:
        with pytest.raises(ValueError):
            health._linux_memory(info, psi)


def test_all_chips_and_memory_and_power_must_be_clear():
    sample = Readings("linux", 2 << 30, True, (5000, 53000), (80000,), 10)
    assert sample.holds() == ()
    for key, value in [
        ("cores", ()), ("cores", (53001, 5000)), ("cores", (4999,)),
        ("auxiliary", (80001,)), ("full_pressure", 11), ("full_pressure", None),
        ("memory_bytes", (2 << 30) - 1), ("plugged", False), ("platform", "other"),
    ]:
        assert replace(sample, **{key: value}).holds()


def test_mac_samples_require_nominal_thermal_state_and_power():
    raw = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:  65536.\nPages inactive: 65536.\n"
    sample = Readings("darwin", health._mac_memory(raw), True, thermal_state=0)
    assert not sample.holds()
    assert replace(sample, thermal_state=1).holds() == ("thermal_state",)
    assert replace(sample, thermal_state=None).holds()
    assert replace(sample, plugged=False).holds()
    assert replace(sample, memory_bytes=health._mac_memory(raw.replace("16384", "4096"))).holds()


def test_doctor_has_no_identity_or_launch_authority(tmp_path, monkeypatch):
    def unknown():
        raise OSError()

    monkeypatch.setattr(health.sys, "platform", "linux")
    monkeypatch.setattr(health, "_linux", unknown)
    home = tmp_path / "absent"
    result = cli.execute(Namespace(action="doctor", home=home))
    assert result["holds"] == ["sensor_unavailable"] and not result["clear"]
    assert not home.exists() and not health.clear()


def test_selection_wait_never_picks_after_deadline_or_owner_stop(monkeypatch):
    class Clock:
        now = 0
        state = "enabled"

        def monotonic(self):
            return self.now

        def sleep(self, duration):
            self.now += duration

        def read(self):
            return self.state, 1

        def match(self, _selector):
            self.now += 3
            return object()

    clock = Clock()
    monkeypatch.setattr(worker, "time", clock)
    with pytest.raises(ValueError, match="no eligible"):
        worker._pick(clock, clock, 1, None, 2)
    clock.state = "disabled"
    with pytest.raises(ValueError, match="no longer enabled"):
        worker._pick(clock, clock, 1, None, 0)
    assert clock.now == 3


def test_host_diagnostic_returns_a_decision_without_enabling_work(tmp_path):
    home = tmp_path / "unused"
    report = cli.execute(Namespace(action="doctor", home=home))
    assert report["clear"] == (not report["holds"])
    assert report["runtime"].startswith("sha256:")
    assert not home.exists()
