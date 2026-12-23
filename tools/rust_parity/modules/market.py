"""The bounty market: its terms, policies and states, what verifiers sign, and every transition."""

from __future__ import annotations

import random
from collections.abc import Iterator
from copy import deepcopy
from dataclasses import fields, is_dataclass, replace
from functools import cache
from typing import Any, get_args, get_type_hints

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.core import market
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.market_invariants import market_state_violations
from popperpad.core.result import CommittedFailure, Reject
from popperpad.core.values import MAX_ATOMS, MAX_TIME_S, Amount, ClosedStrEnum, FrozenDict, thaw_json
from popperpad.core.verifier import ed25519_verifier_ref, verify_ed25519_signature

COMMANDS = {
    "open_bounty": market.OpenBounty,
    "submit_candidate": market.SubmitCandidate,
    "verify_submission": market.VerifySubmission,
    "open_challenge": market.OpenChallenge,
    "resolve_challenge": market.ResolveChallenge,
    "advance_bounty": market.AdvanceBounty,
    "settle_bounty": market.SettleBounty,
    "cancel_bounty": market.CancelBounty,
}
SUFFIX = {Amount: "_atoms", bytes: "_hex"}
KEYS = [Ed25519PrivateKey.from_private_bytes(bytes([seed] * 32)) for seed in (1, 2)]
PUBLIC_KEYS = [key.public_key().public_bytes_raw() for key in KEYS]
VERIFIERS = [ed25519_verifier_ref(key) for key in PUBLIC_KEYS]


def shown(value: Any) -> Any:
    """A value of the reference as JSON with every field, under the names that its state hash uses."""
    if isinstance(value, Amount):
        return value.atoms
    if isinstance(value, ClosedStrEnum):
        return value.value
    if isinstance(value, bytes):
        return value.hex()
    if isinstance(value, frozenset):
        return sorted(value)
    if isinstance(value, tuple):
        return [shown(child) for child in value]
    if isinstance(value, FrozenDict):
        return thaw_json(value)
    if is_dataclass(value):
        children = {field.name: getattr(value, field.name) for field in fields(value)}
        return {name + SUFFIX.get(type(child), ""): shown(child) for name, child in children.items()}
    return value


@cache
def _hints(kind: type) -> dict[str, Any]:
    return get_type_hints(kind)


def read(kind: Any, data: Any) -> Any:
    """The value that ``shown`` showed. A field that is missing keeps its default."""
    if kind is Amount:
        return Amount(data)
    if kind is bytes:
        return bytes.fromhex(data)
    if kind == market.VerifierStatement:
        kind = get_args(kind)["challenge_id" in data]
    if is_dataclass(kind):
        keys = {name: name + SUFFIX.get(hint, "") for name, hint in _hints(kind).items()}
        return kind(**{name: read(_hints(kind)[name], data[key]) for name, key in keys.items() if key in data})
    if isinstance(data, list):
        items = [read(get_args(kind)[0], item) for item in data]
        return frozenset(items) if str(kind).startswith("frozenset") else tuple(items)
    if isinstance(kind, type) and issubclass(kind, ClosedStrEnum):
        return kind(data)
    return data


def read_command(data: Any) -> Any:
    return read(COMMANDS[data["kind"]], data)


def show_decision(decision: Any) -> Any:
    if isinstance(decision, Reject):
        return {"reject": decision.code, "details": thaw_json(decision.details)}
    failed = isinstance(decision, CommittedFailure)
    return {
        "next_state": shown(decision.next_state),
        "effects": [thaw_json(effect.as_json()) for effect in decision.effects],
        "receipt": shown(decision.receipt),
        "failure": {"reject": decision.code, "details": thaw_json(decision.details)} if failed else None,
    }


def expected_statement(state: Any, command: Any, policy: Any) -> Any:
    """What a verifier has to sign for a verdict, or None when the state does not hold what it is about."""
    if isinstance(command, market.VerifySubmission):
        for submission in state.submissions:
            if submission.submission_id == command.submission_id:
                return market.submission_verifier_statement(state, command, policy, submission)
    if isinstance(command, market.ResolveChallenge):
        for challenge in state.challenges:
            if challenge.challenge_id == command.challenge_id:
                return market.challenge_verifier_statement(state, command, policy, challenge)
    return None


def sign(statement: Any, key: int = 0) -> Any:
    signature = KEYS[key].sign(market.verifier_statement_signing_bytes(statement))
    return market.VerifierReceipt(statement, PUBLIC_KEYS[key], signature)


def attempt(state: Any, command: Any, policy: Any) -> Any:
    """The decision on a command, with a receipt from the first key if it is a verdict."""
    statement = expected_statement(state, command, policy)
    if statement is None:
        return market.apply_market_command(state, command, policy, market.MarketEvidence())
    receipt = sign(statement)
    command = replace(command, verifier_receipt_ref=market.verifier_receipt_ref(receipt))
    return market.apply_market_command(state, command, policy, market.MarketEvidence((receipt,)))


def _terms(data: Any) -> Any:
    return shown(read(market.BountyTerms, data))


def _policy(data: Any) -> Any:
    policy = read(market.MarketPolicy, data)
    return [shown(policy), market.market_policy_hash(policy)]


def _state(data: Any) -> Any:
    state = read(market.BountyState, data)
    violations = market_state_violations(state)
    return [
        market.market_state_hash(state),
        [[thaw_json(violation.as_json()), violation.render()] for violation in violations],
    ]


def _receipt(data: Any) -> Any:
    receipt = read(market.VerifierReceipt, data)
    return [
        thaw_json(market.verifier_receipt_json(receipt)),
        market.verifier_receipt_ref(receipt),
        market.verifier_statement_signing_bytes(receipt.statement).hex(),
        ed25519_verifier_ref(receipt.public_key),
    ]


def _apply(state: Any, command: Any, policy: Any, receipts: Any) -> Any:
    return show_decision(
        market.apply_market_command(
            read(market.BountyState, state),
            read_command(command),
            read(market.MarketPolicy, policy),
            read(market.MarketEvidence, {"verifier_receipts": receipts}),
        )
    )


