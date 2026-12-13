"""Foreground automation for an explicitly selected public pool.

All paths come from the operator or fixed local naming rules. No recipe,
subprocess argument, URL or private key path comes from an offer.
"""
from __future__ import annotations

import tempfile
from dataclasses import asdict
from pathlib import Path

from ..core import peer_board as rules
from ..core.codec import canonical_json_bytes, sha256_bytes
from ..core.peer_codec import MAX_FRAME, decode, principal_id, reference, uint
from ..core.peer_exchange import Caps
from ..core.peer_plan import MAX_DEVICES
from ..core.peer_reader import MAX_RECORD, read_problem
from . import peershare, share_worker
from .pool_files import Board, publish
from .pool_store import Store, opened
from .publication import read_file


def status(board: Board, view: rules.View) -> dict:
    checked = board.collect(view)
    done = dict(checked.completed)
    value = {n.job: n.points for n in board.page.needs}
    proposals = {o.peer: asdict(rules.proposal(view, checked, o.peer)) for o in view.offers if o.pledge}
    return {
        "pool": board.page.pool, "view": view.ref, "tally": checked.ref,
        "offers": [asdict(o) for o in view.offers],
        "requests": [{**asdict(n), "statement": {k: v for k, v in decode(q)["spec"].items() if k != "question"}}
                     for n, q in zip(board.page.needs, board.page.questions, strict=True)],
        "assigned": [{"peer": k, "request": j, "points": value[j], "verified": k in done}
                     for k, j in view.pick.assignments],
        "planned_points": view.pick.points, "verified_points": sum(done.values()),
        "unassigned": len(board.page.needs) - len(view.pick.assignments),
        "verified": len(done), "pending": len(view.pick.assignments) - len(done),
        "provisional": proposals,
    }


def join(home: Path, board: Board, steps: int, pledge: int) -> dict:
    uint(steps, 1 << 32, 1)
    uint(pledge)
    with opened(home, join=True) as store:
        offer = store.offer(board.page.pool, steps, pledge)
        publish(board.offer_path(store.peer), offer)
        view = board.observe()
        return {"pool": view.pool, "peer": store.peer, "view": view.ref,
                "steps": steps, "pledge": pledge, "offers": len(view.offers),
                "assignment": dict(view.pick.assignments).get(store.peer)}


def _member(home: Path, store: Store, board: Board, expected: str | None, caps: Caps | None) -> rules.View:
    saved = store.get("offer", board.page.pool)
    if saved is None:
        if caps is None or expected is not None:
            raise ValueError("join this pool before using a selected view or known answer")
        if share_worker.control(home, "status")["state"] != "enabled":
            raise ValueError("enable the Peershare worker before publishing a new offer")
        saved = store.offer(board.page.pool, caps.steps, 0)
    publish(board.offer_path(store.peer), saved)
    view = board.observe(expected, save=True)
    member = rules.offer(decode(saved), board.page.pool)
    if member not in view.offers:
        raise ValueError("local offer missing from selected view")
    return view


def _answer(home: Path, store: Store, kind: str, binding: str, question: bytes, request: str,
            caps: Caps | None, witness, retry: bool) -> tuple[dict, dict | None]:
    if caps is None:
        return peershare.answer(question, request, witness).parts(), None
    if read_problem(question).size > caps.steps:
        raise ValueError("assignment exceeds this run's step budget")
    if share_worker.control(home, "status")["state"] != "enabled":
        raise ValueError("enable the Peershare worker first")
    store.start(kind, binding, request, retry)
    with tempfile.TemporaryDirectory(dir=home / "pool") as scratch:
        bundle, usage = share_worker.solve(home, question, request, caps, Path(scratch) / "answer.json")
        return bundle.parts(), usage


def _issue(store: Store, board: Board, view: rules.View, checked: rules.Tally, expected: str) -> dict:
    prior = store.get("grant", view.pool)
    if prior is not None:
        doc = decode(prior)
        if doc["tally"] != reference(expected) or doc["view"] != view.ref:
            raise ValueError("already issued on a different tally or view")
        raw = prior
    else:
        raw = store.issue(view, checked, expected)
    publish(board.grant_path(store.peer), raw)
    award = board.grant(store.peer, sha256_bytes(raw))
    return {**asdict(award), "retained": decode(raw)["retained"], "replayed": prior is not None}


def issue(home: Path, board: Board, expected: str | None, tally: str) -> dict:
    with opened(home) as store:
        view = _member(home, store, board, expected, None)
        return _issue(store, board, view, board.collect(view), tally)


