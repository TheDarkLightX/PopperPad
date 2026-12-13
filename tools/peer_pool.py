"""Finite replay of task selection and proportional service shares."""
from __future__ import annotations

import hashlib
import json
import sys
from fractions import Fraction
from itertools import product
from pathlib import Path

from peer_decisions import domain, lower


def compare_pool(binary, directory, check, interval):
    here = Path(__file__).resolve()
    root = here.parents[1]
    sys.path.insert(0, str(root))
    from popperpad.core import peer_codec, peer_plan, peer_pool
    from tools import measure_pool, pool_referee

    sources = [here, here.with_name("peer_decisions.py"), here.with_name("check_peer_search.py")]
    for module in (peer_pool, peer_plan, peer_codec, pool_referee, measure_pool):
        base = root if module.__name__.startswith("tools.") else root / "src"
        path = base.joinpath(*module.__name__.split(".")).with_suffix(".py")
        if path.read_bytes() != Path(module.__file__).read_bytes():
            raise ValueError("different pool dependency")
        sources.append(path)
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in sources}

    def emit(name, shape, rows, maximum):
        reference, observed = map(list, zip(*rows))
        record = {"sources": hashes, "shape": shape, "reference": reference, "observed": observed}
        (directory / f"{name}.observed.json").write_text(json.dumps(record, sort_keys=True), encoding="utf-8")
        check(binary, directory, name, [interval(0, n-1) for n in shape],
              [interval(0, maximum)], lower(shape, reference, observed, (0, 1)))

    def assignments(shape):
        options = list(product((1, 2), repeat=2))
        for a, b, i, j, k, limit in domain(shape):
            caps = (a + 1, b + 1)
            jobs = (options[i], options[j], options[k])
            devices, needs = measure_pool.inputs(caps, jobs)
            score, count = pool_referee.attainable(caps, jobs)[limit]
            full = peer_pool.allocate(devices, needs)
            chosen = peer_pool.verify(devices, needs, full, limit)
            yield 3 * score + count, 3 * chosen.points + len(chosen.assignments)

    def shares(shape):
        keys = tuple(f"{i:064x}" for i in range(3))
        for own, b, c, budget in domain(shape):
            total = own + b + c
            amounts = [int(Fraction(budget * x, total)) if total else 0 for x in (b, c)]
            inputs = tuple((k, x) for k, x in zip(keys, (own, b, c)) if x)
            observed = peer_pool.apportion(keys[0], budget, inputs)
            awards = dict(observed.awards)
            if keys[0] in awards or sum(awards.values()) + observed.retained != budget:
                raise ValueError("supply drift")
            yield 5 * amounts[0] + amounts[1], 5 * awards.get(keys[1], 0) + awards.get(keys[2], 0)

    a = (2, 2, 4, 4, 4, 3)
    b = (3, 3, 3, 5)
    emit("pool-choice", a, assignments(a), 14)
    emit("pool-share", b, shares(b), 24)
    counts = json.dumps(measure_pool.measure(), sort_keys=True)
    (directory / "pool-exhaustive.json").write_text(counts + "\n", encoding="utf-8")
    print("Pool allocation panel", counts, flush=True)