def _tour(terms: Any, policy: Any, commands: Any, moves: Any) -> Any:
    """Try every command in every state of a tour.

    The tour starts with a new bounty. For each of its states ``moves`` has the numbers of the commands that lead to
    the next states of the tour. The answer has the hash of each state, the outcome of each command in short form, and
    a hash over the complete decisions.
    """
    policy = read(market.MarketPolicy, policy)
    states = [market.initial_bounty(read(market.BountyTerms, terms))]
    answers = []
    for state, onward in zip(states, moves):
        decisions = [attempt(state, read_command(command), policy) for command in commands]
        outcomes = [
            f"{decision.code} {decision.details['field']}"
            if isinstance(decision, Reject)
            else decision.receipt.event_kind
            for decision in decisions
        ]
        everything = canonical_json_bytes([show_decision(decision) for decision in decisions])
        answers.append([market.market_state_hash(state), outcomes, sha256_bytes(everything)])
        states.extend(decisions[number].next_state for number in onward)
    return answers


CALLS = {
    "precedence": lambda: list(market.REJECTION_PRECEDENCE),
    "terms": _terms,
    "policy": _policy,
    "state": _state,
    "receipt": _receipt,
    "apply": _apply,
    "tour": _tour,
    "verify_signature": lambda key, signature, message: verify_ed25519_signature(
        public_key=bytes.fromhex(key), signature=bytes.fromhex(signature), message=bytes.fromhex(message)
    ),
}


def _ref(digit: str) -> str:
    return "sha256:" + digit * 64


TERMS = {
    "bounty_id": "b",
    "sponsor_ref": "sponsor",
    "claim_ref": _ref("a"),
    "context_ref": None,
    "reward_atoms": 10,
    "minimum_submission_bond_atoms": 1,
    "deadline_epoch_s": 100,
    "challenge_window_seconds": 20,
    "accepted_recipe_refs": [_ref("c")],
    "accepted_verifier_refs": VERIFIERS[:1],
}
POLICY = {
    "minimum_bounty_atoms": 10,
    "minimum_submission_bond_atoms": 2,
    "minimum_challenge_deposit_atoms": 3,
    "slashable_findings": ["forged", "scope"],
    "challenge_resolution_seconds": 50,
}


def _command(kind: str, command_id: str, now: int, **others: Any) -> Any:
    return {"kind": kind, "command_id": command_id, "now_epoch_s": now, **others}


def _submit(number: int, bond: int, now: int) -> Any:
    return _command(
        "submit_candidate", f"submit{number}", now, submission_id=f"s{number}", submitter_ref=f"solver{number}",
        recipe_ref=_ref("c"), verifier_ref=VERIFIERS[0], evidence_refs=[_ref("e")],
        artifact_refs=[_ref("f")] * (number - 1), bond_atoms=bond,
    )  # fmt: skip


def _judge(command_id: str, submission_id: str, accepted: bool) -> Any:
    return _command(
        "verify_submission", command_id, 60, submission_id=submission_id, verifier_ref=VERIFIERS[0],
        verifier_receipt_ref=_ref("0"), accepted=accepted,
    )  # fmt: skip


def _challenge(number: int, finding: str, deposit: int, now: int) -> Any:
    return _command(
        "open_challenge", f"challenge{number}", now, challenge_id=f"c{number}", submission_id=f"s{number}",
        challenger_ref=f"critic{number}", finding_kind=finding, evidence_refs=[_ref("d")], deposit_atoms=deposit,
    )  # fmt: skip


def _resolve(command_id: str, challenge_id: str, upheld: bool) -> Any:
    return _command(
        "resolve_challenge", command_id, 130, challenge_id=challenge_id, verifier_ref=VERIFIERS[0],
        verifier_receipt_ref=_ref("0"), upheld=upheld,
    )  # fmt: skip


def _payout(number: int, atoms: int) -> Any:
    return {"recipient_ref": f"solver{number}", "submission_id": f"s{number}", "amount_atoms": atoms}


def _settle(command_id: str, *payouts: Any) -> Any:
    return _command("settle_bounty", command_id, 201, settlement_ref="tx", payouts=list(payouts))


TOUR = [
    _command("open_bounty", "open", 1, sponsor_ref="sponsor", funded_atoms=10),
    _command("cancel_bounty", "cancel", 2, sponsor_ref="sponsor"),
    _submit(1, 5, 30),
    _submit(2, 2, 20),
    _judge("accept1", "s1", True),
    _judge("refuse1", "s1", False),
    _judge("accept2", "s2", True),
    _challenge(1, "scope", 3, 110),
    _challenge(2, "forged", 4, 90),
    _resolve("uphold1", "c1", True),
    _resolve("dismiss1", "c1", False),
    _resolve("uphold2", "c2", True),
    _command("advance_bounty", "advance", 150),
    _command("advance_bounty", "time-out", 200),
    _settle("settle1", _payout(1, 10)),
    _settle("settle2", _payout(2, 10)),
    _settle("split", _payout(2, 4), _payout(1, 6)),
]
NAMED = {command["command_id"]: command for command in TOUR}

# These commands reach 1,810 states. States that no later commands can tell apart belong to one group, and there are
# 196 groups. The moves visit one state of each group: for every state in turn, the commands (in base 17) to follow.
MOVES = """
0 123cd - 345cd 26cd - - 456cd 7cd cd - - 46 8cd - - 67cd 6cd 8cd - - 9ad e e - - 67cd 8cd bcd f f 78cd 9ad e
e 8cd - - bcd f f cd cd e - - 78cd ad - - cd - - cd f f - - 89ad 7bcd efg efg cd cd e - - bcd f f cd f f - - -
- e e - 8ad 7cd - - cd - - - - - - - 9abd cd cd efg - cd efg efg - - - - - - - - e e - cd f f - - - - - - - -
ad cd - - - - - - bcd bcd d efg f f efg efg - - - e e - - - - - - - - - - - - cd - - - cd f f cd efg efg e - -
- - - - - - - - - - - - - - - - - e e - - - - - - - - -
"""


