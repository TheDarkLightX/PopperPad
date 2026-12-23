"""A verifier receipt counts only for the exact candidate, key, state and policy it was signed for."""

from __future__ import annotations

from dataclasses import replace
from typing import Any

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from popperpad.core.market import (
    BountyPhase,
    BountyState,
    BountyTerms,
    ChallengeState,
    ChallengeStatus,
    ChallengeVerdict,
    ChallengeVerifierStatement,
    MarketDecision,
    MarketEvidence,
    MarketPolicy,
    ResolveChallenge,
    SubmissionState,
    SubmissionStatus,
    SubmissionVerdict,
    SubmissionVerifierStatement,
    VerifierReceipt,
    VerifySubmission,
    apply_market_command,
    market_policy_hash,
    market_state_hash,
    verifier_receipt_ref,
    verifier_statement_signing_bytes,
)
from popperpad.core.result import Accept, Reject
from popperpad.core.values import Amount
from popperpad.core.verifier import ed25519_verifier_ref


def _ref(char: str) -> str:
    return "sha256:" + char * 64


def _public(key: Ed25519PrivateKey) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


KEY, OTHER_KEY, UNKNOWN_KEY = (Ed25519PrivateKey.from_private_bytes(bytes([n]) * 32) for n in (1, 2, 3))
VERIFIER, OTHER_VERIFIER, UNKNOWN_VERIFIER = (ed25519_verifier_ref(_public(k)) for k in (KEY, OTHER_KEY, UNKNOWN_KEY))
POLICY = MarketPolicy(Amount(10), Amount(1), Amount(1), frozenset({"bad", "worse"}))
TERMS = BountyTerms(
    "bounty",
    "sponsor",
    _ref("a"),
    _ref("9"),
    Amount(100),
    Amount(1),
    100,
    20,
    frozenset({_ref("c")}),
    frozenset({VERIFIER, OTHER_VERIFIER}),
)
SUBMISSION = SubmissionState(
    "s0", "worker", _ref("c"), VERIFIER, (_ref("e"),), (_ref("f"),), 10, SubmissionStatus.PENDING, Amount(10), None
)
CHALLENGE = ChallengeState(
    "c0", "s0", "challenger", "bad", (_ref("d"),), 60, ChallengeStatus.OPEN, Amount(5), None
)
SUBMITTED = BountyState(TERMS, BountyPhase.OPEN, Amount(100), (SUBMISSION,), (), (), None, frozenset())
CHALLENGED = replace(
    SUBMITTED,
    submissions=(replace(SUBMISSION, status=SubmissionStatus.VERIFIED, verifier_receipt_ref=_ref("1")),),
    challenges=(CHALLENGE,),
)
SHARED: dict[str, Any] = {
    "policy_hash": market_policy_hash(POLICY),
    "bounty_id": "bounty",
    "claim_ref": _ref("a"),
    "context_ref": _ref("9"),
    "submission_id": "s0",
}
ACCEPTED = SubmissionVerifierStatement(
    pre_state_hash=market_state_hash(SUBMITTED),
    recipe_ref=_ref("c"),
    evidence_refs=(_ref("e"),),
    artifact_refs=(_ref("f"),),
    outcome=SubmissionVerdict.ACCEPTED,
    **SHARED,
)
UPHELD = ChallengeVerifierStatement(
    pre_state_hash=market_state_hash(CHALLENGED),
    challenge_id="c0",
    finding_kind="bad",
    evidence_refs=(_ref("d"),),
    outcome=ChallengeVerdict.UPHELD,
    **SHARED,
)


def _sign(statement: Any, key: Ed25519PrivateKey = KEY) -> VerifierReceipt:
    return VerifierReceipt(statement, _public(key), key.sign(verifier_statement_signing_bytes(statement)))


def _verify(
    *receipts: VerifierReceipt, named: int = 0, verifier: str = VERIFIER, state: BountyState = SUBMITTED
) -> MarketDecision:
    command = VerifySubmission("verify", "s0", verifier, verifier_receipt_ref(receipts[named]), True, 30)
    return apply_market_command(state, command, POLICY, MarketEvidence(receipts))


def _resolve(*receipts: VerifierReceipt, named: int = 0, verifier: str = VERIFIER) -> MarketDecision:
    command = ResolveChallenge("resolve", "c0", verifier, verifier_receipt_ref(receipts[named]), True, 70)
    return apply_market_command(CHALLENGED, command, POLICY, MarketEvidence(receipts))


def _refusal(decision: MarketDecision) -> tuple[str, str, str]:
    assert isinstance(decision, Reject)
    return decision.code, str(decision.details["field"]), str(decision.details["reason"])


NOT_CURRENT = "statement is not bound to the current state, policy, command, and outcome"
WRONG_SIGNER = ("INVALID_EVIDENCE", "verifier_ref", "signing key does not match command")


def test_the_exact_statements_are_accepted() -> None:
    assert isinstance(_verify(_sign(ACCEPTED)), Accept)
    assert isinstance(_resolve(_sign(UPHELD)), Accept)


