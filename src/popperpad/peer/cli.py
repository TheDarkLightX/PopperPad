"""Peer commands open a scientific Pad only when explicitly archiving or reopening."""
from __future__ import annotations

import argparse
import json
import sqlite3
import sys
from dataclasses import asdict
from pathlib import Path

from ..authority import Unavailable
from ..core.peer_codec import decode, reference, uint
from ..core.peer_exchange import MODES, Caps, Selection
from ..core.peer_plan import MAX_DEVICES, allocate_slots, inputs
from ..core.peer_receipt import check_ack
from ..science import principal
from . import publication as offline
from .archive import archive, reopen
from .client import Client, Unconfirmed, discover, runtime_id, science
from .content import Bundle
from .endpoint import Endpoint
from .health import holds
from .identity import (
    create,
    exclusive,
    identity,
    initialize,
    load_key,
    private,
    service_key,
)
from .requests import Requests
from .transport import Address, Server
from .worker import Controls, work


def answer_options(share):
    answer = share.add_mutually_exclusive_group(required=True)
    answer.add_argument("--rank", type=int, help="Least rank satisfying the predicate")
    answer.add_argument("--empty", action="store_true", help="No rank satisfies the predicate")
    answer.add_argument("--pair", type=int, nargs=2, metavar=("A", "B"), help="Witness for two squares")


def problem_options(publisher):
    problem = publisher.add_mutually_exclusive_group(required=True)
    problem.add_argument("--equals", type=int, help="Find this natural rank")
    problem.add_argument("--mod", nargs=2, type=int, metavar=("MODULUS", "REMAINDER"))
    problem.add_argument("--squares", type=int, help="Find two squares summing to N")
    publisher.add_argument("--start", type=int, default=0)
    publisher.add_argument("--stop", type=int, help="Exclusive upper rank")


def limits(run):
    run.add_argument("--steps", type=int, required=True)
    run.add_argument("--cpu-seconds", type=int, required=True)
    run.add_argument("--memory-mib", type=int, required=True)
    run.add_argument("--wall-seconds", type=int, required=True)