def _scene(command_id: str, *before: str) -> Any:
    """A command that is accepted after some others, with what the receipt of a verdict should say."""
    policy = read(market.MarketPolicy, POLICY)
    state = market.initial_bounty(read(market.BountyTerms, TERMS))
    for name in before:
        state = attempt(state, read_command(NAMED[name]), policy).next_state
    command = NAMED[command_id]
    return {
        "state": shown(state),
        "command": command,
        "policy": POLICY,
        "verdict": command,
        "statement": {},
        "signers": [0],
        "forged": False,
    }


def _edited(scene: Any, *faults: dict[str, Any]) -> Any:
    """The scene with the values at some paths replaced. Where faults replace the same value, the first one counts."""
    scene = deepcopy(scene)
    for fault in reversed(faults):
        for path, value in fault.items():
            *parents, last = [int(part) if part.isdigit() else part for part in path.split(".")]
            target = scene
            for part in parents:
                target = target[part]
            target[last] = deepcopy(value)
    return scene


def _call(scene: Any) -> list[Any]:
    """The call for a scene. A command that names no receipt gets the last one that is signed here."""
    state, policy = read(market.BountyState, scene["state"]), read(market.MarketPolicy, scene["policy"])
    command, receipts = dict(scene["command"]), []
    statement = expected_statement(state, read_command(scene["verdict"]), policy)
    if statement is not None:
        statement = read(market.VerifierStatement, shown(statement) | scene["statement"])
        receipts = [sign(statement, key) for key in scene["signers"]]
        if receipts and command["verifier_receipt_ref"] == _ref("0"):
            command["verifier_receipt_ref"] = market.verifier_receipt_ref(receipts[-1])
        if scene["forged"]:
            receipts.append(replace(receipts[0], signature=receipts[0].signature[:-1] + b"\0"))
    return ["market.apply", scene["state"], command, scene["policy"], shown(tuple(receipts))]


def _faults(command_id: str, *evidence: dict[str, Any]) -> list[dict[str, Any]]:
    """One way to fail each check that all commands share, in their order."""
    return [
        {"state.processed_command_ids": ["not an id"]},
        {"policy.slashable_findings": ["", "scope"]},
        {"command.command_id": "not an id"},
        *evidence,
        {"state.processed_command_ids": [command_id]},
    ]


BY_NOBODY = {"command.verifier_ref": "nobody"}
BY_ANOTHER = {"command.verifier_ref": VERIFIERS[1]}
NAMES_NO_REF = {"command.verifier_receipt_ref": "none"}
NOT_SIGNED = {"signers": []}


def _over(submissions: int, challenges: int) -> dict[str, Any]:
    """The state of an expired bounty that holds so many submissions and challenges."""
    changes: dict[str, Any] = {"state.phase": "expired", "state.escrow_locked_atoms": 0}
    for number in range(submissions):
        changes[f"state.submissions.{number}.bond_locked_atoms"] = 0
    for number in range(challenges):
        changes[f"state.challenges.{number}.status"] = "rejected"
        changes[f"state.challenges.{number}.deposit_locked_atoms"] = 0
    return changes


def _receipt_faults(about: dict[str, Any], other: str, inexact: dict[str, Any]) -> list[dict[str, Any]]:
    """One way to fail each check of a named receipt, in their order."""
    named = {"command.verifier_receipt_ref": _ref("0"), "command.verifier_ref": VERIFIERS[0], **about}
    return [
        {"forged": True},
        {"signers": [1, 1]},
        {"verdict": NAMED[other]},
        {"statement.policy_hash": _ref("9")},
        inexact,
        {"signers": [1], **named},
    ]


