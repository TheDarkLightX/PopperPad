"""Check refusal, replay and commit under trusted local observations."""
from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

from peer_decisions import domain, lower


def compare_grant(binary, directory, check, interval):
    here = Path(__file__).resolve()
    root = here.parents[1]
    sys.path.insert(0, str(root))
    from popperpad.core import peer_board
    from tools import grant_referee

    sources = [here, here.with_name("peer_decisions.py"), here.with_name("check_peer_search.py")]
    for module in (peer_board, grant_referee):
        base = root if module.__name__.startswith("tools.") else root / "src"
        path = base.joinpath(*module.__name__.split(".")).with_suffix(".py")
        if path.read_bytes() != Path(module.__file__).read_bytes():
            raise ValueError("different grant dependency")
        sources.append(path)
    hashes = {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest() for p in sources}
    shape = (5, 5, 5, 2, 2, 2)
    before, after = [], []
    for credit, used, cost, owner, old, replay in domain(shape):
        code, spent = grant_referee.balance(credit, used, cost, bool(owner), bool(old), bool(replay))
        before.append(5 * code + spent)
        code, spent = peer_board.service_effect(credit, used, cost, original=bool(owner),
                                                repeated=bool(old), verified=bool(replay))
        if code not in (0, 1, 2) or not 0 <= spent <= 4:
            raise ValueError("bad service decision")
        after.append(5 * code + spent)
    record = {"sources": hashes, "shape": shape, "reference": before, "observed": after}
    (directory / "grant.observed.json").write_text(json.dumps(record, sort_keys=True), encoding="utf-8")
    for name, mutation in (("grant-reject", (0, 11)), ("grant-duplicate", (6, 12))):
        check(binary, directory, name, [interval(0, n-1) for n in shape],
              [interval(0, 14)], lower(shape, before, after, mutation))
