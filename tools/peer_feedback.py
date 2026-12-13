"""Independently lower the feedback observations of one bounded queue."""
from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

from peer_decisions import domain, lower


def compare_feedback(binary, directory, check, interval):
    here = Path(__file__).resolve()
    root = here.parents[1]
    sys.path.insert(0, str(root))
    from models.peer_market import feedback as f
    from tools import feedback_referee as referee

    files = [here, here.with_name("peer_decisions.py"), here.with_name("check_peer_search.py")]
    for module in (f, referee):
        path = root.joinpath(*module.__name__.split(".")).with_suffix(".py")
        if path.read_bytes() != Path(module.__file__).read_bytes():
            raise ValueError("different feedback dependency")
        files.append(path)
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in files}

    def emit(name, shape, rows, maximum):
        reference, observed = map(list, zip(*rows))
        record = {"sources": hashes, "shape": shape, "reference": reference, "observed": observed}
        (directory / f"{name}.observed.json").write_text(json.dumps(record, sort_keys=True), encoding="utf-8")
        check(binary, directory, name, [interval(0, n-1) for n in shape],
              [interval(0, maximum)], lower(shape, reference, observed, (0, 1)))

    def choices(shape):
        for p, cap, a, b in domain(shape):
            lo, hi = sorted((a, b))
            x, gap = referee.oracle(p, cap, lo, hi)
            y, value = f.minimax(p, cap, lo, hi)
            if not (0 <= y <= cap and 0 <= value <= 20):
                raise ValueError("invalid choice or gap")
            yield x + 5 * gap, y + 5 * value

    def controls(shape):
        for p, cap, raw, age, veto in domain(shape):
            allowed = {min(cap, n) for n in range(max(0, p-2), p+3)}
            expected = 0 if veto or age > 2 else min(allowed, key=lambda n: abs(n - raw))
            state = f.advise("track", f.State(p, -2, 3), f.Reading(raw, age, 0, 0, cap, bool(veto)))
            yield expected, state.level

    choice = (5, 5, 5, 5)
    control = (5, 5, 5, 4, 2)
    emit("feedback-choice", choice, choices(choice), 104)
    emit("feedback-control", control, controls(control), 4)