def _scenes() -> Iterator[tuple[Any, list[dict[str, Any]], list[dict[str, Any]]]]:
    """For each command: a scene that is accepted, a way to fail each check in order, and other changes."""
    yield (
        _scene("open"),
        [
            *_faults("open"),
            {"state.phase": "open", "state.escrow_locked_atoms": 10},
            {"command.now_epoch_s": 100},
            {"command.sponsor_ref": "other"},
            {"command.funded_atoms": 11},
        ],
        [
            {"command.now_epoch_s": 99},
            {"command.funded_atoms": 9},
            {"policy.minimum_bounty_atoms": 11},
            {"policy.minimum_bounty_atoms": 9, "command.command_id": "x" * 128},
            {"command.command_id": "x" * 129},
            {"state.terms.reward_atoms": MAX_ATOMS, "command.funded_atoms": MAX_ATOMS},
            {
                "state.terms.sponsor_ref": 'a"\\\u0000\u00e9\U0001f600',
                "command.sponsor_ref": 'a"\\\u0000\u00e9\U0001f600',
            },
        ],
    )
    yield (
        _scene("submit2", "open", "submit1"),
        [
            *_faults("submit2", {"command.artifact_refs": [_ref("f"), "none"]}),
            {"command.submission_id": "not an id"},
            {"command.verifier_ref": "none"},
            _over(1, 0),
            {"command.now_epoch_s": 101},
            {"command.submission_id": "s1"},
            {"command.recipe_ref": _ref("9")},
            BY_ANOTHER,
            {"command.evidence_refs": []},
            {"command.bond_atoms": 1},
        ],
        [
            {"command.evidence_refs": ["none"]},
            {"command.submitter_ref": ""},
            {"command.recipe_ref": "none"},
            {"command.now_epoch_s": 100},
            {"state.terms.minimum_submission_bond_atoms": 3},
            {"command.bond_atoms": MAX_ATOMS, "command.artifact_refs": []},
        ],
    )
    about = {"command.submission_id": "s1"}
    yield (
        _scene("accept1", "open", "submit1", "submit2", "accept2", "challenge2"),
        [
            *_faults("accept1", *_receipt_faults(about, "uphold2", {"statement.recipe_ref": _ref("9"), **about})),
            {"command.submission_id": "not an id"},
            NAMES_NO_REF,
            _over(2, 1),
            {"command.now_epoch_s": 121},
            {"command.submission_id": "s9"},
            {"state.submissions.0.status": "verified"},
            BY_ANOTHER,
            NOT_SIGNED,
            {"state.terms.accepted_verifier_refs": VERIFIERS[1:]},
        ],
        [
            *({f"statement.{name}": _ref("9")} for name in ("pre_state_hash", "claim_ref", "context_ref")),
            {"statement.bounty_id": "other"},
            {"statement.submission_id": "s2"},
            {"statement.outcome": "rejected"},
            {"statement.evidence_refs": []},
            {"statement.artifact_refs": [_ref("f")]},
            {"signers": [1], **BY_ANOTHER},
            {"signers": [1, 0]},
            {"signers": [0, 1]},
            {"command.submission_id": "s9"},
            {"command.submission_id": "s9", "statement.submission_id": "s9"},
            {**BY_NOBODY, **NOT_SIGNED},
            {"command.accepted": False, "verdict.accepted": False},
            {"state.terms.context_ref": _ref("b"), "command.now_epoch_s": 120},
            {"state.terms.deadline_epoch_s": MAX_TIME_S, "state.terms.challenge_window_seconds": MAX_TIME_S,
             "command.now_epoch_s": MAX_TIME_S},
        ],
    )  # fmt: skip
    yield (
        _scene("challenge1", "open", "submit1", "submit2", "accept1", "accept2", "challenge2"),
        [
            *_faults("challenge1", {"command.evidence_refs": ["none"]}),
            {"command.submission_id": "not an id"},
            {"command.finding_kind": ""},
            _over(2, 1),
            {"command.now_epoch_s": 121},
            {"command.challenge_id": "c2"},
            {"command.submission_id": "s9"},
            {"state.submissions.0.status": "pending"},
            {"state.challenges.0.submission_id": "s1"},
            {"command.finding_kind": "other"},
            {"command.evidence_refs": []},
            {"command.deposit_atoms": 2},
        ],
        [
            {"command.challenge_id": "not an id"},
            {"command.challenger_ref": ""},
            {"command.now_epoch_s": 120},
            {"policy.minimum_challenge_deposit_atoms": 0, "command.deposit_atoms": 0},
            {"policy.minimum_challenge_deposit_atoms": 0, "command.deposit_atoms": 1},
        ],
    )  # fmt: skip
    about = {"command.challenge_id": "c1"}
    yield (
        _scene("uphold1", "open", "submit1", "submit2", "accept1", "challenge1"),
        [
            *_faults("uphold1", *_receipt_faults(about, "accept2", {"statement.finding_kind": "forged", **about})),
            {"command.challenge_id": "not an id"},
            NAMES_NO_REF,
            _over(2, 1),
            {"command.challenge_id": "c9"},
            {"state.challenges.0.status": "rejected", "state.challenges.0.deposit_locked_atoms": 0},
            {"command.now_epoch_s": 161},
            BY_ANOTHER,
            NOT_SIGNED,
        ],
        [
            *({f"statement.{name}": _ref("9")} for name in ("pre_state_hash", "claim_ref", "context_ref")),
            {"statement.bounty_id": "other"},
            {"statement.challenge_id": "c2"},
            {"statement.outcome": "rejected"},
            {"statement.submission_id": "s2"},
            {"statement.evidence_refs": []},
            {"signers": [1], **BY_ANOTHER},
            {"command.challenge_id": "c9", "statement.challenge_id": "c9"},
            {**BY_NOBODY, **NOT_SIGNED},
            {"command.now_epoch_s": 160},
            {"command.now_epoch_s": 120, "policy.challenge_resolution_seconds": 9},
            {"command.now_epoch_s": 121, "policy.challenge_resolution_seconds": 9},
            {"command.now_epoch_s": MAX_TIME_S, "policy.challenge_resolution_seconds": MAX_TIME_S},
            {"command.upheld": False, "verdict.upheld": False, "policy.treasury_ref": "elsewhere"},
        ],
    )  # fmt: skip
    yield (
        _scene("time-out", "open", "submit1", "submit2", "accept1", "accept2", "challenge1", "challenge2"),
        [
            *_faults("time-out"),
            _over(2, 2),
            {"command.now_epoch_s": 120},
            {"command.now_epoch_s": 160},
        ],
        [
            {"command.now_epoch_s": 161},
            {"state.submissions.0.submitted_at": 20, "state.submissions.0.submission_id": "s10",
             "state.challenges.0.submission_id": "s10"},
            {"state.submissions.0.status": "pending", "state.submissions.1.status": "rejected",
             "state.submissions.1.bond_locked_atoms": 0},
            {"state.terms.deadline_epoch_s": MAX_TIME_S, "state.terms.challenge_window_seconds": 1,
             "command.now_epoch_s": MAX_TIME_S},
            {"state.challenges.1.opened_at": MAX_TIME_S, "command.now_epoch_s": MAX_TIME_S},
        ],
    )  # fmt: skip
    yield (
        _scene("split", "open", "submit1", "submit2", "accept1", "accept2", "advance"),
        [
            *_faults("split"),
            {"command.settlement_ref": ""},
            {"command.payouts": [_payout(2, 4), _payout(1, 6) | {"recipient_ref": ""}]},
            {"state.phase": "open", "state.payable_submission_ids": []},
            {"command.payouts": []},
            {"command.payouts": [_payout(9, 4) | {"recipient_ref": "other"}]},
            {"command.payouts": [_payout(2, 4), _payout(2, 6) | {"recipient_ref": "other"}, _payout(9, 4)]},
            {"command.payouts": [_payout(1, 4) | {"recipient_ref": "solver2"}, _payout(9, 4)]},
            {"command.payouts": [_payout(1, 11)]},
        ],
        [
            {"command.payouts": [_payout(1, 10) | {"submission_id": "not an id"}]},
            {"command.payouts": [_payout(1, 10), _payout(2, 0)]},
            {"command.payouts": [_payout(1, MAX_ATOMS), _payout(2, 11)]},
            {"state.payable_submission_ids": ["s2"]},
            {"state.submissions.0.bond_locked_atoms": 0},
        ],
    )
    yield (
        _scene("cancel", "open"),
        [
            *_faults("cancel"),
            _over(0, 0),
            {"command.now_epoch_s": 100},
            {"state.submissions": [_scene("cancel", "open", "submit1", "refuse1")["state"]["submissions"][0]]},
            {"command.sponsor_ref": "other"},
        ],
        [{"command.now_epoch_s": 99}],
    )