def assist(home: Path, board: Board, expected: str | None, *, caps: Caps | None = None,
           witness=None, retry: bool = False, minimum: int = 1, issue_complete: bool = False) -> dict:
    """Select, check, run at most once, publish and recount. Never enable a worker."""
    uint(minimum, MAX_DEVICES, 1)
    with opened(home, join=caps is not None) as store:
        pool = board.page.pool
        old = store.get("result", pool)
        if old is not None:
            prior_view = decode(old)["view"]
            if expected is not None and expected != prior_view:
                raise ValueError("already contributed on another view")
            expected = prior_view
        view = _member(home, store, board, expected, caps)
        job = dict(view.pick.assignments).get(store.peer)
        summary = {"peer": store.peer, "request": job, "ran": False, "replayed": old is not None}
        if len(view.offers) < minimum or job is None:
            reason = "waiting for offers" if len(view.offers) < minimum else "no eligible assignment"
            return {**summary, **status(board, view), "reason": reason}
        if old is None:
            # Validate what is already visible before evaluating another job.
            checked = board.collect(view)
            if store.peer in dict(checked.completed):
                raise ValueError("public result missing from private journal")
            parts, usage = _answer(home, store, "attempt", pool, board.page.original(job),
                                   job, caps, witness, retry)
            raw = store.contribution(board.page, view, job, parts)
            summary.update(ran=usage is not None, usage=usage)
        else:
            rules.tally(board.page, view, (old,))
            raw = old
        publish(board.result_path(view.ref, store.peer), raw)
        summary.update(status(board, view))
        if issue_complete and not summary["pending"] and not summary["unassigned"]:
            checked = board.collect(view)
            if rules.proposal(view, checked, store.peer).awards:
                summary["issued"] = _issue(store, board, view, checked, summary["tally"])
        return summary


def result(board: Board, view: rules.View, job: str, original: Path | None, out: Path | None) -> dict:
    peer = next((k for k, request in view.pick.assignments if request == job), None)
    if peer is None:
        raise ValueError("no assignment for this request")
    raw = read_file(board.result_path(view.ref, peer), MAX_FRAME)
    rules.tally(board.page, view, (raw,))
    doc = decode(raw)
    if doc["peer"] != peer:
        raise ValueError("different contributor")
    return _return(doc["parts"], board.page.original(job), original, out)


def _return(parts: dict, question: bytes, original: Path | None, out: Path | None) -> dict:
    if original is not None and read_file(original, MAX_RECORD) != question:
        raise ValueError("different retained question")
    root = rules.replay(parts, question)
    if out is not None:
        publish(out, canonical_json_bytes(parts))
    return {"verified": True, "request": sha256_bytes(question), "bundle": root,
            "output": parts["answer"]["output"]}


def redeem(home: Path, board: Board, provider: str, grant: str, source: Path, maximum: int) -> dict:
    """Explicitly authorize one job up to a locally specified charge."""
    award = board.grant(provider, grant)
    question = read_file(source, MAX_RECORD)
    price = read_problem(question).size
    if price > uint(maximum, 1 << 32, 1):
        raise ValueError("charge exceeds local limit")
    with opened(home) as store:
        order, raw = store.request(award, decode(question), price, board.page.runtime)
        publish(board.ticket_path(order.ref), raw)
        return {"ticket": order.ref, "request": order.request, "provider": provider,
                "authorized": price, "holder": store.peer}


def _order(board: Board, award: rules.Grant, ticket: str) -> rules.Ticket:
    raw = read_file(board.ticket_path(ticket), MAX_FRAME)
    order = rules.ticket(raw, award, board.page.runtime)
    if order.ref != ticket:
        raise ValueError("different ticket")
    return order


def serve(home: Path, board: Board, ticket: str, *, caps: Caps | None = None,
          witness=None, retry: bool = False) -> dict:
    with opened(home) as store:
        award = board.grant(store.peer)
        order = _order(board, award, ticket)
        return serve_order(home, store, board, award, order, caps=caps, witness=witness, retry=retry)


def serve_order(home: Path, store: Store, board: Board, award: rules.Grant, order: rules.Ticket,
                *, caps: Caps | None, witness=None, retry: bool = False) -> dict:
    ticket = order.ref
    raw = store.get("delivery", order.ref)
    replayed = raw is not None
    usage = None
    if raw is None:
        store.check_charge(award, order)
        parts, usage = _answer(home, store, "service", ticket, order.question, order.request,
                               caps, witness, retry)
        raw = store.deliver(award, order, parts)
    root, balance = rules.delivery(raw, order, award)
    publish(board.delivery_path(ticket), raw)
    return {"ticket": ticket, "holder": order.holder, "bundle": root,
            "price": order.price, "remaining_at_delivery": balance, "usage": usage,
            "replayed": replayed, "ran": usage is not None}


def receipt(board: Board, provider: str, grant: str, ticket: str, original: Path, out: Path | None) -> dict:
    award = board.grant(principal_id(provider), grant)
    order = _order(board, award, ticket)
    raw = read_file(board.delivery_path(ticket), MAX_FRAME)
    _, balance = rules.delivery(raw, order, award)
    answer = _return(decode(raw)["parts"], order.question, original, out)
    return {**answer, "holder": order.holder, "price": order.price, "remaining_at_delivery": balance}
