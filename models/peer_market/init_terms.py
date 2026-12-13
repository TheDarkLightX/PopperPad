"""Pure conditions for opt-in awards for public Init terms.

An observation describes a *local* trusted effect. It has no wire decoder.
The local shell in replay.py is responsible for obtaining one. Neither a
seller's report nor a signed request may supply an observation.
"""
from __future__ import annotations

from dataclasses import dataclass

from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.rank import _keys
from popperpad.core.values import DeeplyImmutable

CHECKER = "popperpad/offline-lean-init/1"
VERSION = "4.30.0"
REVISION = "d024af099ca4bf2c86f649261ebf59565dc8c622"
LIMIT = 4096
KINDS = ("lean-review", "lean-proof")


def _statement(text: str) -> None:
    if (type(text) is not str or not 0 < len(text) <= LIMIT
            or not text.isprintable() or not text.strip() or len(text.encode()) > LIMIT):
        raise ValueError("expected a bounded, single-line Init proposition")


def _candidate(term: bytes) -> None:
    if type(term) is not bytes or not 0 < len(term) <= LIMIT:
        raise ValueError("expected a bounded proof term")
    line = term.removesuffix(b"\n")
    if not line.strip() or any(c < 32 or c > 126 for c in line):
        raise ValueError("expected one line of ASCII")


def check_task(task: dict) -> None:
    review = task["kind"] == "lean-review"
    fields = {"kind", "checker", "statement"}
    _keys(task, fields | {"candidate"} if review else fields, "Init task")
    if task["kind"] not in KINDS or task["checker"] != CHECKER:
        raise ValueError("unsupported Init task")
    _statement(task["statement"])
    if review:
        proof = task["candidate"]
        if type(proof) is not str or len(proof) > LIMIT or not proof.isascii():
            raise ValueError("expected exact ASCII candidate")
        _candidate(proof.encode())


@dataclass(frozen=True, slots=True)
class Observation(DeeplyImmutable):
    """Local positive replay at this exact profile, assumed honest by the model."""
    statement: str
    term: bytes

    def __post_init__(self):
        _statement(self.statement)
        _candidate(self.term)
        DeeplyImmutable.__post_init__(self)


def expected_output(statement: str, term: bytes) -> bytes:
    """Exact stdout from the local pinned Rust reader on success."""
    _statement(statement)
    _candidate(term)
    return canonical_json_bytes({
        "checker": CHECKER, "verified": True, "axioms": [],
        "statement": {
            "source": statement, "sha256": sha256_bytes(statement.encode()),
            "toolchain": VERSION, "lean_commit": REVISION, "mathlib": None, "axioms": [],
        },
        "proof_sha256": sha256_bytes(term),
    })


def report(task: dict, term: bytes, local: Observation | None) -> dict:
    """Compare the actual content before constructing any digest."""
    check_task(task)
    if type(local) is not Observation:
        raise ValueError("need independent local Init replay")
    if type(term) is not bytes or local.statement != task["statement"] or local.term != term:
        raise ValueError("Init replay differs from the specified proposition or supplied bytes")
    if task["kind"] == "lean-review" and task["candidate"].encode() != term:
        raise ValueError("different review candidate")
    return {
        "verdict": "valid", "checker": CHECKER, "kind": task["kind"],
        "statement": sha256_bytes(local.statement.encode()), "artifact": sha256_bytes(term),
    }