def configure(parser: argparse.ArgumentParser):
    parser.add_argument("--home", type=Path, default=Path.home() / ".popperpad-peer",
                        help="Private peer directory. Readers need no identity.")
    group = parser.add_subparsers(dest="action", required=True)

    def cmd(name, help_text, *fields):
        sub = group.add_parser(name, help=help_text, description=help_text)
        for field in fields:
            sub.add_argument(field)
        return sub

    cmd("doctor", "Report local sensor holds and kernel ID without enabling work")
    init = cmd("init", "Create a local peer and a private team ledger")
    profiles = init.add_mutually_exclusive_group()
    profiles.add_argument("--client-only", action="store_true", help="No TLS key, server, or voter")
    profiles.add_argument("--owner", help="Keep the owner key off this host. Supply only its public key")
    init.add_argument("--credits", type=int, default=0, help="One-time supply scoped to this issuer")
    cmd("id", "Print the actor key and service pin for this profile")
    serve = cmd("serve", "Serve published math and authenticated team requests")
    serve.add_argument("--host", default="127.0.0.1", help="A specific local IP, loopback by default")
    serve.add_argument("--port", type=int, default=0, help="Use 0 for an available port")
    serve.add_argument("--expected-head", type=reference, help="Require a previously recorded head in the journal")
    serve.add_argument("--introduce", nargs=2, action="append", metavar=("TOPIC", "HOLDER_KEY"),
                       default=[], help="Accept signed route announcements for this pair")
    role = cmd("allow", "Set or revoke a team role as the owner", "peer", "person")
    role.add_argument("role", choices=("worker", "requester", "both", "none"))
    allocate = cmd("allocate", "Assign existing owner credits to an enrolled requester", "peer", "person")
    allocate.add_argument("--amount", type=int, required=True)
    sweep = cmd("close-expired", "Refund elapsed orders with individual, retryable expiry commands", "peer")
    sweep.add_argument("--limit", type=int, default=16)
    account = cmd("balance", "Read your team balance and bilateral obligations", "peer")
    account.add_argument("--with-peer", help="Counterparty's public key, omit to read only your own balance")
    post = cmd("post", "Publish a signed math problem and reserve any credits", "peer", "topic")
    post.add_argument("--mode", choices=MODES, required=True)
    post.add_argument("--amount", type=int, default=0, help="Total per verified result")
    post.add_argument("--worker", help="Restrict to this key. Required for barter.")
    post.add_argument("--lifetime", type=int, default=3600)
    share = cmd("share", "Check a supplied answer and write a new file offline, without a team", "file")
    answer_options(share)
    for publisher in (post, share):
        problem_options(publisher)
    find = cmd("find", "Look up jobs through a pinned entry, one hop maximum", "peer", "topic")
    find.add_argument("--network-kib", type=int, default=1024, help="Combined lookup and referral budget")
    find.add_argument("--network", help="Permitted referral CIDR, default only the entry IP")
    announce = cmd("announce", "Introduce this holder at an opted-in entry", "peer", "topic", "link")
    announce.add_argument("--sequence", type=int, required=True)
    cmd("show", "Inspect the signed work, exact price and job status", "peer", "job")
    cmd("cancel", "Cancel or decline an unleased order and release its escrow", "peer", "job")
    cmd("expire", "Close an elapsed order and release its escrow", "peer", "job")
    cmd("retry", "Retry identical saved command bytes after a lost reply", "peer", "request")
    recent = cmd("requests", "List signed requests and local delivery status, most recent first")
    recent.add_argument("--limit", type=int, default=12)
    receipt = cmd("receipt", "Check a saved acknowledgement offline", "request")
    receipt.add_argument("--export", type=Path, help="Write the signed record to a new private file")
    verify = cmd("check-receipt", "Verify an exported acknowledgement against both pins", "file")
    verify.add_argument("--issuer", required=True)
    verify.add_argument("--request", required=True)
    plan = cmd("plan", "Preview a maximum matching without leasing work", "peer", "topic")
    plan.add_argument("--publisher", required=True)
    plan.add_argument("--kind", required=True, choices=("rank", "squares"))
    plan.add_argument("--mode", required=True, choices=MODES)
    plan.add_argument("--minimum", required=True, type=int)
    plan.add_argument("--device", nargs=2, action="append", required=True, metavar=("KEY", "STEPS"))
    plan.add_argument("--network-kib", type=int, default=8192)
    take = cmd("take", "Pick one matching job from a pinned publisher", "peer", "topic")
    take.add_argument("--publisher", required=True, help="Only consider jobs signed by this key")
    take.add_argument("--kind", required=True, choices=("rank", "squares"))
    take.add_argument("--wait-seconds", type=int, default=0, help="Wait up to ten minutes for one match")
    for run in (cmd("work", "Run one approved job in a closed child", "peer", "job"), take):
        run.add_argument("--mode", choices=MODES, required=True)
        run.add_argument("--minimum", type=int, required=True, help="Minimum accepted price")
        run.add_argument("--limit", type=int, default=0, help="Maximum the requester may owe you after barter")
        limits(run)
        run.add_argument("--network-kib", type=int, default=1024, help="Total application message budget")
    control = cmd("worker", "Set a local worker control or inspect observed status")
    control.add_argument("control", choices=("enable", "disable", "pause", "resume", "cancel", "status"))
    for name, field, help_text in (
        ("result", "job", "Recheck the completed job locally and print a citation"),
        ("open", "root", "Reopen by exact citation at another holder"),
        ("mirror", "root", "Explicitly copy a checked bundle for serving here"),
    ):
        reader = cmd(name, help_text, "peer", field)
        if name == "open":
            reader.add_argument("--also", action="append", default=[], help="Another pinned holder, up to three")
            reader.add_argument("--network-kib", type=int, default=1024)
        reader.add_argument("--export", type=Path, help="Write the verified native bundle to a new directory")
        reader.add_argument("--share", type=Path, help="Write one file for offline rechecking")
        reader.add_argument("--archive", type=Path, help="Save a checked, quarantined artifact in this Pad")
    check = cmd("check", "Check a shared file against its bundle root, offline without an account", "file", "root")
    check.add_argument("--export", type=Path, help="Write the verified native bundle to a new directory")
    verify = cmd("verify", "Recheck a native export and its options offline", "directory", "root")
    verify.add_argument("--share", type=Path, help="Write one file for offline rechecking")
    verify.add_argument("--archive", type=Path, help="Save a checked, quarantined artifact in this Pad")
    saved = cmd("archived", "Recheck a committed local artifact by reference", "directory", "artifact")
    saved.add_argument("--export", type=Path, help="Write the verified native bundle to a new directory")
    saved.add_argument("--share", type=Path, help="Write one file for offline rechecking")


