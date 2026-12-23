"""Ed25519 public keys that nobody holds."""
from __future__ import annotations

# The y coordinates, little-endian, of the eight points of small order: 1, -1, 0, y8 and -y8,
# and the only two that have a second spelling below 2**255, which are 0 as p and 1 as p + 1.
_SMALL_ORDER_Y = frozenset(
    bytes.fromhex(value)
    for value in (
        "01" + "00" * 31,
        "ec" + "ff" * 30 + "7f",
        "00" * 32,
        "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
        "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
        "ed" + "ff" * 30 + "7f",
        "ee" + "ff" * 30 + "7f",
    )
)


def has_no_holder(public_key: bytes) -> bool:
    """Whether anyone can sign under ``public_key``, because one fixed signature fits any message or many of them."""

    return public_key[:31] + bytes((public_key[31] & 0x7F,)) in _SMALL_ORDER_Y