@pytest.mark.parametrize(
    ("change", "reason"),
    [
        ({"pre_state_hash": _ref("8")}, NOT_CURRENT),
        ({"policy_hash": _ref("8")}, NOT_CURRENT),
        ({"bounty_id": "another"}, NOT_CURRENT),
        ({"claim_ref": _ref("8")}, NOT_CURRENT),
        ({"context_ref": _ref("8")}, NOT_CURRENT),
        ({"context_ref": None}, NOT_CURRENT),
        ({"submission_id": "another"}, NOT_CURRENT),
        ({"outcome": SubmissionVerdict.REJECTED}, NOT_CURRENT),
        ({"recipe_ref": _ref("8")}, "statement is not bound to the exact submission"),
        ({"evidence_refs": ()}, "statement is not bound to the exact submission"),
        ({"evidence_refs": (_ref("8"),)}, "statement is not bound to the exact submission"),
        ({"artifact_refs": ()}, "statement is not bound to the exact submission"),
        ({"artifact_refs": (_ref("8"),)}, "statement is not bound to the exact submission"),
    ],
)
def test_every_field_of_a_submission_statement_is_compared(change: dict[str, Any], reason: str) -> None:
    signed = _sign(replace(ACCEPTED, **change))
    assert _refusal(_verify(signed)) == ("INVALID_EVIDENCE", "verifier_receipt", reason)


@pytest.mark.parametrize(
    ("change", "reason"),
    [
        ({"pre_state_hash": _ref("8")}, NOT_CURRENT),
        ({"policy_hash": _ref("8")}, NOT_CURRENT),
        ({"bounty_id": "another"}, NOT_CURRENT),
        ({"claim_ref": _ref("8")}, NOT_CURRENT),
        ({"context_ref": None}, NOT_CURRENT),
        ({"challenge_id": "another"}, NOT_CURRENT),
        ({"outcome": ChallengeVerdict.REJECTED}, NOT_CURRENT),
        ({"submission_id": "another"}, "statement is not bound to the exact challenge"),
        ({"finding_kind": "worse"}, "statement is not bound to the exact challenge"),
        ({"evidence_refs": (_ref("8"),)}, "statement is not bound to the exact challenge"),
    ],
)
def test_every_field_of_a_challenge_statement_is_compared(change: dict[str, Any], reason: str) -> None:
    signed = _sign(replace(UPHELD, **change))
    assert _refusal(_resolve(signed)) == ("INVALID_EVIDENCE", "verifier_receipt", reason)


def test_a_statement_of_the_other_kind_is_refused() -> None:
    expected = ("INVALID_EVIDENCE", "verifier_receipt", "wrong statement kind")
    assert _refusal(_verify(_sign(UPHELD))) == expected
    assert _refusal(_resolve(_sign(ACCEPTED))) == expected


def test_the_signer_must_be_the_verifier_the_command_and_the_submission_name() -> None:
    # Another accepted verifier signs, and the command names either of the two.
    assert _refusal(_verify(_sign(ACCEPTED, OTHER_KEY))) == WRONG_SIGNER
    assert _refusal(_verify(_sign(ACCEPTED, OTHER_KEY), verifier=OTHER_VERIFIER)) == WRONG_SIGNER
    assert _refusal(_verify(_sign(ACCEPTED), verifier=OTHER_VERIFIER)) == WRONG_SIGNER
    # A challenge may be resolved by any accepted verifier, but it must sign for itself.
    assert _refusal(_resolve(_sign(UPHELD, OTHER_KEY))) == WRONG_SIGNER
    assert isinstance(_resolve(_sign(UPHELD, OTHER_KEY), verifier=OTHER_VERIFIER), Accept)


def test_a_challenge_is_not_resolved_by_a_verifier_outside_the_terms() -> None:
    decision = _resolve(_sign(UPHELD, UNKNOWN_KEY), verifier=UNKNOWN_VERIFIER)
    assert _refusal(decision) == ("POLICY_MISMATCH", "verifier_ref", UNKNOWN_VERIFIER)


def test_a_submission_naming_a_verifier_outside_the_terms_is_not_verified_by_it() -> None:
    # No command leads to this state, but nothing else stops a caller who supplies it.
    state = replace(SUBMITTED, submissions=(replace(SUBMISSION, verifier_ref=UNKNOWN_VERIFIER),))
    signed = _sign(replace(ACCEPTED, pre_state_hash=market_state_hash(state)), UNKNOWN_KEY)
    decision = _verify(signed, verifier=UNKNOWN_VERIFIER, state=state)
    assert _refusal(decision) == ("POLICY_MISMATCH", "verifier_ref", UNKNOWN_VERIFIER)


def test_the_named_receipt_decides_among_several() -> None:
    right, wrong = _sign(ACCEPTED), _sign(replace(ACCEPTED, claim_ref=_ref("8")))
    for receipts, named in (((right, wrong), 0), ((wrong, right), 1)):
        assert isinstance(_verify(*receipts, named=named), Accept)
        assert _refusal(_verify(*receipts, named=1 - named))[2] == NOT_CURRENT


def test_evidence_with_a_repeated_or_badly_signed_receipt_is_refused_as_a_whole() -> None:
    right, other = _sign(ACCEPTED), _sign(replace(ACCEPTED, claim_ref=_ref("8")))
    forged = replace(other, signature=bytes(64))
    code, field, _reason = _refusal(_verify(right, right))
    assert (code, field) == ("INVALID_EVIDENCE", "evidence")
    for receipts, named in (((right, forged), 0), ((forged, right), 1)):
        refusal = _refusal(_verify(*receipts, named=named))
        assert refusal == ("INVALID_EVIDENCE", "evidence", "invalid Ed25519 signature")