def _spec(ns) -> dict:
    if ns.squares is not None:
        if ns.stop is not None or ns.start != 0:
            raise ValueError("ranks apply only to equality and modular problems")
        return {"kind": "two-squares", "n": ns.squares,
                "question": f"Find natural a <= b with a^2 + b^2 = {ns.squares}"}
    if ns.stop is None:
        raise ValueError("--stop is required for a rank job")
    if ns.mod:
        predicate = {"op": "mod-equals", "modulus": ns.mod[0], "remainder": ns.mod[1]}
        relation = f"n mod {ns.mod[0]} = {ns.mod[1]}"
    else:
        predicate = {"op": "equals", "target": ns.equals}
        relation = f"n = {ns.equals}"
    return {"kind": "compute", "question": f"Least rank satisfying {relation} in the signed interval",
            "domain": [ns.start, ns.stop], "combine": "ordered-cover", "predicate": predicate}


def _report(ns, bundle: Bundle) -> dict:
    report = {"citation": asdict(bundle.citation), "question": decode(bundle.science)["spec"]["question"],
              "output": decode(bundle.answer)["output"], "verified": True}
    if ns.action in ("share", "check", "answer", "solve"):
        # The human question is publisher text. Only the structured predicate is checked.
        report["statement"] = {k: v for k, v in decode(bundle.science)["spec"].items() if k != "question"}
    if getattr(ns, "share", None):
        offline.share(bundle, ns.share)
    if getattr(ns, "export", None):
        bundle.export(ns.export)
    if getattr(ns, "archive", None):
        report["artifact"] = archive(bundle, ns.archive)
    return report


