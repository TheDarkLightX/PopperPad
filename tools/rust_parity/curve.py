"""Odd Ed25519 keys and signatures that no signer makes, but that some verifiers accept and others refuse."""

from __future__ import annotations

import hashlib
from collections.abc import Iterator
from itertools import product

P = 2**255 - 19
ORDER = 2**252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, -1, P) % P
Point = tuple[int, int]
Signed = tuple[bytes, bytes, bytes]  # key, signature, message


def _x(y: int, odd: bool) -> int | None:
    """The coordinate that belongs to y, if y is on the curve."""
    square = (y * y - 1) * pow(D * y * y + 1, -1, P) % P
    x = pow(square, (P + 3) // 8, P)
    if (x * x - square) % P:
        x = x * pow(2, (P - 1) // 4, P) % P
    if (x * x - square) % P:
        return None
    return -x % P if x % 2 != odd else x


def add(left: Point, right: Point) -> Point:
    (a, b), (c, d) = left, right
    product = D * a * b * c * d % P
    return (a * d + b * c) * pow(1 + product, -1, P) % P, (b * d + a * c) * pow(1 - product, -1, P) % P


def times(factor: int, point: Point) -> Point:
    total = (0, 1)
    for bit in bin(factor)[2:]:
        total = add(total, total)
        if bit == "1":
            total = add(total, point)
    return total


def encodings(point: Point) -> list[bytes]:
    """The canonical bytes first, then the bytes with y above the modulus, or with a sign for a zero x."""
    x, y = point
    return [
        (value | sign << 255).to_bytes(32, "little")
        for value in (y, y + P) if value < 2**255 for sign in (0, 1) if _x(y, bool(sign)) == x
    ]


BASE_Y = 4 * pow(5, -1, P) % P
BASE = (_x(BASE_Y, False) or 0, BASE_Y)
# The eight points that the cofactor removes: multiples of one of order 8, whose y has the smallest such canonical form.
OF_ORDER_8 = times(ORDER, (_x(6, False) or 0, 6))
SMALL = [times(multiple, OF_ORDER_8) for multiple in range(8)]


def secret_scalar(seed: bytes) -> int:
    number = int.from_bytes(hashlib.sha512(seed).digest()[:32], "little")
    return number & ((1 << 254) - 8) | 1 << 254


def odd_signatures(seed: bytes, nonce: int) -> Iterator[Signed]:
    """For keys with every small part and encoding: one signature of every kind that some verifier treats differently.

    The small parts cancel when ``hash * key part + R part`` is a multiple of 8. A verifier that clears the cofactor
    does not look at them, and one that forgets to reduce the hash looks at the wrong multiple. Others treat a small R
    or unusual bytes of R in their own way, or do not check that S is reduced.
    """
    scalar = secret_scalar(seed)
    ordinary = times(scalar, BASE)
    keys = [(0, part, key) for part, point in enumerate(SMALL) for key in encodings(point)]
    keys += [(scalar, part, encodings(add(ordinary, point))[0]) for part, point in enumerate(SMALL)]
    points = [(r, part, encodings(add(times(r, BASE), SMALL[part]))) for r in (nonce, 0) for part in range(8)]
    for secret, key_part, key in keys:
        seen = set()
        for r, r_part, forms in points:
            for index, number in product(range(len(forms)), range(16)):
                r_bytes, message = forms[index], bytes([number])
                full = int.from_bytes(hashlib.sha512(r_bytes + key + message).digest(), "little")
                cancels, seems_to_cancel = ((factor * key_part + r_part) % 8 == 0 for factor in (full % ORDER, full))
                kind = (r, index > 0, cancels, seems_to_cancel)
                if kind not in seen:
                    seen.add(kind)
                    s = (r + full * secret) % ORDER
                    for other in (s, s + ORDER, (s + 1) % ORDER) if cancels else (s,):
                        yield key, r_bytes + other.to_bytes(32, "little"), message


def keys_off_the_usual() -> Iterator[bytes]:
    """Small y and y above the modulus, on the curve or not, with both signs."""
    for y in (*range(8), *range(P, 2**255), 2**255 - 1):
        for sign in (0, 1):
            yield (y | sign << 255).to_bytes(32, "little")
