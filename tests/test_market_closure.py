"""Every state the market can reach stays usable: nothing raises, no money appears or vanishes, and no bounty gets stuck."""

from __future__ import annotations

from dataclasses import replace

import pytest

from popperpad.core.market import (
    AdvanceBounty,
    BountyPhase,
    BountyState,
    CancelBounty,
    MarketPolicy,
    OpenBounty,
    OpenChallenge,
    Payout,
    ResolveChallenge,
    SettleBounty,
    SubmitCandidate,
    VerifySubmission,
    initial_bounty,
    market_state_hash,
)
from popperpad.core.market_invariants import market_state_violations
from popperpad.core.result import Accept, CommittedFailure, Reject
from popperpad.core.values import MAX_ATOMS, MAX_TIME_S, Amount
from test_market_transitions import (
    VERIFIER_REF,
    R,
    apply_market_command,
    opened_state,
    policy,
    submitted_state,
    terms,
    verified_state,
)

SPONSOR, SOLVER, CHALLENGER = "did:example:sponsor", "did:example:refuter", "did:example:challenger"
FREE_CHALLENGES = replace(policy(), minimum_challenge_deposit=Amount(0))
LATE = 10_000


def submit(**changes: object) -> SubmitCandidate:
    base = SubmitCandidate("submit", "s1", SOLVER, R("c"), VERIFIER_REF, (R("e"),), (R("f"),), Amount(100), 500)
    return replace(base, **changes)


def challenge(**changes: object) -> OpenChallenge:
    base = OpenChallenge("challenge", "c1", "submission-1", CHALLENGER, "scope_mutation", (R("e"),), Amount(50), 800)
    return replace(base, **changes)


# Each command can be applied at most once, because its ID is remembered, so the reachable set is finite.
COMMANDS = (
    OpenBounty("open", SPONSOR, Amount(1_000), 100),
    CancelBounty("cancel", SPONSOR, 200),
    submit(),
    submit(command_id="submit-2", submission_id="s2", bond=Amount(150)),
    submit(command_id="submit-enum", submission_id=BountyPhase.OPEN),
    VerifySubmission("accept", "s1", VERIFIER_REF, R("1"), True, 700),
    VerifySubmission("refuse", "s1", VERIFIER_REF, R("1"), False, 700),
    VerifySubmission("accept-2", "s2", VERIFIER_REF, R("1"), True, 700),
    challenge(submission_id="s1"),
    challenge(command_id="challenge-free", challenge_id="c2", submission_id="s1", deposit=Amount(0)),
    ResolveChallenge("uphold", "c1", VERIFIER_REF, R("2"), True, 850),
    ResolveChallenge("dismiss", "c1", VERIFIER_REF, R("2"), False, 850),
    AdvanceBounty("advance", LATE),
    SettleBounty("settle", "tx:1", (Payout(SOLVER, "s1", Amount(1_000)),), LATE),
    SettleBounty("settle-split", "tx:2", (Payout(SOLVER, "s1", Amount(1)), Payout(SOLVER, "s2", Amount(999))), LATE),
)


def held(state: BountyState) -> int:
    bonds = sum(value.bond_locked.atoms for value in state.submissions)
    return state.escrow_locked.atoms + bonds + sum(value.deposit_locked.atoms for value in state.challenges)


