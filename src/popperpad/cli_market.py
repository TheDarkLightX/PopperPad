"""The ``popperpad market`` commands."""
from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path
from typing import Any

from .core.market_events import BountyHistory, locked_atoms, net_positions
from .keys import SigningKey
from .market_book import Market, PostedEvent
from .pad import PopperPad
from .refs import ValidationError, require


def configure_market(p: argparse.ArgumentParser) -> None:
    sub = p.add_subparsers(dest="market_cmd", required=True)

    def command(name: str, help_: str, *, key: bool = True, bounty: bool = True) -> argparse.ArgumentParser:
        parser = sub.add_parser(name, help=help_, description=help_)
        parser.add_argument("--pad", default=argparse.SUPPRESS, help="Pad directory (default: popperpad_data)")
        if key:
            parser.add_argument("--key", required=True, help="Path to your Ed25519 private key (PEM)")
        if bounty:
            parser.add_argument("bounty_ref", help="Bounty ref (sha256:<64hex>)")
        return parser

    command("keygen", "Create a signing key", key=False, bounty=False).add_argument("--out", required=True)
    command("account", "Print the account a key controls", bounty=False)
    command("open", "Offer a bounty and sign its opening", bounty=False).add_argument(
        "--bounty", required=True, help="Path to a popperpad/market/bounty/v1 object (or '-' for stdin)"
    )

    submit = command("submit", "Hand in evidence for a bounty")
    submit.add_argument("--recipe", required=True, help="Accepted recipe ref")
    submit.add_argument("--verifier", required=True, help="Accepted verifier account that should judge it")
    submit.add_argument("--evidence", action="append", required=True, help="Evidence ref; repeatable")
    submit.add_argument("--artifact", action="append", default=[], help="Artifact ref; repeatable")
    submit.add_argument("--bond", type=int, required=True, help="Bond in atoms")
    submit.add_argument("--id", default=None, help="Submission id (default: s1, s2, ...)")

    verify = command("verify", "Judge a submission as an accepted verifier")
    verify.add_argument("submission_id")
    _verdict(verify, "accept", "reject")

    challenge = command("challenge", "Dispute a verified submission")
    challenge.add_argument("submission_id")
    challenge.add_argument("--finding", required=True, help="Finding kind listed in the bounty's policy")
    challenge.add_argument("--evidence", action="append", required=True, help="Evidence ref; repeatable")
    challenge.add_argument("--deposit", type=int, required=True, help="Deposit in atoms")
    challenge.add_argument("--id", default=None, help="Challenge id (default: c1, c2, ...)")

    resolve = command("resolve", "Judge a challenge as an accepted verifier")
    resolve.add_argument("challenge_id")
    _verdict(resolve, "uphold", "reject")

    command("advance", "Close the challenge window once it has passed")
    command("settle", "Pay the first valid submission and return the bonds")
    command("cancel", "Withdraw your bounty before anyone has worked on it")
    show = command("show", "Show one bounty, or all of them", key=False, bounty=False)
    show.add_argument("bounty_ref", nargs="?", default=None, help="Bounty ref (sha256:<64hex>)")


def _verdict(p: argparse.ArgumentParser, yes: str, no: str) -> None:
    choice = p.add_mutually_exclusive_group(required=True)
    choice.add_argument(f"--{yes}", dest="verdict", action="store_true")
    choice.add_argument(f"--{no}", dest="verdict", action="store_false")


def run_market(pad: PopperPad, ns: argparse.Namespace) -> int:
    try:
        result = _run(Market(pad), ns)
    except (ValueError, OSError) as exc:
        result = {"ok": False, "error": str(exc)}
    sys.stdout.write(json.dumps(result, sort_keys=True, indent=2) + "\n")
    return 0 if result["ok"] else 1


