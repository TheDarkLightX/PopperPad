"""What the doctor finds in a pad: a damaged log, objects and blobs, and references that lead to something else.

The steps are those of ``modules.market_book``.
"""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from modules import market_book, validate
from modules.market_book import LOST, OFFER, OPEN, START, TERMS, _moves
from modules.pad import (
    CONTEXT, DOMAIN, EDGES, EVIDENCE, HYPOTHESES, OBJECTS, RECIPES, C, E, H, K, R, _commit, _edge, _names, _raw, _recipe,
    _semantic, file_of, ref_of,
)
from one_change import changed
from popperpad.core.codec import sha256_bytes

CALLS = {"run": market_book.run}
LOOK = [["doctor", False]]
BLOBS = [b"in", b"out", b"file"]
B = [sha256_bytes(blob) for blob in BLOBS]
STORED = {"blobs": [[blob.hex(), "a/b"] for blob in BLOBS]}
ARTIFACT = {"schema": "popperpad/artifact/v1", "name": "n", "kind": "k", "media_type": "m", "blob_ref": B[1]}
FED = {**_recipe("fed", "support"), "files": {"it's": {"ref": B[2]}, 'a"\n': {"ref": B[0]}, "t": {"text": "t"}}, "stdin": {"ref": B[0]}}
SEEN = {**EVIDENCE[0], "stdout_ref": B[1], "stderr_ref": "", "outputs": [{"name": "o", "ref": B[2]}, {"name": "p", "ref": LOST}]}
MORE = [ARTIFACT, FED, SEEN, {**HYPOTHESES[0], "context_ref": C}, _semantic(H[0], H[1], "↦", [R[0], LOST], [E[0], E[0]])]


def _ring(*names: int) -> list[Any]:
    """Each hypothesis replaces the next one."""
    return [_edge("supersedes", H[one], H[other], None, []) for one, other in zip(names, names[1:])]


# Every field that names another object, with an object that has the wrong schema for it.
WRONG = [
    (EDGES[2], ("context_ref",), H[0]), (EDGES[2], ("evidence_refs", 0), R[0]), (EDGES[6], ("obligations", 0, "recipe_ref"), E[0]),
    (EVIDENCE[2], ("recipe_ref",), C), (EVIDENCE[2], ("context_ref",), R[0]), (HYPOTHESES[0], ("domain_ref",), C),
    (HYPOTHESES[0], ("check_recipe_refs", 2), H[1]), (MORE[3], ("context_ref",), H[1]), (CONTEXT, ("domain_ref",), R[0]),
    (TERMS, ("terms", "claim_ref"), C), (TERMS, ("terms", "context_ref"), H[0]), (TERMS, ("terms", "accepted_recipe_refs", 0), "sha256:" + "0" * 64),
]


def cases() -> Iterator[list[Any]]:
    for story in _stories():
        yield ["doctor.run", story]


