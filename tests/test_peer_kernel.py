"""The closed worker must preserve rank coverage, first witnesses and permit boundaries."""
import json
import math
import subprocess
import sys
from importlib import import_module
from pathlib import Path

import pytest

pytest.importorskip("resource")
kernel = import_module("popperpad.peer._kernel")

CHUNK = 1 << 14


def direct(target, start, stop):
    for x in range(start, stop):
        y = math.isqrt(target - x*x)
        if x*x + y*y == target:
            return x, y
    return None


def test_square_filter_preserves_every_small_first_witness_and_miss():
    for target in range(1, 8192):
        stop = math.isqrt(target // 2) + 1
        wheel = kernel.square_wheel(target, stop)
        expected = direct(target, 0, stop)
        assert kernel.square_chunk(0, stop, target, wheel) == expected
        assert kernel.square_step(0, stop, target, None)[0] == expected
    # Each permitted slice has its own first solution.
    wheel = kernel.square_wheel(65, 6)
    assert kernel.square_chunk(0, 6, 65, wheel) == (1, 8)
    assert kernel.square_chunk(2, 6, 65, wheel) == (4, 7)


def test_each_worker_row_is_the_shortest_exact_pattern():
    for table in kernel.SQUARE_FILTERS:
        m = len(table)
        for n, row in enumerate(table):
            possible = {a for a in range(m) for b in range(m) if (a*a + b*b) % m == n}
            bits = "".join("1" if a in possible else "0" for a in range(m))
            assert row * (m // len(row)) == bits
            assert all(bits[:k] * (m // k) != bits for k in range(1, len(row)))


def test_all_lifted_offsets_match_the_composite_modulus_in_order():
    modulus = math.prod(map(len, kernel.SQUARE_FILTERS))
    period = modulus // 2
    squares = {x*x % modulus for x in range(modulus)}
    counts = []
    for target in range(modulus):
        expected = tuple(x for x in range(period) if (target - x*x) % modulus in squares)
        span, offsets = kernel.square_wheel(target, period)
        assert period % span == 0
        assert tuple(base + x for base in range(0, period, span) for x in offsets) == expected
        counts.append(len(expected))
    # Full filters only. Count all positions even if a witness ends a job early.
    assert (modulus, period) == (5040, 2520)
    assert max(counts) == 600
    assert sum(counts) == 96 * modulus


def test_prefix_and_partial_wheels_agree_on_both_sides_of_each_boundary():
    for stop in (127, 128, 129, 130, 359, 360, 361, 839, 840, 841, 2519, 2520, 2521):
        for delta in (0, 1, 3, 7, 11, 27, 90):
            target = 2 * (stop - 1)**2 + delta
            result, _ = kernel.square_step(0, stop, target, None)
            assert result == direct(target, 0, stop)


def test_slices_at_partial_periods_and_maximum_target():
    for target in (2 * CHUNK**2, 2 * CHUNK**2 + 322, 3**18 + 7**12, (1 << 53) - 1,
                   1234567**2 + 90000000**2):
        stop = math.isqrt(target // 2) + 1
        wheel = kernel.square_wheel(target, stop)
        for start in (0, wheel[0] - 1, CHUNK - 2, CHUNK, stop - 1, max(0, stop - CHUNK), 1234500):
            if start < stop:
                end = min(stop, start + CHUNK)
                assert kernel.square_chunk(start, end, target, wheel) == direct(target, start, end)


@pytest.mark.parametrize("op,modulus", [("equals", None), ("mod-equals", 7)])
def test_rank_evaluates_full_interval_even_after_a_hit(op, modulus):
    seen = []

    class Target:
        def __eq__(self, value):
            seen.append(value)
            return value == 0

    first = kernel.rank_chunk(0, 13, op, Target(), modulus, None)
    second = kernel.rank_chunk(13, 37, op, Target(), modulus, first)
    assert first == second == 0
    assert seen == [x % modulus if modulus else x for x in range(37)]


@pytest.mark.skipif(sys.platform not in ("linux", "darwin"), reason="POSIX child")
@pytest.mark.parametrize("extra,permits,expected", [
    (0, 0, []),
    (0, 1, [[CHUNK, False, None]]),
    (0, 2, [[CHUNK, False, None], [CHUNK + 1, True, [CHUNK, CHUNK]]]),
    (322, 2, [[CHUNK, False, None], [CHUNK + 1, True, None]]),
])
def test_real_square_child_obeys_every_permit_even_when_all_residues_fail(
        tmp_path, extra, permits, expected):
    from test_peer_roundtrip import CAPS

    # Repeated division by four forces the only solution of 2*CHUNK².
    # The second target is 3 mod 9 and cannot have a solution.
    target = 2 * CHUNK**2 + extra
    numbers = [0, math.isqrt(target // 2) + 1, "two-squares", target, None]
    child = subprocess.run(
        [sys.executable, "-I", "-S", "-B", "-c", Path(kernel.__file__).read_text(encoding="utf-8"),
         str(CAPS.cpu_seconds), str(CAPS.memory_bytes), json.dumps(numbers)],
        close_fds=True, cwd=tmp_path, env={}, input=b"+" * permits,
        capture_output=True, timeout=120, check=False,
    )
    assert child.returncode == 0, child.stderr.decode("utf-8", "replace")
    ready, *messages = child.stdout.splitlines()
    assert ready == b"ready"
    assert [json.loads(message) for message in messages] == expected
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize("refusal", ["library", "memory", "limit", "isolation", "peak", None])
def test_darwin_budget_and_isolation_precede_readiness(monkeypatch, refusal):
    from types import SimpleNamespace

    calls = []
    space = 128 << 20

    def observe(name):
        calls.append(name)
        if name == refusal:
            raise RuntimeError(name)

    def limit(name, value):
        if name == "RLIMIT_AS":
            assert value == 7 * space
            observe("limit")

    class Init:
        def __call__(self, policy, flags, error):
            assert (policy, flags, error) == (b"(version 1) (deny default)", 0, None)
            observe("isolation")
            return 0

    def library(name):
        assert name == "/usr/lib/libsandbox.dylib"
        observe("library")
        return SimpleNamespace(sandbox_init=Init())

    def budget(value):
        assert value == space
        observe("memory")
        return 7 * space

    def peak(value):
        assert value == space
        observe("peak" if "isolation" in calls else "initial")

    monkeypatch.setattr(kernel, "sys", SimpleNamespace(
        platform="darwin", argv=["child", "5", str(space), '[0, 1, "equals", 0, null]']))
    monkeypatch.setattr(kernel, "os", SimpleNamespace(
        nice=lambda n: observe("nice"), write=lambda fd, data: calls.append(data), read=lambda *_: b""))
    monkeypatch.setattr(kernel, "ctypes", SimpleNamespace(
        CDLL=library, c_char_p=None, c_uint64=None, c_void_p=None))
    monkeypatch.setattr(kernel, "set_limit", limit)
    monkeypatch.setattr(kernel, "mac_address_limit", budget)
    monkeypatch.setattr(kernel, "check_resident", peak)
    expected = ["nice", "initial", "library", "isolation", "memory", "limit", "peak", b"ready\n"]
    if refusal:
        with pytest.raises(RuntimeError, match=refusal):
            kernel.run()
        expected = expected[:expected.index(refusal) + 1]
    else:
        kernel.run()
    assert calls == expected
