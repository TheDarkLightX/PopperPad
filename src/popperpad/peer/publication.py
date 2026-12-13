"""Ad hoc publications. No service, job, long-term identity, or durable state."""

from __future__ import annotations

import datetime as dt
import os
import stat
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from ..core.codec import canonical_hash, canonical_json_bytes
from ..core.peer_codec import decode, digest, reference
from ..core.peer_reader import MAX_RECORD, envelope, read_problem, result_for
from .client import science
from .content import Bundle
from .identity import create

# Same three values as Bundle.parts() in an archive, plus framing overhead.
MAX_PACKET = 4 * MAX_RECORD
# A peer order requires a 32-byte hex issuer in this field.
PUBLIC_SCOPE = "popperpad/offline/1"


def publish(spec: dict, witness: int | list[int] | None) -> Bundle:
    """The temporary key satisfies the science format without claiming a known author."""
    claim = science(Ed25519PrivateKey.generate(), PUBLIC_SCOPE, spec)
    problem = read_problem(canonical_json_bytes(claim))
    answer = result_for(problem, witness)
    stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    result = digest(answer)
    manifest = envelope(problem.claim, result, result[7:], stamp)
    root = canonical_hash("bundle-manifest/v1", manifest)
    return Bundle.checked(root, {"manifest": manifest, "science": claim, "answer": answer})


def share(bundle: Bundle, path: Path) -> None:
    """Only create an output after replaying the exact publication to be shared."""
    raw = canonical_json_bytes(bundle.parts())
    Bundle.checked(bundle.citation.bundle, decode(raw, limit=MAX_PACKET))
    create(path, raw)


def check(path: Path, root: str) -> Bundle:
    """Bound the input on the same open descriptor. Only the reader supplies the pin."""
    reference(root)
    if os.name != "posix":
        raise OSError("single-file checks require POSIX no-follow support")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as src:
        info = os.fstat(src.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_PACKET:
            raise ValueError("expected a bounded regular publication file")
        parts = decode(src.read(MAX_PACKET + 1), limit=MAX_PACKET)
    return Bundle.checked(root, parts)