STATUSES = {"p": "pending", "v": "verified", "r": "rejected", "o": "open", "u": "upheld"}


def _spelled(word: str) -> Any:
    """A small state from words such as ``open 1 s1v1,s2p0 c1s1o1 s1 tx``.

    They are the phase, the escrow, submissions with their status and bond, challenges with their submission, status and
    deposit, the payable submissions, and the settlement.
    """
    phase, escrow, submissions, challenges, payable, settlement = word.split()
    lists = [[] if part == "-" else part.split(",") for part in (submissions, challenges, payable)]
    state = {
        "terms": TERMS, "phase": phase, "escrow_locked_atoms": int(escrow), "submissions": [], "challenges": [],
        "payable_submission_ids": lists[2], "settlement_ref": None if settlement == "-" else settlement,
        "processed_command_ids": [],
    }  # fmt: skip
    for text in lists[0]:
        state["submissions"].append({
            "submission_id": text[:2], "submitter_ref": "solver", "recipe_ref": _ref("c"), "verifier_ref": _ref("d"),
            "evidence_refs": [], "artifact_refs": [], "submitted_at": 0, "status": STATUSES[text[2]],
            "bond_locked_atoms": int(text[3]), "verifier_receipt_ref": None,
        })  # fmt: skip
    for text in lists[1]:
        state["challenges"].append({
            "challenge_id": text[:2], "submission_id": text[2:4], "challenger_ref": "critic", "finding_kind": "scope",
            "evidence_refs": [], "opened_at": 0, "status": STATUSES[text[4]], "deposit_locked_atoms": int(text[5]),
            "verifier_receipt_ref": None,
        })  # fmt: skip
    return state


def _constructors() -> Iterator[list[Any]]:
    """Terms and policies: a way to fail each check together with all later ones, and values at the limits."""
    faults = [
        {"bounty_id": "not an id"},
        {"sponsor_ref": ""},
        {"claim_ref": "sha256:" + "A" * 64},
        {"context_ref": "none"},
        {"reward_atoms": 0},
        {"accepted_recipe_refs": [_ref("c"), "none"]},
        {"accepted_verifier_refs": []},
    ]
    limits = {"deadline_epoch_s": MAX_TIME_S, "challenge_window_seconds": MAX_TIME_S, "reward_atoms": MAX_ATOMS}
    for first in range(len(faults)):
        yield ["market.terms", {name: value for fault in [TERMS, *faults[first:]] for name, value in fault.items()}]
    for change in (
        {"accepted_recipe_refs": []},
        {"accepted_verifier_refs": ["none", *VERIFIERS]},
        {"claim_ref": _ref("a") + "\n"},
        {"bounty_id": ""},
        {"bounty_id": "b\n"},
        {"bounty_id": "\u00e9"},
        {"bounty_id": "AZaz09._:/-", "context_ref": _ref("b"), "accepted_verifier_refs": VERIFIERS, **limits},
        {"deadline_epoch_s": 0, "challenge_window_seconds": 0, "minimum_submission_bond_atoms": 0},
    ):
        yield ["market.terms", TERMS | change]
    required = {name: value for name, value in POLICY.items() if name != "challenge_resolution_seconds"}
    for change in (
        {},
        {"version": "", "slashable_findings": [], "treasury_ref": ""},
        {"slashable_findings": [], "treasury_ref": ""},
        {"treasury_ref": ""},
        {"slashable_findings": [""], "minimum_bounty_atoms": MAX_ATOMS, "challenge_resolution_seconds": MAX_TIME_S},
        {"slashable_findings": ["b", "\u00e9", "a", "\U0001f600", "\uffff"], "treasury_ref": "t", "version": "v2"},
    ):
        yield ["market.policy", required | change]


def _states() -> Iterator[list[Any]]:
    """States that break the invariants. Each group of checks only runs if the ones before it found nothing."""
    bad_submission = {
        "submission_id": "not an id", "submitter_ref": "", "recipe_ref": "none", "verifier_ref": "none",
        "evidence_refs": [_ref("e"), "none"], "artifact_refs": ["none"], "verifier_receipt_ref": "none",
    }  # fmt: skip
    bad_challenge = {
        "challenge_id": "not an id", "submission_id": "", "challenger_ref": "", "finding_kind": "",
        "evidence_refs": ["none"], "verifier_receipt_ref": "none",
    }  # fmt: skip
    bad_collections = {
        "payable_submission_ids": ["s1", "not an id"], "settlement_ref": "",
        "processed_command_ids": ["a", "not an id"],
    }  # fmt: skip
    good = _spelled("open 0 s1v0,s2v0 c1s1o0,c2s1o0 - -")
    submissions, challenges = good["submissions"], good["challenges"]
    worst = good | bad_collections | {"submissions": [submissions[0], submissions[1] | bad_submission]}
    yield ["market.state", worst | {"challenges": [challenges[0], challenges[1] | bad_challenge]}]
    yield ["market.state", good | bad_collections | {"challenges": [challenges[0] | bad_challenge, challenges[1]]}]
    yield ["market.state", good | bad_collections]
    for name, value in bad_submission.items():
        yield ["market.state", good | {"submissions": [submissions[0] | {name: value}, submissions[1]]}]
    for name, value in bad_challenge.items():
        yield ["market.state", good | {"challenges": [challenges[0], challenges[1] | {name: value}]}]
    for name, value in bad_collections.items():
        yield ["market.state", good | {name: value}]
    # The third challenge is about the same submission as the second.
    yield ["market.state", _spelled("open 0 s1v0,s2v0 c1s1o0,c2s2o0,c3s2o0 - -")]
    for word in filter(None, SMALL_STATES.splitlines()):
        yield ["market.state", _spelled(word)]