@pytest.mark.parametrize("market_policy", [policy(), FREE_CHALLENGES], ids=["deposit", "no minimum deposit"])
def test_every_reachable_state_is_valid_balanced_and_can_finish(market_policy: MarketPolicy) -> None:
    start = initial_bounty(terms())
    seen, queue = {start}, [start]
    while queue:
        state = queue.pop()
        successors = {}
        for command in COMMANDS:
            decision = apply_market_command(state, command, market_policy)
            if isinstance(decision, Reject):
                continue
            assert isinstance(decision, (Accept, CommittedFailure))
            successor = decision.next_state
            assert market_state_violations(successor) == ()
            assert market_state_hash(successor) == decision.receipt.state_hash
            moved = sum(
                effect.amount.atoms if effect.kind.startswith("lock_") else -effect.amount.atoms
                for effect in decision.effects
            )
            assert held(successor) == held(state) + moved
            successors[command.command_id] = successor
        if state.phase is BountyPhase.OPEN and "advance" not in state.processed_command_ids:
            assert "advance" in successors
        for successor in successors.values():
            if successor not in seen:
                seen.add(successor)
                queue.append(successor)
    phases = {state.phase for state in seen}
    assert phases == set(BountyPhase) and len(seen) > 100
    assert all(held(state) == 0 for state in seen if state.phase in (BountyPhase.EXPIRED, BountyPhase.CANCELED, BountyPhase.SETTLED))


def test_a_challenge_always_locks_a_deposit() -> None:
    decision = apply_market_command(verified_state(), challenge(deposit=Amount(0)), FREE_CHALLENGES)
    assert isinstance(decision, Reject) and decision.code == "INSUFFICIENT_AMOUNT"
    assert decision.details["reason"] == "minimum is 1 atoms"


@pytest.mark.parametrize(
    ("state", "command"),
    [
        (opened_state(), submit(submission_id=BountyPhase.OPEN)),
        (opened_state(), submit(submitter_ref=BountyPhase.OPEN)),
        (opened_state(), submit(command_id=BountyPhase.OPEN)),
        (opened_state(), submit(submitter_ref="\ud800")),
        (opened_state(), AdvanceBounty("\ud800", LATE)),
        (opened_state(), AdvanceBounty("late", MAX_TIME_S + 1)),
        (opened_state(), AdvanceBounty("late", 10**5_000)),
        (opened_state(), AdvanceBounty("early", -(10**5_000))),
        (submitted_state(), VerifySubmission("v", "submission-1", "\ud800", R("1"), True, 700)),
        (verified_state(), challenge(challenger_ref="\ud800")),
        (verified_state(), challenge(finding_kind=BountyPhase.OPEN)),
    ],
)
def test_commands_that_cannot_be_committed_are_rejected(state: BountyState, command: object) -> None:
    decision = apply_market_command(state, command, policy())
    assert isinstance(decision, Reject) and decision.code == "INVALID_COMMAND"
    str(decision.details["reason"]).encode("utf-8")


@pytest.mark.parametrize(
    "changes", [{"sponsor_ref": "\ud800"}, {"deadline_epoch_s": 10**5_000}, {"challenge_window_seconds": MAX_TIME_S + 1}]
)
def test_terms_that_cannot_be_committed_are_an_invalid_state(changes: dict[str, object]) -> None:
    state = initial_bounty(replace(terms(), **changes))
    decision = apply_market_command(state, OpenBounty("open", SPONSOR, Amount(1_000), 100), policy())
    assert isinstance(decision, Reject) and decision.code == "INVALID_STATE"


@pytest.mark.parametrize(
    "changes",
    [
        {"treasury_ref": "\ud800"},
        {"version": "\ud800"},
        {"slashable_findings": frozenset({"\ud800"})},
        {"challenge_resolution_seconds": MAX_TIME_S + 1},
    ],
)
def test_a_policy_that_cannot_be_committed_is_rejected(changes: dict[str, object]) -> None:
    decision = apply_market_command(verified_state(), challenge(), replace(policy(), **changes))
    assert isinstance(decision, Reject) and decision.code == "INVALID_POLICY"


def test_amounts_have_a_fixed_limit() -> None:
    assert Amount(MAX_ATOMS).atoms == 2**128 - 1
    with pytest.raises(ValueError, match="below 2\\*\\*128"):
        Amount(MAX_ATOMS + 1)
    with pytest.raises(ValueError, match="below 2\\*\\*128"):
        Amount(MAX_ATOMS).plus(Amount(1))
