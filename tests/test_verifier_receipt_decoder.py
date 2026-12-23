import pytest

from popperpad.core.result import Reject
from popperpad.core.values import freeze_json, thaw_json
from popperpad.core.verifier_receipts import (
    ReceiptSignatureAlgorithm,
    VerifierReceiptV1,
    VerifierResult,
    VerifierStatementV1,
    parse_verifier_receipt_object,
    verifier_receipt_object,
)


def _ref(digit):
    return "sha256:" + digit * 64


def _receipt(roots=()):
    return VerifierReceiptV1(
        statement=VerifierStatementV1(
            claim_ref=_ref("1"), context_ref=None, recipe_ref=_ref("2"), evidence_ref=_ref("3"), edge_ref=_ref("4"),
            input_roots=roots, verifier_id=_ref("5"), verifier_version="1", result=VerifierResult.SUPPORTS,
            output_roots=roots, policy_hash=_ref("6"), toolchain_hash=_ref("7"),
        ),
        signer_key_id=_ref("5"),
        algorithm=ReceiptSignatureAlgorithm.ED25519,
        signature=bytes(64),
    )


@pytest.mark.parametrize("roots", [(), (_ref("8"),), (_ref("8"), _ref("9"))])
def test_plain_and_frozen_receipts_round_trip(roots):
    receipt = _receipt(roots)
    frozen = verifier_receipt_object(receipt)
    assert parse_verifier_receipt_object(frozen) == receipt
    assert parse_verifier_receipt_object(thaw_json(frozen)) == receipt


@pytest.mark.parametrize("field", ["input_roots", "output_roots"])
@pytest.mark.parametrize("roots, not_an_array", [
    ((), ""),
    ((), {}),
    ((), freeze_json({})),
    ((_ref("8"),), {_ref("8"): 1}),
    ((_ref("8"),), {_ref("8")}),
])
def test_roots_that_are_not_an_array_are_rejected(field, roots, not_an_array):
    # Each of these used to turn into the same tuple of roots, so the receipt root still matched.
    raw = thaw_json(verifier_receipt_object(_receipt(roots)))
    raw["statement"][field] = not_an_array
    decoded = parse_verifier_receipt_object(raw)
    assert isinstance(decoded, Reject)
    assert decoded.code == "INVALID_VERIFIER_RECEIPT"
    assert decoded.details["reason"] == f"{field} must be an array"