# From a complete set of 181,536 small states. The first group shows each of the 32 checks without each other one, and
# every two that can fail together in their order. The second has a valid state of each phase, and one state for each
# part of the two checks that no activity happened.
SMALL_STATES = """
canceled 0 - c1s1u0 - -
canceled 1 - - - -
canceled 1 - c1s1u0 - -
canceled 1 s1p0,s2r1 c1s1u1 s1,s1 -
canceled 1 s1p1,s1v0 c1s1o1,c2s1o1 s2 tx
canceled 1 s1r0 c1s1o0,c1s2u0 s1 -
draft 0 - c1s1u0 - -
draft 1 - - - -
draft 1 - c1s1u0 - -
draft 1 s1p0 c1s1u1 s1 -
draft 1 s1p0,s1r1 c1s2u0,c2s2u0 s2 tx
draft 1 s1r0 c1s1o0,c1s1o1 s1,s1 -
expired 0 s1v0 c1s1o1,c2s1o1 s1 -
expired 1 - c1s1u1 s1 -
expired 1 s1p0 c1s1o0 s1 -
expired 1 s1p0 c1s1o1,c2s1o1 - -
expired 1 s1r1,s1r1 c1s2u1,c1s1o1 s1,s1 tx
open 0 - - - tx
open 0 - c1s1o0,c1s1o1 s1,s1 tx
open 0 s1p0 - s1 -
open 0 s1p0,s1r1 c1s2u1 s1 tx
open 1 s1p0 - s1 tx
payable 0 - - - -
payable 0 - c1s2u1,c2s1o1 - -
payable 0 s1p0 c1s1o1 s2 -
payable 0 s1p0 c1s1o1,c2s1o1 s1,s1 tx
payable 0 s1p0,s1r1 c1s1o0,c1s1o1 - tx
payable 0 s1r0 - s1 -
payable 1 - - - -
payable 1 s1r0 c1s1o1 s1 -
settled 0 - c1s1o0 - tx
settled 0 s1r0 - s1 -
settled 1 - - s1 -
settled 1 - c1s1u1,c1s2u0 - -
settled 1 s1p0,s1r1 c1s1o0,c2s1o1 - -
settled 1 s1p1 c1s1u0,c1s2u0 s1,s1 -
settled 1 s1r0 - s1 tx

draft 0 - - - -
draft 0 s1v0 - - -
draft 0 - - s1 -
draft 0 - - - tx
open 1 s1p1,s2v1 c1s1u0,c2s2o1 - -
payable 1 s1v1,s2r0 c1s1r0 s1 -
settled 0 s1v0,s2p0 c1s1r0 s1 tx
expired 0 s1p0,s2r0 c1s2u0 - -
canceled 0 - - - -
canceled 0 s1v0 - - -
canceled 0 - - s1 -
canceled 0 - - - tx
"""

# The encodings of the eight points of small order, canonical and not, and two that are no points.
ODD_POINTS = [
    first + middle * 30 + last
    for first, middle, last in (
        ("01", "00", "00"), ("01", "00", "80"), ("ec", "ff", "7f"), ("ec", "ff", "ff"), ("00", "00", "00"),
        ("00", "00", "80"), ("ed", "ff", "7f"), ("ed", "ff", "ff"), ("ee", "ff", "7f"), ("ee", "ff", "ff"),
        ("02", "00", "00"), ("ff", "ff", "ff"),
    )
] + [
    point + last
    for point, signs in (
        ("26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc", ("05", "85")),
        ("c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03", ("7a", "fa")),
    )
    for last in signs
]  # fmt: skip
GROUP_ORDER = 2**252 + 27742317777372353535851937790883648493


def _signatures() -> Iterator[list[Any]]:
    """Signatures at the edges of the rule for keys and signatures that no honest signer makes."""
    key, message = PUBLIC_KEYS[0], b"message"
    signature = KEYS[0].sign(message)
    point, scalar = signature[:32], int.from_bytes(signature[32:], "little")
    yield ["market.verify_signature", key.hex(), signature.hex(), message.hex()]
    yield ["market.verify_signature", key.hex(), signature.hex(), message.hex() + "00"]
    yield ["market.verify_signature", PUBLIC_KEYS[1].hex(), signature.hex(), message.hex()]
    yield ["market.verify_signature", key.hex(), KEYS[0].sign(b"").hex(), ""]
    for other in (scalar + GROUP_ORDER, scalar ^ 1, scalar + 2**253, scalar + 2**255):
        yield ["market.verify_signature", key.hex(), (point + other.to_bytes(32, "little")).hex(), message.hex()]
    for length in (0, 31, 33):
        yield ["market.verify_signature", (key * 2)[:length].hex(), signature.hex(), message.hex()]
    for length in (0, 63, 65):
        yield ["market.verify_signature", key.hex(), (signature * 2)[:length].hex(), message.hex()]
    identity, zero = ODD_POINTS[0], "00" * 32
    for point in ODD_POINTS:
        yield ["market.verify_signature", identity, point + zero, ""]
        for number in range(8):
            yield ["market.verify_signature", point, identity + zero, f"{number:02x}"]
    yield ["market.verify_signature", identity, identity + GROUP_ORDER.to_bytes(32, "little").hex(), ""]


def _receipts() -> Iterator[list[Any]]:
    submission = _call(_scene("accept1", "open", "submit1"))[4][0]
    challenge = _call(_scene("dismiss1", "open", "submit1", "accept1", "challenge1"))[4][0]
    lists = {"evidence_refs": [_ref("2"), _ref("1"), _ref("2")], "context_ref": _ref("b"), "outcome": "rejected"}
    for receipt in (submission, challenge):
        yield ["market.receipt", receipt]
        yield ["market.receipt", receipt | {"signature_hex": "", "statement": receipt["statement"] | lists}]
        yield ["market.receipt", receipt | {"public_key_hex": "00" * 31}]


def cases() -> Iterator[list[Any]]:
    yield ["market.precedence"]
    moves = [[int(digit, 17) for digit in word if digit != "-"] for word in MOVES.split()]
    yield ["market.tour", TERMS, POLICY, TOUR, moves]
    for scene, faults, others in _scenes():
        yield _call(scene)
        for first in range(len(faults)):
            yield _call(_edited(scene, *faults[first:]))
        for change in others:
            yield _call(_edited(scene, change))
    # Submissions of the same moment are paid in the order of their ids, not in the order of the state.
    scene = _scene("time-out", "open", "submit1", "submit2", "accept1", "accept2")
    same_time = [{**submission, "submitted_at": 30} for submission in reversed(scene["state"]["submissions"])]
    yield _call(_edited(scene, {"state.submissions": same_time}))
    yield from _constructors()
    yield from _states()
    yield from _receipts()
    yield from _signatures()