def _stories() -> Iterator[list[Any]]:
    yield [*LOOK, ["init"], *LOOK, ["doctor", True], _commit(*OBJECTS), *LOOK, _commit(*MORE, **STORED), *LOOK, ["doctor", True]]
    market = [*START, OPEN, *_moves("submit s1", "submit s2", "accept s1", "accept s2", "dispute s1", "uphold c1", "advance", "settle")]
    yield [*market, *LOOK]
    for ref in (H[0], R[0], C, OFFER, E[0]):
        yield [*market, ["remove", file_of(ref)], *LOOK]
    everything = _commit(*OBJECTS, *MORE, **STORED)
    for ref in (*(ref_of(value) for value in (*OBJECTS, *MORE)), *B):
        yield [everything, ["remove", file_of(ref)], *LOOK, ["write", file_of(ref), "7b7d"], *LOOK]
    for value in (value for value, *_ in WRONG):
        yield [_commit(value), *LOOK]  # Nothing that it names is there.
    for value, path, ref in WRONG:
        yield [everything, _commit(changed(value, path, ref)), *LOOK]
    # What an edge names is in the store, and the log does not say so.
    for value in (DOMAIN, {}, {"schema": "x"}, [], [1], 1, None, "x", HYPOTHESES[0]):
        yield [_commit(_edge("supports", ref_of(value), H[0], None, [ref_of(value)])), ["store", value], *LOOK]
    yield [_commit(_edge("supports", ref_of(DOMAIN), H[0], None, [])), ["write", file_of(ref_of(DOMAIN)), "7b"], *LOOK]
    # Records that no pad has checked.
    for kind in (None, "a/b", 1, [], {}, True):
        yield [_commit(DOMAIN, **STORED), _raw({"op": "add_blob", "blob_ref": B[0], "media_type": kind}), *LOOK]
    for ref in (None, 1, "x", LOST, B[0], R[0], [B[0]]):
        yield [_commit(DOMAIN, **STORED), _raw({"op": "add_blob", "blob_ref": ref}, {"op": "add_object", "obj_ref": ref}, {"record_hash": ref}), *LOOK]
    yield [_commit(DOMAIN), _raw({"op": ["add_blob"]}, {"op": "add_blob"}, {"op": "add_object"}, {}, _names(ref_of(DOMAIN), "x")), *LOOK]
    yield [_commit(*OBJECTS), ["add_bytes", "pad/log.jsonl", "7b7d0a5b5d0a"], *LOOK]
    yield [_commit(*OBJECTS), ["replace", "pad/log.jsonl", "2026", "2027"], *LOOK]
    for name in ("pad/log.jsonl", "pad/cas"):
        yield [_commit(*OBJECTS, **STORED), ["remove", name], *LOOK, ["make_folder", name], *LOOK]
    # Objects that replace each other.
    for ring in ((0, 1, 2), (0, 1, 0), (0, 0), (0, 1, 2, 1), (2, 1, 0, 2)):
        yield [_commit(*OBJECTS[:9]), *(["put_object", edge] for edge in _ring(*ring)), *LOOK]


def _random_damage(rng: random.Random) -> list[Any]:
    ref = rng.choice([*(ref_of(value) for value in (*OBJECTS, *MORE)), *B, LOST])
    return rng.choice((
        ["remove", file_of(ref)], ["write", file_of(ref), rng.choice(("", "7b7d", "5b5d", "ff", "31"))], ["add_bytes", file_of(ref), "0a"],
        ["store", rng.choice((*OBJECTS, *MORE, {}, [1]))], _raw(_names(ref, "x")), _raw({"op": "add_blob", "blob_ref": ref, "media_type": rng.choice(("a", 1, None))}),
        ["put_object", rng.choice((*EDGES, *_ring(0, 1, 2, 0), *MORE))], ["add_bytes", "pad/log.jsonl", rng.choice(("7b", "5b5d0a", "0a"))],
    ))  # fmt: skip


def _random_object(rng: random.Random) -> Any:
    """An object that names something else than it did, if it is still valid."""
    value = rng.choice((*OBJECTS, *MORE, *validate.OBJECTS.values()))
    names = [name for name in value if name.endswith(("_ref", "_refs"))]
    if not names or rng.random() < 0.5:
        return value
    name, ref = rng.choice(names), rng.choice((*H, *R, *E, *K, *B, C, LOST))
    return {**value, name: [ref] if name.endswith("s") else ref}


def random_call(rng: random.Random) -> list[Any]:
    chosen = [value for value in (*OBJECTS, *MORE) if rng.random() < 0.7]
    steps = [_commit(*chosen, **(STORED if rng.random() < 0.8 else {}))]
    steps += [["put_object", _random_object(rng)] for _ in range(rng.randrange(4))]
    for _ in range(rng.randrange(1, 4)):
        steps += [_random_damage(rng) for _ in range(rng.randrange(3))] + LOOK
    return ["doctor.run", steps]
