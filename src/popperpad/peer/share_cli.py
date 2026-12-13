"""File exchange and local controls. None of these commands contact a peer."""
from __future__ import annotations

import argparse
from pathlib import Path

from ..core.peer_exchange import Caps
from . import peershare, publication
from .cli import _report, _spec, answer_options, limits, problem_options


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--home", type=Path, default=Path.home() / ".popperpad-peershare",
                        help="Private workspace for local worker controls only")
    group = parser.add_subparsers(dest="action", required=True)
    ask = group.add_parser("ask", help="Create a signed public request with a disposable key")
    ask.add_argument("file", type=Path)
    problem_options(ask)
    inspect = group.add_parser("inspect", help="Read the structured request without running work")
    answer = group.add_parser("answer", help="Recheck and return an answer you already have")
    solve = group.add_parser("solve", help="Donate one bounded run using the local kernel")
    for reader in (inspect, answer, solve):
        reader.add_argument("file", type=Path)
        reader.add_argument("request", help="Expected request digest including sha256 prefix")
    for supplier in (answer, solve):
        supplier.add_argument("out", type=Path, help="New answer file")
    answer_options(answer)
    limits(solve)
    worker = group.add_parser("worker", help="Explicitly enable or control local foreground donations")
    worker.add_argument("control", choices=("enable", "disable", "pause", "resume", "cancel", "status"))
    check = group.add_parser("check", help="Check a response against a request or a known bundle")
    check.add_argument("file", type=Path)
    expected = check.add_mutually_exclusive_group(required=True)
    expected.add_argument("--request", help="Accept a correct answer to this Peershare request")
    expected.add_argument("--root", help="Accept only this exact publication")
    check.add_argument("--export", type=Path, help="Write the verified native bundle to a new directory")


def handle(ns) -> dict:
    if ns.action == "ask":
        return peershare.ask(_spec(ns), ns.file)
    if ns.action == "check":
        bundle = (publication.check(ns.file, ns.root) if ns.root is not None
                  else peershare.response(ns.file, ns.request))
        return _report(ns, bundle)
    if ns.action == "worker":
        from .share_worker import control

        return control(ns.home, ns.control)
    raw = peershare.request(ns.file, ns.request)
    if ns.action == "inspect":
        return peershare.describe(raw)
    if ns.action == "answer":
        bundle = peershare.answer(raw, ns.request, ns.pair if ns.pair is not None else ns.rank)
        publication.share(bundle, ns.out)
        return _report(ns, bundle)
    if ns.action == "solve":
        from .share_worker import solve

        caps = Caps(ns.steps, ns.cpu_seconds, ns.memory_mib << 20, ns.wall_seconds)
        bundle, usage = solve(ns.home, raw, ns.request, caps, ns.out)
        return {**_report(ns, bundle), "usage": usage}
    raise ValueError("unknown Peershare operation")