def _run(market: Market, ns: argparse.Namespace) -> dict[str, Any]:
    name = ns.market_cmd
    if name == "keygen":
        return _account(SigningKey.create(Path(ns.out)))
    if name == "show":
        require(market.pad.log.path.exists(), f"there is no pad at {market.pad.root}")
        recorded = market.recorded()
        chosen = [*recorded.bounties] if ns.bounty_ref is None else [ns.bounty_ref]
        return {
            "ok": True,
            "bounties": [
                {**bounty_summary(recorded.history(ref)), "untried_events": list(recorded.untried(ref))} for ref in chosen
            ],
            "unreadable": recorded.unreadable,
        }
    key = SigningKey.load(Path(ns.key))
    if name == "account":
        return _account(key)
    if name == "open":
        data = sys.stdin.buffer.read() if ns.bounty == "-" else Path(ns.bounty).read_bytes()
        try:
            terms = json.loads(data)
        except (ValueError, RecursionError) as exc:
            raise ValidationError(f"{ns.bounty} is not JSON: {exc}") from exc
        return _posted(market.open(terms, key))
    return _posted(market.post(ns.bounty_ref, _action(market, ns), key))


def _account(key: SigningKey) -> dict[str, Any]:
    return {"ok": True, "account_ref": key.ref, "public_key_hex": key.public_bytes.hex()}


def _action(market: Market, ns: argparse.Namespace) -> dict[str, Any]:
    name = ns.market_cmd
    if name == "submit":
        count = len(market.history(ns.bounty_ref).book.state.submissions)
        return {
            "kind": name,
            "submission_id": ns.id or f"s{count + 1}",
            "recipe_ref": ns.recipe,
            "verifier_ref": ns.verifier,
            "evidence_refs": sorted(set(ns.evidence)),
            "artifact_refs": sorted(set(ns.artifact)),
            "bond_atoms": ns.bond,
        }
    if name == "verify":
        return {"kind": name, "submission_id": ns.submission_id, "accepted": ns.verdict}
    if name == "challenge":
        count = len(market.history(ns.bounty_ref).book.state.challenges)
        return {
            "kind": name,
            "challenge_id": ns.id or f"c{count + 1}",
            "submission_id": ns.submission_id,
            "finding_kind": ns.finding,
            "evidence_refs": sorted(set(ns.evidence)),
            "deposit_atoms": ns.deposit,
        }
    if name == "resolve":
        return {"kind": name, "challenge_id": ns.challenge_id, "upheld": ns.verdict}
    return {"kind": name}


def _posted(posted: PostedEvent) -> dict[str, Any]:
    return {
        "ok": True,
        "event_ref": posted.event_ref,
        "record_hash": posted.record_hash,
        "outcome": posted.failure_code or "accepted",
        "bounty": bounty_summary(posted.history),
    }


def bounty_summary(history: BountyHistory) -> dict[str, Any]:
    book = history.book
    terms, policy, state = book.bounty.terms, book.bounty.policy, book.state
    challenges_until = terms.deadline_epoch_s + terms.challenge_window_seconds
    return {
        "bounty_ref": book.bounty_ref,
        "bounty_id": terms.bounty_id,
        "phase": state.phase.value,
        "asset": book.bounty.asset,
        "sponsor_ref": terms.sponsor_ref,
        "treasury_ref": policy.treasury_ref,
        "claim_ref": terms.claim_ref,
        "reward_atoms": max(terms.reward.atoms, policy.minimum_bounty.atoms),
        "minimum_submission_bond_atoms": max(
            terms.minimum_submission_bond.atoms, policy.minimum_submission_bond.atoms
        ),
        # The rules refuse a challenge that risks nothing.
        "minimum_challenge_deposit_atoms": max(policy.minimum_challenge_deposit.atoms, 1),
        "deadline_epoch_s": terms.deadline_epoch_s,
        "challenges_until_epoch_s": challenges_until,
        "head_ref": book.head_ref,
        "last_event_epoch_s": book.last_time,
        "last_event_is_in_the_future": book.last_time > int(time.time()),
        "events": list(history.applied),
        "refused_events": [
            {"event_ref": refused.event_ref, "code": refused.reason.code}
            for refused in history.refused
            if refused.event_ref not in history.applied  # It can count once it is recorded again.
        ],
        "submissions": [
            {"submission_id": s.submission_id, "submitter_ref": s.submitter_ref, "status": s.status.value}
            for s in state.submissions
        ],
        "challenges": [
            {
                "challenge_id": c.challenge_id,
                "submission_id": c.submission_id,
                "status": c.status.value,
                "judge_by_epoch_s": max(challenges_until, c.opened_at + policy.challenge_resolution_seconds),
            }
            for c in state.challenges
        ],
        "locked_atoms": locked_atoms(state),
        "net_atoms": dict(net_positions(book.effects)),
    }