TEXTS = [
    "", "s1", "s2", "s3", "c1", "solver1", "solver2", "sponsor", "scope", "not an id", "a\n", "\u00e9\U0001f600", "\0",
    "x" * 128, "x" * 129, _ref("c"), _ref("c") + "\n", _ref("C"), *VERIFIERS,
]  # fmt: skip
CHOICES = {
    "phase": [phase.value for phase in market.BountyPhase],
    "status": [status.value for status in market.SubmissionStatus],
    "outcome": [verdict.value for verdict in market.SubmissionVerdict],
}
CHALLENGE_CHOICES = {
    "status": [status.value for status in market.ChallengeStatus],
    "outcome": [verdict.value for verdict in market.ChallengeVerdict],
}


def _damaged(rng: random.Random, value: Any, name: str = "", choices: dict[str, list[str]] = CHOICES) -> Any:
    """The value with one part of it changed to something else of the same type."""
    if isinstance(value, dict):
        name = rng.choice([key for key in value if key != "kind"])
        choices = CHOICES | CHALLENGE_CHOICES if "challenge_id" in value else CHOICES
        return value | {name: _damaged(rng, value[name], name, choices)}
    if isinstance(value, list):
        at, action = rng.randrange(len(value) + 1), rng.randrange(4)
        if at == len(value):
            more = [rng.choice(TEXTS)] if name.endswith(("refs", "ids", "findings")) else value[:1]
            return value + more
        changed = {0: [], 1: [value[at]] * 2}.get(action) or [_damaged(rng, value[at], name, choices)] * (action > 0)
        return value[:at] + changed + value[at + 1 :]
    if isinstance(value, bool):
        return not value
    if isinstance(value, int):
        limit = MAX_ATOMS if name.endswith("_atoms") else MAX_TIME_S
        return rng.choice((0, 1, max(value - 1, 0), min(value + 1, limit), limit - 1, limit, rng.randrange(200)))
    if name in choices:
        return rng.choice(choices[name])
    if name.endswith("_hex"):
        data = bytearray.fromhex(value)
        if data and rng.random() < 0.8:
            data[rng.randrange(len(data))] ^= 1 << rng.randrange(8)
        else:
            data = data[1:] if rng.random() < 0.5 else data + b"\0"
        return data.hex()
    if name == "context_ref" and value is not None:
        return rng.choice((None, "none", _ref("9")))
    return rng.choice(TEXTS)


