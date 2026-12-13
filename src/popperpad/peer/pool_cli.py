"""One foreground session per opted-in device on an agreed public folder."""
from __future__ import annotations

from dataclasses import asdict
from pathlib import Path

from ..core.peer_exchange import Caps
from ..core.peer_plan import MAX_DEVICES
from . import pool
from .cli import answer_options, limits
from .pool_files import Board, create_page, location


def configure(group) -> None:
    command = group.add_parser("pool", help="Match and verify public work in a folder. Optional provider credits")
    ops = command.add_subparsers(dest="operation", required=True)

    def action(name, help_text, *, view=False, award=False):
        item = ops.add_parser(name, help=help_text, description=help_text)
        item.add_argument("folder", type=Path, help="Public directory separate from the private home")
        if name != "create":
            item.add_argument("pool", help="Expected public workload ID, including sha256:")
        if view:
            item.add_argument("--view", help="Require this exact snapshot of signed offers")
        if award:
            item.add_argument("provider", help="Public key of the device promising service")
            item.add_argument("grant", help="Expected ID of its signed service grant")
        return item

    create = action("create", "Publish selected public questions into a new directory")
    create.add_argument("--need", nargs=2, action="append", required=True, metavar=("POINTS", "FILE"))
    create.add_argument("--slots", type=int, default=MAX_DEVICES, help="Ceiling on assignments for this view")
    action("status", "Preview assignments and verify visible replies without a local key", view=True)
    join = action("join", "Publish one signed capacity offer. This creates a dedicated local key")
    join.add_argument("--steps", type=int, required=True)
    join.add_argument("--pledge", type=int, default=0, help="Offer at most this much of your future service")
    assist = action("assist", "Join if new, run up to one eligible job and publish it. Needs worker enable",
                    view=True)
    answer = action("answer", "Publish your known answer to the job assigned to your key", view=True)
    issue = action("issue", "Commit a service split once for an exact verified tally", view=True)
    issue.add_argument("--tally", required=True, help="Tally ID returned by status")
    verify = action("verify", "Replay a provider's signed grant against the exact included results")
    verify.add_argument("provider")
    verify.add_argument("--grant", help="Require this exact signed grant")
    redeem = action("redeem", "Authorize a service charge for one public question", award=True)
    redeem.add_argument("file", type=Path)
    redeem.add_argument("--max-charge", type=int, required=True, help="One service unit per candidate step")
    request = action("request", "Authorize a question using your saved contribution and a verified grant")
    request.add_argument("file", type=Path)
    request.add_argument("--provider", help="Required if several other providers pledged in your view")
    request.add_argument("--max-charge", type=int, required=True)
    collect = action("collect", "Recheck a delivered answer against your local request and authorization")
    collect.add_argument("file", type=Path)
    collect.add_argument("--out", type=Path)
    limits(action("next", "Recover an unpublished receipt or serve one affordable authorized ticket"))
    serve = action("serve", "Run one authorized service ticket, commit the charge and publish the result")
    give = action("return", "Supply a known answer for one ticket and commit the charge")
    receipt = action("receipt", "Verify a delivered answer and its provider's signed charge", award=True)
    result = action("result", "Read a verified contribution without a key", view=True)
    result.add_argument("request")
    for item in (serve, give, receipt):
        item.add_argument("ticket", help="Expected redemption ID")
    for item in (receipt, result):
        item.add_argument("--against", type=Path, required=item is receipt, help="Require exact question bytes")
        item.add_argument("--out", type=Path, help="Export the verified public answer packet")
    for item in (give, answer):
        answer_options(item)
    for item in (assist, serve):
        limits(item)
        item.add_argument("--retry", action="store_true", help="Retry a previously interrupted local attempt")
    for item in (assist, answer):
        item.add_argument("--min-offers", type=int, default=1, help="Return without starting work below this number of offers")
        item.add_argument("--issue-complete", action="store_true",
                          help="Issue pledged shares if every requested job has a verified result")


def handle(ns) -> dict:
    op, home = ns.operation, ns.home
    folder = location(home, ns.folder)
    if op == "create":
        return create_page(folder, [(int(n), Path(q)) for n, q in ns.need], ns.slots)
    board = Board.read(folder, ns.pool)
    if op in ("request", "collect", "next"):
        from . import pool_auto

        if op == "request":
            return pool_auto.request(home, board, ns.file, ns.max_charge, ns.provider)
        if op == "collect":
            return pool_auto.collect(home, board, ns.file, ns.out)
        caps = Caps(ns.steps, ns.cpu_seconds, ns.memory_mib << 20, ns.wall_seconds)
        return pool_auto.next_service(home, board, caps)
    if op == "status":
        return pool.status(board, board.observe(ns.view))
    if op == "result":
        return pool.result(board, board.observe(ns.view), ns.request, ns.against, ns.out)
    if op == "join":
        return pool.join(home, board, ns.steps, ns.pledge)
    if op == "issue":
        return pool.issue(home, board, ns.view, ns.tally)
    if op == "verify":
        return asdict(board.grant(ns.provider, ns.grant))
    if op == "redeem":
        return pool.redeem(home, board, ns.provider, ns.grant, ns.file, ns.max_charge)
    if op == "receipt":
        return pool.receipt(board, ns.provider, ns.grant, ns.ticket, ns.against, ns.out)
    if op in ("assist", "serve"):
        args = {"caps": Caps(ns.steps, ns.cpu_seconds, ns.memory_mib << 20, ns.wall_seconds),
                "retry": ns.retry}
    elif op in ("return", "answer"):
        args = {"witness": ns.pair if ns.pair is not None else ns.rank}
    else:
        raise ValueError("unknown pool operation")
    if op in ("assist", "answer"):
        return pool.assist(home, board, ns.view, minimum=ns.min_offers,
                           issue_complete=ns.issue_complete, **args)
    return pool.serve(home, board, ns.ticket, **args)
