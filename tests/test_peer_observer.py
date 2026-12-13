"""Inspect authenticated openings without granting execution or spend rights."""
from __future__ import annotations

import hashlib
from dataclasses import replace

import pytest
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from models.peer_market import book, observer
from popperpad.core.codec import sha256_bytes as ref
from popperpad.core.peer_codec import MAX_INT
from popperpad.science import principal
from tools import market_design


def roster():
    keys = {principal(k): k for k in (Ed25519PrivateKey.generate() for _ in range(4))}
    voters = tuple(sorted(keys))
    return book.Group(ref(b"unit"), voters, 3, 1, ((voters[0], 10),)), keys


def proof(group, keys, message):
    return b"".join(bytes([i]) + keys[k].sign(message)
                    for i, k in enumerate(group.members[:group.threshold]))


def test_finite_design_recovers_full_frontier_and_conflict_witnesses():
    observations, matrix, result = market_design.compare()
    assert result["count"] == 1100 and result["pairs"] == 250942
    assert matrix["evidence"] == {"market-observations.json": market_design.digest(market_design.encode(observations))}
    feasible = [r for r in matrix["evaluations"] if all(r["checks"].values())]
    assert result["eligible"] == len(feasible) == 48
    assert all(r["at"][1] == "input" and r["at"][2] in market_design.BATCH for r in feasible)
    assert result["points"] == [
        {"cost": (3, 387), "choices": [["n4-q3", "input", "path64"]]},
        {"cost": (24, 291), "choices": [["n4-q3", "input", "path8"]]},
        {"cost": (192, 195), "choices": [["n4-q3", "input", "direct"]]},
    ]
    for row in observations["quorums"].values():
        x, y = row["leftMask"], row["rightMask"]
        assert x.bit_count() == y.bit_count() == row["q"]
        assert (x & y).bit_count() == row["minCommon"]
    assert observations["quorums"]["n3-q2"]["minCommon"] == 1
    assert observations["quorums"]["n2-q2"]["blockedBy"] == [0, 1]
    assert observations["quorums"]["n4-q3"]["minCommon"] == 2
    assert all(r["values"] == {"panelSignatureChecks": None, "oneRecordBytes": None}
               for r in matrix["evaluations"] if r["at"][2] == "recursive")


def branch_count(width, selected):
    """A missing sibling is exactly one nonempty proper cut of sibling subtrees."""
    if width == 1:
        return 0
    half = width // 2
    left = [i for i in selected if i < half]
    right = [i-half for i in selected if i >= half]
    return ((0 if left and right else 1)
            + (branch_count(half, left) if left else 0)
            + (branch_count(half, right) if right else 0))


@pytest.mark.parametrize("width", [1, 8, 64])
def test_openings_omit_shared_branches_and_verify_once_per_group(width):
    group, keys = roster()
    previous = ref(b"previous")
    events = tuple(ref(bytes([i])) for i in range(width))
    message, empty = observer.prepare(group, previous, 8, events, tuple(range(width)))
    assert empty == b""
    votes = proof(group, keys, message)
    assert len(votes) == 195
    masks = range(1, 1 << width) if width <= 8 else [
        *((1 << i) for i in range(64)), 0xff, 0x0101010101010101, 0x6a6a444123, (1 << 64)-1,
    ]
    for mask in masks:
        indices = tuple(i for i in range(width) if mask & (1 << i))
        header, path = observer.prepare(group, previous, 8, events, indices)
        assert header == message and len(path) == 32*branch_count(width, indices)
        opened = tuple((i, events[i]) for i in indices)
        assert observer.inspect(group, previous, 8, width, opened, votes + path) == header


def test_openings_commit_to_exact_range_events_and_committee():
    group, keys = roster()
    events = tuple(ref(bytes([i])) for i in range(8))
    previous = ref(b"origin")
    header, path = observer.prepare(group, previous, 0, events, (2,))
    votes = proof(group, keys, header)
    opened = ((2, events[2]),)
    valid = votes + path
    # Check the root separately using the leaf and internal node encodings.
    def root(items):
        if len(items) == 1:
            return hashlib.sha256(b"\x00" + bytes.fromhex(items[0][7:])).digest()
        half = len(items) // 2
        return hashlib.sha256(b"\x01" + root(items[:half]) + root(items[half:])).digest()

    assert root(events).hex().encode() in header
    assert len(valid) == 291
    for bad in [valid[:-1], valid+b" ", votes, votes+path[::-1], votes[:65]+valid[0:65]+valid[130:],
                b"\xff"+valid[1:], bytes([valid[0], valid[1]^1])+valid[2:]]:
        with pytest.raises(ValueError):
            observer.inspect(group, previous, 0, 8, opened, bad)
    for changed in [(), ((2, events[3]),), ((1, events[2]),), opened*2,
                    ((True, events[2]),), ((8, events[2]),), ((2, events[2]), (1, events[1]))]:
        with pytest.raises(ValueError):
            observer.inspect(group, previous, 0, 8, changed, valid)
    for size in [0, True, 1, 4, 16, 64, 128]:
        with pytest.raises(ValueError):
            observer.inspect(group, previous, 0, size, opened, valid)
    for prior, start in [(ref(b"other"), 0), (previous, 1), (previous, MAX_INT)]:
        with pytest.raises(ValueError):
            observer.inspect(group, prior, start, 8, opened, valid)
    with pytest.raises(ValueError):
        observer.inspect(replace(group, nonce=ref(b"other")), previous, 0, 8, opened, valid)
    with pytest.raises(ValueError):
        observer.prepare(group, previous, 0, (events[0],)*8, (0,))
    # A valid range certificate cannot authorize an unrelated payment.
    with pytest.raises(ValueError):
        book.certificate(group, b"payment", tuple((group.members[i], votes[65*i+1:65*(i+1)]) for i in range(3)))
