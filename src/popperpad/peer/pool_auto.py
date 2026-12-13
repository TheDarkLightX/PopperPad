"""Resolve a previously agreed exchange using local evidence and a pinned page."""
from __future__ import annotations

import re
from pathlib import Path

from ..core import peer_board as rules
from ..core.codec import sha256_bytes
from ..core.peer_codec import MAX_FRAME, decode, digest, principal_id, uint
from ..core.peer_exchange import MAX_ACTIVE, Caps
from ..core.peer_reader import MAX_RECORD, read_problem
from . import pool
from .pool_files import Board, publish
from .pool_store import Store, opened, retained
from .publication import read_file

TICKET_NAME = re.compile(r"redeem-([0-9a-f]{64})\.json")


def _binding(board: Board, question: bytes) -> str:
    return digest({"pool": board.page.pool, "request": sha256_bytes(question)})


def _local_provider(store: Store, board: Board, provider: str | None) -> str:
    """Never infer a unique provider from the subset of grants still visible."""
    raw = store.get("result", board.page.pool)
    if raw is None:
        raise ValueError("a saved local contribution is required")
    view = board.observe(decode(raw)["view"])
    checked = rules.tally(board.page, view, (raw,))
    if store.peer not in dict(checked.completed):
        raise ValueError("different local contributor")
    options = tuple(o.peer for o in view.offers if o.peer != store.peer and o.pledge)
    return rules.provider_for(options, provider)


def _saved(board: Board, holder: str, question: bytes, raw: bytes) -> tuple[rules.Grant, rules.Ticket]:
    doc = decode(raw)
    award = board.grant(principal_id(doc["provider"]), doc["grant"])
    order = rules.ticket(raw, award, board.page.runtime)
    if order.holder != holder or order.question != question:
        raise ValueError("saved authorization differs")
    return award, order


def request(home: Path, board: Board, source: Path, maximum: int, provider: str | None) -> dict:
    question = read_file(source, MAX_RECORD)
    price = read_problem(question).size
    if price > uint(maximum, 1 << 32, 1):
        raise ValueError("charge exceeds local limit")
    binding = _binding(board, question)
    with opened(home) as store:
        prior = store.get("authorization", binding)
        if prior is not None:
            award, order = _saved(board, store.peer, question, prior)
            if provider is not None and provider != order.provider:
                raise ValueError("already authorized a different provider")
            raw = prior
        else:
            key = _local_provider(store, board, provider)
            award = board.grant(key)
            order, raw = store.authorize(binding, award, decode(question), price, board.page.runtime)
        publish(board.ticket_path(order.ref), raw)
        return {"ticket": order.ref, "provider": order.provider, "grant": award.ref,
                "request": order.request, "holder": order.holder, "authorized": price,
                "replayed": prior is not None}


def collect(home: Path, board: Board, source: Path, out: Path | None) -> dict:
    """Read the holder's original authorization without opening a signing key."""
    question = read_file(source, MAX_RECORD)
    holder, raw = retained(home, "authorization", _binding(board, question))
    award, order = _saved(board, holder, question, raw)
    delivery = read_file(board.delivery_path(order.ref), MAX_FRAME)
    _, balance = rules.delivery(delivery, order, award)
    answer = pool._return(decode(delivery)["parts"], question, None, out)
    return {**answer, "ticket": order.ref, "price": order.price, "provider": award.provider,
            "remaining_at_delivery": balance}


def _select(board: Board, store: Store, award: rules.Grant, cap: int):
    """One eligible service, preferring exact recovery. No work on a stale journal."""
    candidates = []
    skipped = 0
    for name in board.names(TICKET_NAME, MAX_ACTIVE):
        ref = "sha256:" + name
        raw = read_file(board.ticket_path(ref), MAX_FRAME)
        if decode(raw).get("provider") != store.peer:
            continue
        order = rules.ticket(raw, award, board.page.runtime)
        if order.ref != ref:
            raise ValueError("different ticket")
        done = store.get("delivery", ref)
        if done is not None:
            try:
                if read_file(board.delivery_path(ref), MAX_FRAME) != done:
                    raise ValueError("conflicting published service")
            except FileNotFoundError:
                candidates.append((False, order.price, ref))
            continue
        if store.get("service", ref) is not None or order.price > cap:
            skipped += 1
            continue
        if store.spent(order) + order.price > award.credit(order.holder):
            skipped += 1
            continue
        candidates.append((True, order.price, ref))
    return (min(candidates)[2] if candidates else None), skipped


def next_service(home: Path, board: Board, caps: Caps) -> dict:
    """One foreground operation, restricted to this issuer's own committed grant."""
    with opened(home) as store:
        raw = store.get("grant", board.page.pool)
        if raw is None:
            raise ValueError("no local service grant on this workload")
        award = board.grant(store.peer, sha256_bytes(raw))
        ref, skipped = _select(board, store, award, caps.steps)
        if ref is None:
            return {"ran": False, "reason": "no eligible service", "skipped": skipped}
        order = pool._order(board, award, ref)
        return {**pool.serve_order(home, store, board, award, order, caps=caps), "skipped": skipped}
