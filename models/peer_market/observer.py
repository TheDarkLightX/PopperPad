"""An observer of already settled events. A checkpoint cannot spend a credit.

A configured group attests to one ordered range of event digests. The reader
pins the group, predecessor, range, positions and event digests independently.
Only authentication material is carried in the compact opening.
"""

from __future__ import annotations

from hashlib import sha256

from popperpad.core.codec import canonical_json_bytes
from popperpad.core.peer_codec import MAX_INT, reference, uint

from .book import Group, certificate

PROFILE = "popperpad/model/settled-range/1"
WIDTHS = (1, 8, 64)
HASH_BYTES = 32
VOTE_BYTES = 65


def _leaf(ref: str) -> bytes:
    return sha256(b"\x00" + bytes.fromhex(reference(ref)[7:])).digest()


def _pair(left: bytes, right: bytes) -> bytes:
    return sha256(b"\x01" + left + right).digest()


def _size(width: int) -> None:
    if type(width) is not int or width not in WIDTHS:
        raise ValueError("unsupported range size")


def _positions(indices: tuple[int, ...], width: int):
    _size(width)
    if not 0 < len(indices) <= width or tuple(sorted(set(indices))) != indices:
        raise ValueError("expected distinct ordered positions")
    for index in indices:
        uint(index, width - 1)


def _header(group: Group, previous: str, first: int, width: int, root: bytes) -> bytes:
    return canonical_json_bytes({
        "domain": PROFILE, "book": group.book, "previous": reference(previous),
        "first": uint(first, MAX_INT - width + 1), "width": width, "root": root.hex(),
    })


def prepare(group: Group, previous: str, first: int, events: tuple[str, ...],
            indices: tuple[int, ...]) -> tuple[bytes, bytes]:
    """Produce the header to sign and only the missing sibling hashes, bottom up."""
    group.validate()
    _positions(indices, len(events))
    if len(set(events)) != len(events):
        raise ValueError("repeated event")
    layer = tuple(map(_leaf, events))
    needed = set(indices)
    path = bytearray()
    while len(layer) > 1:
        for i in sorted(needed):
            if (i ^ 1) not in needed:
                path.extend(layer[i ^ 1])
        needed = {i // 2 for i in needed}
        layer = tuple(_pair(a, b) for a, b in zip(layer[::2], layer[1::2], strict=True))
    return _header(group, previous, first, len(events), layer[0]), bytes(path)


def _recover(width: int, opened: tuple[tuple[int, str], ...], path: bytes) -> bytes:
    """Rebuild one root in position order. Consume each witness exactly once."""
    known = {i: _leaf(ref) for i, ref in opened}
    cursor = 0
    while width > 1:
        parents = {}
        # Ordered positions yield ordered parents, even at the next level.
        for child in known:
            k = child // 2
            if k in parents:
                continue
            children = []
            for i in (2*k, 2*k+1):
                if i in known:
                    children.append(known[i])
                else:
                    end = cursor + HASH_BYTES
                    if end > len(path):
                        raise ValueError("truncated opening")
                    children.append(path[cursor:end])
                    cursor = end
            parents[k] = _pair(*children)
        known = parents
        width //= 2
    if cursor != len(path):
        raise ValueError("unused data in opening")
    return known[0]


def inspect(group: Group, previous: str, first: int, width: int,
            opened: tuple[tuple[int, str], ...], proof: bytes) -> bytes:
    """Return the authenticated header only. No financial or mathematical verdict."""
    group.validate()
    _size(width)
    sig_bytes = VOTE_BYTES * group.threshold
    if type(proof) is not bytes or not sig_bytes <= len(proof) <= sig_bytes + (width - 1)*HASH_BYTES:
        raise ValueError("invalid opening size")
    if not 0 < len(opened) <= width:
        raise ValueError("wrong event count")
    _positions(tuple(i for i, _ in opened), width)
    if len(set(ref for _, ref in opened)) != len(opened):
        raise ValueError("repeated event")
    root = _recover(width, opened, proof[sig_bytes:])
    header = _header(group, previous, first, width, root)
    signatures = []
    for offset in range(0, sig_bytes, VOTE_BYTES):
        index = uint(proof[offset], len(group.members) - 1)
        signatures.append((group.members[index], proof[offset+1:offset+VOTE_BYTES]))
    certificate(group, header, tuple(signatures))
    return header
