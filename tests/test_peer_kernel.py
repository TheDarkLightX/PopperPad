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
        wheel = kernel.square_wheel(target, stop, kernel.SQUARE_MODULI)
        assert kernel.square_chunk(0, stop, target, wheel) == direct(target, 0, stop)
    # Each permitted slice has its own first solution.
    wheel = kernel.square_wheel(65, 6, kernel.SQUARE_MODULI)
    assert kernel.square_chunk(0, 6, 65, wheel) == (1, 8)
    assert kernel.square_chunk(2, 6, 65, wheel) == (4, 7)


def test_each_lift_matches_one_composite_residue_table_in_order():
    for length in range(1, len(kernel.SQUARE_MODULI) + 1):
        factors = kernel.SQUARE_MODULI[:length]
        modulus = math.prod(factors)
        period = modulus // 2
        squares = {x*x % modulus for x in range(modulus)}
        for i in range(min(128, modulus)):
            target = (i * 1000003) % modulus
            expected = tuple(x for x in range(period) if (target - x*x) % modulus in squares)
            actual, offsets = kernel.square_wheel(target, period, factors)
            assert offsets == expected
            if offsets:
                assert actual == period


def test_slices_at_partial_periods_and_maximum_target():
    for target in (2 * CHUNK**2, 2 * CHUNK**2 + 322, 3**18 + 7**12, (1 << 53) - 1,
                   1234567**2 + 90000000**2):
        stop = math.isqrt(target // 2) + 1
        wheel = kernel.square_wheel(target, stop, kernel.SQUARE_MODULI)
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
