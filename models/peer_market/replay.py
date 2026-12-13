"""Local, explicit, offline effects for the service model. No remote entry point."""
from __future__ import annotations

import subprocess
from pathlib import Path

from . import init_terms


def check(reader: Path, lean: Path, reviewed_type: str, term: bytes) -> init_terms.Observation:
    """Recheck using trusted local programs and a locally reviewed proposition.

    Only the term may come from a peer. A reservation is never authority to
    call this function. Do not take the proposition from an incoming offer.
    The Rust reader restricts term syntax, resources, Init and axioms. Its
    success output is bounded by the short input and a fixed schema.
    """
    if not reader.is_absolute() or not lean.is_absolute():
        raise ValueError("absolute paths to trusted local programs required")
    expected = init_terms.expected_output(reviewed_type, term)
    try:
        run = subprocess.run(
            [reader, "check-proof", lean, reviewed_type], input=term, env={}, cwd=reader.parent,
            timeout=65, check=False, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        )
    except (OSError, subprocess.TimeoutExpired) as failure:
        raise ValueError("local replay unavailable") from failure
    if run.returncode != 0 or run.stdout != expected:
        raise ValueError("no exact positive Init replay")
    return init_terms.Observation(reviewed_type, term)
