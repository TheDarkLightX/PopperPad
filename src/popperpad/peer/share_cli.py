"""File exchange and local controls. None of these commands contact a peer."""
from __future__ import annotations

import argparse
from dataclasses import asdict
from pathlib import Path

from ..core.peer_codec import uint
from ..core.peer_exchange import Caps
from ..core.peer_reader import read_problem
from ..core.peershare import MAX_HISTORY, MAX_PEERS, suggest
from . import peershare, publication
from .cli import _report, _spec, answer_options, limits, problem_options
from .client import runtime_id


def configure(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--home", type=Path, default=Path.home() / ".popperpad-peershare",
                        help="Private workspace for worker controls and optional pool keys")
    group = parser.add_subparsers(dest="action", required=True)
    from . import pool_cli

    pool_cli.configure(group)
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
    plan = group.add_parser("plan", help="Preview local reciprocity and rotating turns without starting jobs")
    plan.add_argument("--want", nargs=3, metavar=("CONTACT", "QUESTION", "REQUEST"),
                      action="append", required=True, help="One request per local contact")
    plan.add_argument("--helped-by", nargs=3, metavar=("CONTACT", "ANSWER", "REQUEST"),
                      action="append", default=[], help="A useful past reply you attribute to this contact")
    plan.add_argument("--turn", type=int, required=True, help="Local turn index starting at zero")
    plan.add_argument("--steps", type=int, required=True, help="Maximum search steps for each request")
    plan.add_argument("--slots", type=int, default=1, help="Maximum number of suggestions")
    plan.add_argument("--interval", type=int, default=4, help="Guarantee one rotating choice every N turns")
    worker = group.add_parser("worker", help="Explicitly enable or control local foreground donations")
    worker.add_argument("control", choices=("enable", "disable", "pause", "resume", "cancel", "status"))
    check = group.add_parser("check", help="Check a response against a request or a known bundle")
    check.add_argument("file", type=Path)
    expected = check.add_mutually_exclusive_group(required=True)
    expected.add_argument("--request", help="Accept a correct answer to this Peershare request")
    expected.add_argument("--against", type=Path, help="Require the exact original request file you kept")
    expected.add_argument("--root", help="Accept only this exact publication")
    check.add_argument("--export", type=Path, help="Write the verified native bundle to a new directory")


def handle(ns) -> dict:
    if ns.action == "pool":
        from . import pool_cli

        return pool_cli.handle(ns)
    if ns.action == "ask":
        return peershare.ask(_spec(ns), ns.file)
    if ns.action == "check":
        if ns.against is not None:
            bundle = peershare.against(ns.file, ns.against)
        elif ns.root is not None:
            bundle = publication.check(ns.file, ns.root)
        else:
            bundle = peershare.response(ns.file, ns.request)
        return _report(ns, bundle)
    if ns.action == "plan":
        uint(len(ns.want), MAX_PEERS, 1)
        uint(len(ns.helped_by), MAX_HISTORY)
        requests = tuple((name, read_problem(peershare.request(Path(file), pin)))
                         for name, file, pin in ns.want)
        history = tuple((name, read_problem(peershare.response(Path(file), pin).science))
                        for name, file, pin in ns.helped_by)
        return asdict(suggest(requests, history, runtime=runtime_id(), steps=ns.steps,
                              slots=ns.slots, interval=ns.interval, turn=ns.turn))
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