def _random_command(rng: random.Random, state: Any, policy: Any) -> Any:
    """A command that fits the state more often than not."""
    terms, now_open = state["terms"], [it for it in state["challenges"] if it["status"] == "open"]
    deadline = terms["deadline_epoch_s"]
    window = deadline + terms["challenge_window_seconds"]
    pending = [it for it in state["submissions"] if it["status"] == "pending"]
    challenged = {it["submission_id"] for it in now_open}
    free = [it for it in state["submissions"] if it["status"] == "verified" and it["submission_id"] not in challenged]
    fitting = {
        "draft": ["open_bounty"],
        "open": [
            *["submit_candidate"] * (6 if len(state["submissions"]) < 2 else 1),
            *["verify_submission"] * 4 * bool(pending),
            *["open_challenge"] * 3 * bool(free),
            *["resolve_challenge"] * 4 * bool(now_open),
            *["advance_bounty"] * (1 + 3 * bool(free) * (not now_open)),
            *["cancel_bounty"] * (not state["submissions"]),
        ],
        "payable": ["settle_bounty"],
    }.get(state["phase"], [])
    kind = rng.choice(fitting) if fitting and rng.random() < 0.93 else rng.choice(list(COMMANDS))
    verifier = rng.choice(terms["accepted_verifier_refs"]) if rng.random() < 0.95 else rng.choice(VERIFIERS)
    evidence = [_ref(rng.choice("def")) for _ in range(rng.choice((0, 1, 1, 1, 2, 2)))]
    submission = rng.choice(free or state["submissions"] or [{"submission_id": "s1"}])
    challenge = rng.choice(now_open or state["challenges"] or [{"challenge_id": "c1", "opened_at": 0}])
    if kind == "open_bounty":
        now, others = deadline - 1, {"sponsor_ref": terms["sponsor_ref"], "funded_atoms": terms["reward_atoms"]}
    elif kind == "cancel_bounty":
        now, others = deadline - 1, {"sponsor_ref": terms["sponsor_ref"]}
    elif kind == "submit_candidate":
        number, least = (
            rng.randrange(1, 9),
            max(terms["minimum_submission_bond_atoms"], policy["minimum_submission_bond_atoms"]),
        )
        now, others = deadline, {
            "submission_id": f"s{number}", "submitter_ref": f"solver{number}", "verifier_ref": verifier,
            "recipe_ref": rng.choice(terms["accepted_recipe_refs"]), "evidence_refs": evidence,
            "artifact_refs": evidence[1:],
            "bond_atoms": min(least + rng.choice((-1, 0, 0, 0, 5)) * (least > 0), MAX_ATOMS),
        }  # fmt: skip
    elif kind == "verify_submission":
        submission = rng.choice(pending) if pending and rng.random() < 0.95 else submission
        now, others = window, {
            "submission_id": submission["submission_id"], "verifier_ref": submission.get("verifier_ref", verifier),
            "verifier_receipt_ref": _ref("0"), "accepted": rng.random() < 0.8,
        }  # fmt: skip
    elif kind == "open_challenge":
        least = max(policy["minimum_challenge_deposit_atoms"], 1)
        now, others = window, {
            "challenge_id": f"c{rng.randrange(1, 9)}", "submission_id": submission["submission_id"],
            "challenger_ref": "critic", "finding_kind": rng.choice(policy["slashable_findings"]),
            "evidence_refs": evidence, "deposit_atoms": min(least + rng.choice((-1, 0, 0, 0, 5)), MAX_ATOMS),
        }  # fmt: skip
    elif kind == "resolve_challenge":
        now, others = max(window, challenge["opened_at"] + policy["challenge_resolution_seconds"]), {
            "challenge_id": challenge["challenge_id"], "verifier_ref": verifier, "verifier_receipt_ref": _ref("0"),
            "upheld": rng.random() < 0.4,
        }  # fmt: skip
    elif kind == "settle_bounty":
        paid = {it["submission_id"]: it for it in state["submissions"]}
        ids, left, payouts = state["payable_submission_ids"], state["escrow_locked_atoms"], []
        for name in rng.sample(ids, rng.randint(min(len(ids), 1), len(ids))) or ["s1"]:
            atoms = rng.randint(0, left)
            left -= atoms
            recipient = paid.get(name, {"submitter_ref": "solver1"})["submitter_ref"]
            payouts.append({"recipient_ref": recipient, "submission_id": name, "amount_atoms": atoms})
        payouts[-1]["amount_atoms"] += left
        now, others = window, {"settlement_ref": "tx", "payouts": payouts}
    else:
        waits = [it["opened_at"] + policy["challenge_resolution_seconds"] for it in now_open]
        now, others = max([window, *waits]) + rng.choice((1, 1, 1, 2)), {}
        now = now if rng.random() < 0.8 else window
    if kind != "advance_bounty" and rng.random() < 0.4:
        now = rng.choice((now - 1, now + 1, now // 2, rng.randrange(max(now, 1))))
    return _command(kind, f"m{len(state['processed_command_ids'])}", min(max(now, 0), MAX_TIME_S), **others)


def _random_rules(rng: random.Random) -> tuple[Any, Any]:
    """Terms and a policy, usually with small numbers and sometimes with the largest ones."""
    terms = TERMS | {
        "sponsor_ref": rng.choice(("sponsor", "\u00e9\U0001f600\n")),
        "context_ref": rng.choice((None, _ref("b"))),
        "reward_atoms": rng.choice((10, 11, MAX_ATOMS)),
        "minimum_submission_bond_atoms": rng.choice((0, 1, 3)),
        "deadline_epoch_s": rng.choice((3, 100, 100, MAX_TIME_S - 30, MAX_TIME_S)),
        "challenge_window_seconds": rng.choice((0, 20, 20, 40, MAX_TIME_S)),
        "accepted_recipe_refs": rng.choice(([_ref("c")], [_ref("a"), _ref("c")])),
        "accepted_verifier_refs": rng.choice((VERIFIERS[:1], sorted(VERIFIERS))),
    }
    policy = POLICY | {
        "minimum_submission_bond_atoms": rng.choice((0, 2)),
        "minimum_challenge_deposit_atoms": rng.choice((0, 3)),
        "slashable_findings": rng.choice((["scope"], ["forged", "scope"])),
        "treasury_ref": rng.choice(("protocol:treasury", "elsewhere")),
        "challenge_resolution_seconds": rng.choice((0, 50, MAX_TIME_S)),
        "version": rng.choice(("popperpad/market-policy/v1", "v2")),
    }
    return terms, policy


@cache
def _pool() -> list[tuple[Any, Any]]:
    """States that commands have reached, with the policies they were reached under. Always the same ones."""
    rng, pool = random.Random(0), []
    for _ in range(300):
        terms, policy = _random_rules(rng)
        rules = read(market.MarketPolicy, policy)
        state = market.initial_bounty(read(market.BountyTerms, terms))
        for _ in range(20):
            decision = attempt(state, read_command(_random_command(rng, shown(state), policy)), rules)
            if isinstance(decision, Reject):
                continue
            pool.append((shown(state), policy))
            state = decision.next_state
            if state.phase in (market.BountyPhase.SETTLED, market.BountyPhase.EXPIRED, market.BountyPhase.CANCELED):
                break
        pool.append((shown(state), policy))
    return pool


def _random_decision(rng: random.Random, state: Any, policy: Any) -> list[Any]:
    command = _random_command(rng, state, policy)
    if rng.random() < 0.15:
        state = _damaged(rng, state) if rng.random() < 0.8 else _damaged(rng, _damaged(rng, state))
    if rng.random() < 0.05:
        policy = _damaged(rng, policy)
    try:
        verifier = VERIFIERS.index(command.get("verifier_ref", VERIFIERS[0]))
        signers = [verifier] if rng.random() < 0.9 else rng.choice(([], [1 - verifier], [0, 1], [1, 0], [verifier] * 2))
        scene = {"state": state, "command": command, "policy": policy, "verdict": command, "statement": {},
                 "signers": signers, "forged": rng.random() < 0.02}  # fmt: skip
        call = _call(scene)
    except (IndexError, ValueError):  # damaged so that nothing can be signed
        call = ["market.apply", state, command, policy, []]
    for _ in range(rng.choice((0, 0, 0, 0, 0, 0, 1, 1, 2))):
        at = rng.choice((1, 2, 2, 2, 3, 4, 4))
        call[at] = _damaged(rng, call[at])
    return call


def random_call(rng: random.Random) -> list[Any]:
    state, policy = rng.choice(_pool())
    kind = rng.random()
    if kind < 0.75:
        return _random_decision(rng, state, policy)
    if kind < 0.85:
        for _ in range(rng.randrange(4)):
            state = _damaged(rng, state)
        return ["market.state", state]
    if kind < 0.9:
        name, data = rng.choice((("market.terms", state["terms"]), ("market.policy", policy)))
        for _ in range(rng.randrange(3)):
            data = _damaged(rng, data)
        return [name, data]
    receipts = _random_decision(rng, state, policy)[4]
    if receipts and kind < 0.95:
        return ["market.receipt", receipts[0]]
    message = bytes([rng.randrange(256)]) * rng.randrange(4)
    signer = rng.randrange(2)
    data = [PUBLIC_KEYS[signer].hex(), KEYS[signer].sign(message).hex(), message.hex()]
    if rng.random() < 0.3:
        data[:2] = [rng.choice(ODD_POINTS), rng.choice(ODD_POINTS) + "00" * 32]
    if rng.random() < 0.5:
        at = rng.randrange(3)
        data[at] = _damaged(rng, data[at], "_hex")
    return ["market.verify_signature", *data]
