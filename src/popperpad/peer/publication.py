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
    return seal(claim, answer)


def seal(claim: dict, answer: dict) -> Bundle:
    """Bind the exact request, never a re-signed copy of its predicate."""
    stamp = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    result = digest(answer)
    manifest = envelope(digest(claim), result, result[7:], stamp)
    root = canonical_hash("bundle-manifest/v1", manifest)
    return Bundle.checked(root, {"manifest": manifest, "science": claim, "answer": answer})


def share(bundle: Bundle, path: Path) -> None:
    """Only create an output after replaying the exact publication to be shared."""
    raw = canonical_json_bytes(bundle.parts())
    Bundle.checked(bundle.citation.bundle, decode(raw, limit=MAX_PACKET))
    create(path, raw)


def read_file(path: Path, maximum: int) -> bytes:
    """Check type, size and bytes on the same descriptor."""
    if os.name != "posix":
        raise OSError("single-file checks require POSIX no-follow support")
    with os.fdopen(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as src:
        info = os.fstat(src.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > maximum:
            raise ValueError("expected a bounded regular publication file")
        raw = src.read(maximum + 1)
        if len(raw) > maximum:
            raise ValueError("publication file grew past limit")
        return raw


def check(path: Path, root: str) -> Bundle:
    reference(root)
    return Bundle.checked(root, decode(read_file(path, MAX_PACKET), limit=MAX_PACKET))