def execute(ns) -> dict:
    if getattr(ns, "cmd", None) == "peershare":
        from .share_cli import handle

        return handle(ns)
    action, home = ns.action, ns.home
    if action == "doctor":
        reasons = holds()
        return {"platform": sys.platform, "runtime": runtime_id(), "clear": not reasons, "holds": list(reasons)}
    if action == "init":
        initialize(home, ns.credits, owner=ns.owner, client_only=ns.client_only)
    if action in ("init", "id"):
        config = identity(home)
        result = {"key": config["owner"], "issuer": config["issuer"], "profile": config["profile"]}
        if action == "init":
            result["credits"] = config["credits"]
        return result
    if action == "serve":
        with exclusive(home, "server"):
            endpoint = Endpoint(home, ns.introduce, expected_head=ns.expected_head)
            with Server(home, ns.host, ns.port, endpoint) as server:
                print(json.dumps({"peer": str(server.link)}), flush=True)
                server.serve_forever()
        return {"stopped": True}
    if action == "worker":
        if identity(home)["profile"] == "service":
            raise ValueError("a service-only profile has no worker")
        controls = Controls(home)
        if ns.control != "status":
            controls.set(ns.control)
        return controls.status()
    if action == "requests":
        return {"requests": Requests(home / "requests").recent(ns.limit)}
    if action == "receipt":
        saved, _, proof = Requests(home / "requests").read(ns.request)
        if proof is None:
            raise ValueError("no confirmed reply recorded")
        checked = check_ack(proof, saved.issuer, ns.request)
        if ns.export:
            create(ns.export, proof)
        return checked
    if action == "check-receipt":
        with Path(ns.file).open("rb") as saved_file:
            return check_ack(saved_file.read(65537), ns.issuer, ns.request)
    if action == "share":
        if (ns.squares is None) != (ns.pair is None):
            raise ValueError("use --pair only with --squares and --rank or --empty for a rank problem")
        bundle = offline.publish(_spec(ns), ns.pair if ns.pair is not None else ns.rank)
        offline.share(bundle, Path(ns.file))
        return _report(ns, bundle)
    if action == "check":
        return _report(ns, offline.check(Path(ns.file), ns.root))
    if action == "verify":
        return _report(ns, Bundle.read(Path(ns.directory), ns.root))
    if action == "archived":
        return _report(ns, reopen(Path(ns.directory), ns.artifact))
    address = Address.parse(ns.peer)
    if action in ("work", "take"):
        caps = Caps(ns.steps, ns.cpu_seconds, ns.memory_mib << 20, ns.wall_seconds, ns.network_kib << 10)
        selector = None
        if action == "take":
            selector = Selection(ns.topic, ns.publisher, principal(load_key(home)), ns.mode, ns.minimum,
                                 runtime_id(), caps.steps, ns.kind)
        return work(Client(address, budget=caps.network_bytes), home, getattr(ns, "job", None), caps,
                    mode=ns.mode, minimum=ns.minimum, limit=ns.limit, selector=selector,
                    wait_seconds=getattr(ns, "wait_seconds", 0))
    if action == "plan":
        devices = tuple((key, int(steps)) for key, steps in ns.device)
        if not 1 <= len(devices) <= MAX_DEVICES or len(dict(devices)) != len(devices):
            raise ValueError("expected 1 to 64 distinct devices")
        runtime = runtime_id()
        selectors = tuple(Selection(ns.topic, ns.publisher, key, ns.mode, ns.minimum,
                                    runtime, steps, ns.kind) for key, steps in devices)
        budget = uint(ns.network_kib, 65536, 1) << 10
        client = Client(address, budget=budget)
        offers = client.catalog(ns.topic)
        slots = inputs(selectors, offers, client.clock())
        plan = allocate_slots(devices, slots)
        return {"advisory": True, "eligible": len(slots), "charged_bytes": budget - client.remaining,
                "assignments": [{"worker": w, "job": j} for w, j in plan.assignments],
                "cover": {"workers": plan.cover_devices, "jobs": plan.cover_jobs}}
    if action == "open" and ns.also:
        budget = uint(ns.network_kib, 65536, 1) << 10
        client = Client(address, budget=budget)
        bundle, used = client.fallback(ns.root, tuple(Address.parse(link) for link in ns.also))
        return {**_report(ns, bundle), "holder": str(used), "charged_bytes": budget - client.remaining}
    if action == "find":
        budget = uint(ns.network_kib, 65536, 1) << 10
        client = Client(address, budget=budget)
        found = discover(client, ns.topic, network=ns.network)
        return {"offers": [{"peer": str(peer), "job": job} for peer, job in found.offers],
                "missed_routes": found.missed, "charged_bytes": budget - client.remaining}
    client = Client(address, budget=uint(ns.network_kib, 65536, 1) << 10) if action == "open" else Client(address)
    if action == "show":
        item = client.order(ns.job)
        return {"job": ns.job, "phase": item.phase, "bundle": item.bundle,
                "publisher": item.terms.order.actor, "expires": item.terms.order.expires,
                **item.terms.order.body()}
    if action in ("result", "open", "mirror"):
        bundle = client.result(ns.job) if action == "result" else client.fetch(ns.root, reverse=True)
        if action == "mirror":
            private(home, directory=True)
            bundle.mirror(home)
        return _report(ns, bundle)
    if action == "announce":
        return client.announce(service_key(home), ns.topic, Address.parse(ns.link), ns.sequence)
    key = load_key(home)
    if action == "balance":
        balance = client.submit(client.prepare(key, "account", {"other": ns.with_peer or principal(key)}))
        if not ns.with_peer:
            return {"credit": balance["credit"], "role": balance["role"]}
        return {**balance, "other": ns.with_peer}
    if action == "retry":
        command, publication, _ = Requests(home / "requests").read(ns.request)
        if command.actor != principal(key) or command.issuer != client.address.key:
            raise ValueError("saved request belongs to a different device or issuer")
        return client.submit(command.raw, save=home / "requests", publication=publication)
    if action == "close-expired":
        closed = []
        for job in client.expired(ns.limit):
            raw = client.prepare(key, "expire", {"job": job})
            closed.append(client.submit(raw, save=home / "requests"))
        return {"closed": closed}
    if action == "allocate":
        raw = client.prepare(key, "allocate", {"person": ns.person, "amount": ns.amount})
    elif action == "allow":
        raw = client.prepare(key, "role", {"person": ns.person, "role": ns.role})
    elif action == "post":
        raw = client.prepare(key, "post", {
            "topic": ns.topic, "mode": ns.mode, "amount": ns.amount, "worker": ns.worker,
            "record": science(key, client.address.key, _spec(ns)),
        }, ns.lifetime)
    else:
        raw = client.prepare(key, action, {"job": ns.job})
    return client.submit(raw, save=home / "requests")


def run(ns) -> int:
    try:
        output = execute(ns)
    except Unconfirmed as error:
        print(json.dumps({"error": str(error), "request": error.request_id}), file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    except (ValueError, OSError, RuntimeError, KeyError, TypeError, sqlite3.Error, Unavailable) as error:
        print(json.dumps({"error": str(error)}), file=sys.stderr)
        return 1
    print(json.dumps(output, sort_keys=True))
    return 0
