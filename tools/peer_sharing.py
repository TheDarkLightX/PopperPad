"""Cross-check the installed policy with independent small subset enumeration."""
from __future__ import annotations

import hashlib
import json
from itertools import combinations
from pathlib import Path

from peer_decisions import domain, lower


def exhaustive(scores, slots, spacing, turn):
    n = len(scores)
    winner = next((i % n for i in range(turn + 1) if spacing * (i + 1) == turn + 1), None)
    anchor = turn % n if winner is None else winner
    cycle = [*range(anchor, n), *range(anchor)]
    options = list(combinations(range(n), min(slots, n)))

    def score(team):
        return sum(scores[i] for i in team), tuple(i in team for i in cycle)

    best = max((x for x in options if winner is None or winner in x), key=score)
    order = tuple(sorted((i for i in cycle if i in best), key=scores.__getitem__, reverse=True))
    return order, winner, max(map(score, options))[0] - score(best)[0]


def encode(result):
    order, winner, loss = result
    # Three base-four digits for the selected sequence, one for rotation, then loss.
    return sum((i + 1) * 4**j for j, i in enumerate(order)) + 64 * (
        (0 if winner is None else winner + 1) + 4 * loss)


def compare_sharing(binary, directory, check, interval):
    from popperpad.core import peershare

    here = Path(__file__).resolve()
    root = here.parents[1]
    deployed = Path(peershare.__file__).read_bytes()
    source = root / "src/popperpad/core/peershare.py"
    if deployed != source.read_bytes():
        raise ValueError("different Peershare scheduler")
    files = [source, here, here.with_name("check_peer_search.py"), here.with_name("peer_decisions.py")]
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
    print("Peershare scheduler sha256", hashes[str(source.relative_to(root))], flush=True)
    # Keep all 2,187 assignments. Share subtrees below the turn and split
    # intervals so each encoded program fits the checker's admission limit.
    shape = (9, 3, 3, 3, 3)
    for spacing in (1, 2, 3):
        expected, observed = [], []
        mutation = None
        for turn, k, a, b, c in domain(shape):
            args = ((a, b, c), k + 1, spacing, turn)
            oracle = exhaustive(*args)
            actual = peershare.schedule(*args)
            if oracle != actual:
                raise ValueError(f"different advice for {args}")
            expected.append(encode(oracle))
            observed.append(encode(actual))
            if actual[2] > 0 and mutation is None:
                # Replace a costly turn with a pure score choice.
                mutation = (encode(actual), encode(exhaustive((a, b, c), k + 1, 10, turn)))
        if mutation is None:
            raise ValueError("missing tradeoff")
        name = f"peershare-{spacing}"
        data = {"sources": hashes, "shape": shape, "interval": spacing, "oracle": expected,
                "observed": observed, "remove_rotation": mutation}
        (directory / f"{name}.observed.json").write_text(json.dumps(data, sort_keys=True), encoding="utf-8")
        check(binary, directory, name, [interval(0, i - 1) for i in shape],
              [interval(0, 767)], lower(shape, expected, observed, mutation))
