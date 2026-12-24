"""Transitions that walk every challenge or submission, checked on states with several of each."""

from __future__ import annotations

from dataclasses import replace

import pytest

from popperpad.core.market import (
    AdvanceBounty,
    BountyPhase,
    BountyState,
    BountyTerms,
    ChallengeState,
    ChallengeStatus,
    MarketDecision,
    MarketEvidence,
    MarketPolicy,
    Payout,
    SettleBounty,
    SubmissionState,
    SubmissionStatus,
    apply_market_command,
)
from popperpad.core.result import Accept, Reject
from popperpad.core.values import Amount


def _ref(char: str) -> str:
    return "sha256:" + char * 64


POLICY = MarketPolicy(Amount(10), Amount(1), Amount(1), frozenset({"bad"}), challenge_resolution_seconds=50)
TERMS = BountyTerms(
    "bounty", "sponsor", _ref("a"), None, Amount(100), Amount(1), 100, 20, frozenset({_ref("c")}), frozenset({_ref("b")})
)


def _submission(index: int, status: SubmissionStatus) -> SubmissionState:
    bond = Amount.zero() if status is SubmissionStatus.REJECTED else Amount(10 + index)
    receipt = None if status is SubmissionStatus.PENDING else _ref("1")
    return SubmissionState(
        f"s{index}", f"who{index}", _ref("c"), _ref("b"), (_ref("e"),), (), 10 + index, status, bond, receipt
    )


def _challenge(index: int, status: ChallengeStatus, opened_at: int) -> ChallengeState:
    is_open = status is ChallengeStatus.OPEN
    return ChallengeState(
        f"c{index}",
        f"s{index}",
        f"challenger{index}",
        "bad",
        (_ref("d"),),
        opened_at,
        status,
        Amount(index + 1) if is_open else Amount.zero(),
        None if is_open else _ref("2"),
    )


def _state(submissions: tuple[SubmissionState, ...], challenges: tuple[ChallengeState, ...] = ()) -> BountyState:
    return BountyState(TERMS, BountyPhase.OPEN, Amount(100), submissions, challenges, (), None, frozenset())


def _apply(state: BountyState, command: AdvanceBounty | SettleBounty) -> MarketDecision:
    return apply_market_command(state, command, POLICY, MarketEvidence())


OPEN, UPHELD, REJECTED = ChallengeStatus.OPEN, ChallengeStatus.UPHELD, ChallengeStatus.REJECTED
VERIFIED = SubmissionStatus.VERIFIED


def _challenged(challenges: tuple[ChallengeState, ...]) -> BountyState:
    """One challenge per submission, since a submission can only have one open challenge."""

    submissions = tuple(
        _submission(index, SubmissionStatus.REJECTED if challenge.status is UPHELD else VERIFIED)
        for index, challenge in enumerate(challenges)
    )
    return _state(submissions, challenges)


@pytest.mark.parametrize(
    "statuses",
    [(OPEN, REJECTED, OPEN, UPHELD, OPEN), (REJECTED, OPEN, OPEN, OPEN), (UPHELD, OPEN, REJECTED, OPEN)],
)
def test_advance_times_out_every_open_challenge_in_place(statuses: tuple[ChallengeStatus, ...]) -> None:
    challenges = tuple(_challenge(index, status, 60 + index) for index, status in enumerate(statuses))
    state = _challenged(challenges)

    decision = _apply(state, AdvanceBounty("advance", 1_000))

    assert isinstance(decision, Accept)
    assert decision.next_state.challenges == tuple(
        replace(challenge, status=REJECTED, deposit_locked=Amount.zero()) if challenge.status is OPEN else challenge
        for challenge in challenges
    )
    slashed = [effect for effect in decision.effects if effect.kind == "slash_challenge_deposit"]
    timed_out = [challenge for challenge in challenges if challenge.status is OPEN]
    assert [(effect.subject_ref, effect.amount) for effect in slashed] == [
        (challenge.challenge_id, challenge.deposit_locked) for challenge in timed_out
    ]


def test_one_challenge_still_in_time_stops_the_whole_advance() -> None:
    challenges = (_challenge(0, OPEN, 60), _challenge(1, REJECTED, 61), _challenge(2, OPEN, 119))
    state = _challenged(challenges)

    outcomes = [_apply(state, AdvanceBounty("advance", now)) for now in range(121, 400)]
    first_accept = next(index for index, decision in enumerate(outcomes) if isinstance(decision, Accept))

    last_deadline = challenges[2].opened_at + POLICY.challenge_resolution_seconds
    assert 121 + first_accept == last_deadline + 1
    assert all(isinstance(decision, Reject) for decision in outcomes[:first_accept])
    assert all(isinstance(decision, Accept) for decision in outcomes[first_accept:])


def test_settlement_pays_only_payable_submissions_among_many() -> None:
    submissions = (
        _submission(0, VERIFIED),
        _submission(1, SubmissionStatus.REJECTED),
        _submission(2, VERIFIED),
        _submission(3, SubmissionStatus.PENDING),
        _submission(4, VERIFIED),
    )
    advanced = _apply(_state(submissions), AdvanceBounty("advance", 1_000))
    assert isinstance(advanced, Accept)
    payable = advanced.next_state
    assert payable.payable_submission_ids == ("s0", "s2", "s4")

    def settle(*shares: tuple[int, int]) -> MarketDecision:
        payouts = tuple(Payout(f"who{index}", f"s{index}", Amount(atoms)) for index, atoms in shares)
        return _apply(payable, SettleBounty("settle", "tx", payouts, 1_001))

    settled = settle((4, 50), (0, 30), (2, 20))
    assert isinstance(settled, Accept)
    paid = [(effect.account_ref, effect.amount.atoms) for effect in settled.effects if effect.kind == "payout"]
    assert sorted(paid) == [("who0", 30), ("who2", 20), ("who4", 50)]
    for shares in (((1, 100),), ((3, 100),), ((0, 50), (3, 50)), ((0, 50), (9, 50))):
        assert isinstance(settle(*shares), Reject), shares
