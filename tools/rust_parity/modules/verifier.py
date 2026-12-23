"""Ed25519 signatures, and the signed receipts of verifiers."""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from changes import MISSING, Change, changed, pairs, singles
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from curve import ORDER, keys_off_the_usual, odd_signatures
from plain import plain
from popperpad.core import verifier
from popperpad.core import verifier_receipts as reference

ED25519 = reference.ReceiptSignatureAlgorithm.ED25519


def _statement(fields: dict[str, Any]) -> reference.VerifierStatementV1:
    return reference.VerifierStatementV1(**_typed(fields))


def _typed(fields: dict[str, Any]) -> dict[str, Any]:
    roots = {name: tuple(fields[name]) for name in ("input_roots", "output_roots")}
    return {**fields, **roots, "result": reference.VerifierResult(fields["result"])}


def _receipt(fields: dict[str, Any]) -> reference.VerifierReceiptV1:
    return reference.VerifierReceiptV1(
        _statement(fields["statement"]), fields["signer_key_id"], ED25519, bytes.fromhex(fields["signature"])
    )


def _signed_bytes(fields: dict[str, Any]) -> Any:
    statement = _statement(fields)
    return [plain(statement), plain(reference.verifier_statement_json(statement)), reference.verifier_statement_signing_bytes(statement).hex()]


def _admit(fields: dict[str, Any], root: str, binding: dict[str, Any], accepted: dict[str, Any]) -> Any:
    authenticated = reference.AuthenticatedVerifierReceiptV1(_receipt(fields), root)
    return plain(reference.admit_authenticated_verifier_receipt(
        authenticated, binding=reference.TruthReceiptBinding(**_typed(binding)), **{name: tuple(values) for name, values in accepted.items()}
    ))


CALLS = {
    "ed25519_verifier_ref": lambda key: verifier.ed25519_verifier_ref(bytes.fromhex(key)),
    "verify_ed25519_signature": lambda key, signature, message: verifier.verify_ed25519_signature(
        public_key=bytes.fromhex(key), signature=bytes.fromhex(signature), message=bytes.fromhex(message)
    ),
    "verifier_key_ref": lambda key: reference.verifier_key_ref(algorithm=ED25519, public_key=bytes.fromhex(key)),
    "trusted_verifier": lambda key_id, key: plain(reference.TrustedVerifierV1(key_id, ED25519, bytes.fromhex(key))),
    "statement": _signed_bytes,
    "binding": lambda fields: plain(reference.TruthReceiptBinding(**_typed(fields))),
    "verifier_receipt_object": lambda fields: plain(reference.verifier_receipt_object(_receipt(fields))),
    "parse_verifier_receipt_object": lambda raw: plain(reference.parse_verifier_receipt_object(raw)),
    "admit_authenticated_verifier_receipt": _admit,
}

SEED = bytes(range(1, 33))
BINDING_FIELDS = ("claim_ref", "context_ref", "recipe_ref", "evidence_ref", "edge_ref", "input_roots", "result", "output_roots")


def _ref(digit: str) -> str:
    return "sha256:" + digit * 64


def _key(seed: bytes) -> bytes:
    return Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes_raw()


def _signed(statement: dict[str, Any], seed: bytes) -> dict[str, Any]:
    """The fields of a receipt that this key signs."""
    key_id = reference.verifier_key_ref(algorithm=ED25519, public_key=_key(seed))
    statement = {**statement, "verifier_id": key_id}
    message = reference.verifier_statement_signing_bytes(_statement(statement))
    signature = Ed25519PrivateKey.from_private_bytes(seed).sign(message)
    return {"statement": statement, "signer_key_id": key_id, "signature": signature.hex()}


STATEMENT = {
    "claim_ref": _ref("1"), "context_ref": _ref("2"), "recipe_ref": _ref("3"), "evidence_ref": _ref("4"), "edge_ref": _ref("5"),
    "input_roots": [_ref("6"), _ref("7")], "verifier_id": _ref("8"), "verifier_version": "é 1", "result": "supports", "output_roots": [_ref("9")],
    "policy_hash": _ref("a"), "toolchain_hash": _ref("b"),
}
NOT_REFS = ("", "x", _ref("a")[:-1], _ref("a") + "0", _ref("A"), _ref("a") + "\n", _ref("é"))
STATEMENT_REFUSED: tuple[Change, ...] = (
    *((field, "x") for field in ("claim_ref", "context_ref", "recipe_ref", "evidence_ref", "edge_ref", "verifier_id", "policy_hash", "toolchain_hash")),
    ("input_roots", ["x"]), ("input_roots", [_ref("7"), _ref("6")]), ("output_roots", ["x"]), ("output_roots", [_ref("7")] * 2), ("verifier_version", ""),
)
# One change of a stored receipt for every reason to refuse it.
RECEIPT_REFUSED: tuple[Change, ...] = (
    ("schema", MISSING), ("statement", 5), ("statement.edge_ref", MISSING), ("statement.schema", "x"), ("schema", "x"), ("algorithm", "x"),
    ("signature_hex", None), ("signature_hex", "0g" * 64), ("signature_hex", "0" * 126 + " \n"), *((f"statement.{path}", new) for path, new in STATEMENT_REFUSED),
    ("statement.input_roots", {}), ("statement.output_roots", "x"), ("statement.result", "x"), ("signer_key_id", "x"), ("signer_key_id", _ref("c")),
    ("receipt_root", _ref("d")),
)
RECEIPT_OTHERS: tuple[Change, ...] = (
    *((path, 5) for path in ("schema", "receipt_root", "algorithm", "signer_key_id", "signature_hex")),
    *((f"statement.{path}", 5) for path in ("schema", *STATEMENT)),
    *((f"statement.{path}", None) for path in STATEMENT), *((f"statement.{path}", MISSING) for path in STATEMENT),
    *((path, MISSING) for path in ("receipt_root", "algorithm", "signer_key_id", "signature_hex", "statement")),
    ("other", 1), ("statement.other", 1), ("statement.context_ref", ""), ("statement.input_roots", [None]), ("statement.input_roots", []),
    *(("statement.claim_ref", value) for value in NOT_REFS), ("statement.claim_ref", _ref("c")),
    *(("statement.result", value) for value in ("Supports", "it's", "", True, 1.0, [1, "a"], {"a": None}, "\u2028\x00")),
    *(("signature_hex", value) for value in (
        "A" * 128, "a" * 127, "a" * 129, "a" * 126, "é" * 128, "a" * 100 + "é" + "a" * 27, "É" + "a" * 127, "g" + "0" * 127, "0" * 127 + "g",
        " " * 128, "\t\n\v\f\r " + "0" * 122, "0 " * 64, "00 " * 42 + "00", "0" * 127 + " ", "\x1c" + "0" * 127, "\0" * 128, "+1" * 64, "0" * 128,
    )),
)


def signed_receipt() -> Any:
    return _receipt(_signed(STATEMENT, SEED))


def _names(fields: dict[str, Any]) -> dict[str, Any]:
    statement = fields["statement"]
    return {
        "trusted_verifier_ids": [statement["verifier_id"]], "accepted_versions": [statement["verifier_version"]],
        "accepted_policy_hashes": [statement["policy_hash"]], "accepted_toolchain_hashes": [statement["toolchain_hash"]],
    }


def _root(fields: dict[str, Any]) -> str:
    return reference.verifier_receipt_root(_receipt(fields))


def cases() -> Iterator[list[Any]]:
    signed = _signed(STATEMENT, SEED)
    key, message = _key(SEED).hex(), "00ff"
    signature = Ed25519PrivateKey.from_private_bytes(SEED).sign(bytes.fromhex(message)).hex()
    for size in (0, 31, 32, 33):
        for call in ("ed25519_verifier_ref", "verifier_key_ref"):
            yield [f"verifier.{call}", "a5" * size]
    for key_id in (signed["signer_key_id"], verifier.ed25519_verifier_ref(_key(SEED)), "", "x"):
        yield ["verifier.trusted_verifier", key_id, key]
    yield ["verifier.trusted_verifier", signed["signer_key_id"], key[2:]]
    for weak in ("00" * 32, "01" + "00" * 30 + "80"):
        yield ["verifier.trusted_verifier", reference.verifier_key_ref(algorithm=ED25519, public_key=bytes.fromhex(weak)), weak]
        yield ["verifier.trusted_verifier", "x", weak]
    yield from _signature_cases(key, signature, message)
    for fields in (STATEMENT, *singles(STATEMENT, STATEMENT_REFUSED), *pairs(STATEMENT, STATEMENT_REFUSED), *singles(STATEMENT, [
        ("context_ref", None), ("result", "refutes"), ("input_roots", []), *(("evidence_ref", value) for value in NOT_REFS),
    ])):
        yield ["verifier.statement", fields]
        if fields["verifier_version"] and all(fields[name] != "x" for name in ("verifier_id", "policy_hash", "toolchain_hash")):
            yield ["verifier.binding", {name: fields[name] for name in BINDING_FIELDS}]
    refused = (("signer_key_id", "x"), ("signer_key_id", _ref("c")), ("signature", "00" * 63), ("statement.claim_ref", "x"))
    for receipt in (signed, *singles(signed, (*refused, ("signature", "00" * 65), ("signature", ""))), *pairs(signed, refused)):
        yield ["verifier.verifier_receipt_object", receipt]
    raw = plain(reference.verifier_receipt_object(_receipt(signed)))
    for value in (raw, None, 5, "x", [], {}, *singles(raw, (*RECEIPT_REFUSED, *RECEIPT_OTHERS)), *pairs(raw, RECEIPT_REFUSED)):
        yield ["verifier.parse_verifier_receipt_object", value]
    yield from _admission_cases(signed)


def _signature_cases(key: str, signature: str, message: str) -> Iterator[list[Any]]:
    call = "verifier.verify_ed25519_signature"
    for changed_key in ("", key[2:], key + "00"):
        yield [call, changed_key, signature, message]
    for changed_signature in ("", signature[2:], signature + "00"):
        yield [call, key, changed_signature, message]
    for data in (message, "", "00", "00ff00"):
        yield [call, key, signature, data]
    scalar = int.from_bytes(bytes.fromhex(signature[64:]), "little")
    for other in (0, 1, ORDER - 1, ORDER, ORDER + 1, *(scalar + times * ORDER for times in range(1, 16)), scalar | 1 << 253, scalar | 1 << 255, 2**256 - 1):
        if other < 2**256:
            yield [call, key, signature[:64] + other.to_bytes(32, "little").hex(), message]
    for bit in range(0, 768, 7):
        damaged = (int(key + signature, 16) ^ 1 << bit).to_bytes(96, "big").hex()
        yield [call, damaged[:64], damaged[64:], message]
    for odd in keys_off_the_usual():
        for r in (odd, bytes([1]) + bytes(31)):
            yield [call, odd.hex(), r.hex() + "00" * 32, message]
    for odd, odd_signature, odd_message in odd_signatures(SEED, 7):
        yield [call, odd.hex(), odd_signature.hex(), odd_message.hex()]


def _admission_cases(signed: dict[str, Any]) -> Iterator[list[Any]]:
    call = "verifier.admit_authenticated_verifier_receipt"
    root, names = _root(signed), _names(signed)
    binding = {name: signed["statement"][name] for name in BINDING_FIELDS}
    yield [call, signed, root, binding, names]
    for wrong_root in ("x", _ref("c")):
        yield [call, signed, wrong_root, binding, names]
    yield [call, signed, root, binding, {name: ["a", *values, "z"] for name, values in names.items()}]
    everything = {"names": names, "binding": binding}
    other = {"context_ref": None, "input_roots": [], "result": "refutes", "output_roots": [_ref("c")]}
    refused = [*((f"names.{name}", []) for name in names), *((f"binding.{name}", other.get(name, _ref("c"))) for name in BINDING_FIELDS)]
    for case in (*singles(everything, refused), *pairs(everything, refused[:5]), changed(everything, "names.accepted_versions", ["é"])):
        yield [call, signed, root, case["binding"], case["names"]]


SEEDS = tuple(bytes([number]) * 32 for number in range(4))
ODD = [tuple(part.hex() for part in odd) for odd in odd_signatures(SEED, 7)]


def _random_ref(rng: random.Random) -> str:
    return "sha256:" + "".join(rng.choices("0123456789abcdef", k=2)) * 32


def _random_roots(rng: random.Random) -> list[str]:
    return sorted({_random_ref(rng) for _ in range(rng.randrange(4))})


def _random_statement(rng: random.Random) -> dict[str, Any]:
    refs = {name: _random_ref(rng) for name in STATEMENT if name.endswith(("_ref", "_id", "_hash"))}
    return {
        **refs, "context_ref": rng.choice((None, refs["context_ref"])), "input_roots": _random_roots(rng), "output_roots": _random_roots(rng),
        "verifier_version": rng.choice(("1", "é", "a\n\"")), "result": rng.choice(("supports", "refutes")),
    }


DAMAGE = (None, True, 0, 1.5, "", "x", _ref("a"), _ref("A"), [], [_ref("a")], [_ref("b"), _ref("a")], [5], {}, "0" * 128, "0 " * 64, MISSING)


def _random_verification(rng: random.Random) -> list[Any]:
    if rng.random() < 0.3:
        parts = list(rng.choice(ODD))
    else:
        seed, message = rng.choice(SEEDS), rng.randbytes(rng.randrange(200))
        parts = [_key(seed).hex(), Ed25519PrivateKey.from_private_bytes(seed).sign(message).hex(), message.hex()]
    if rng.random() < 0.5:
        at = rng.choice([index for index, part in enumerate(parts) if part])
        size = len(parts[at])
        parts[at] = f"{int(parts[at], 16) ^ 1 << rng.randrange(4 * size):0{size}x}"
    return ["verifier.verify_ed25519_signature", *parts]


def random_call(rng: random.Random) -> list[Any]:
    chance = rng.random()
    if chance < 0.3:
        return _random_verification(rng)
    signed = _signed(_random_statement(rng), rng.choice(SEEDS))
    if chance < 0.6:
        raw = plain(reference.verifier_receipt_object(_receipt(signed)))
        for _ in range(rng.choice((0, 0, 1, 1, 2))):
            inside = rng.random() < 0.7 and isinstance(raw.get("statement"), dict) and raw["statement"]
            place = f"statement.{rng.choice(sorted(raw['statement']))}" if inside else rng.choice(sorted(raw))
            raw = changed(raw, place, rng.choice(DAMAGE))
        return ["verifier.parse_verifier_receipt_object", raw]
    if chance < 0.7:
        name = rng.choice([name for name in STATEMENT if name != "result"])
        value = rng.choice(("", "é", _ref("a"), _ref("b")))
        roots = [*signed["statement"]["input_roots"], value]
        return ["verifier.statement", changed(signed["statement"], name, roots if name.endswith("roots") else value)]
    names, binding = _names(signed), {name: signed["statement"][name] for name in BINDING_FIELDS}
    for name in names:
        extra = [rng.choice(("1", "é", _random_ref(rng))) for _ in range(rng.randrange(3))]
        names[name] = sorted({*extra, *(names[name] if rng.random() < 0.95 else ())})
    if rng.random() < 0.3:
        name = rng.choice(BINDING_FIELDS)
        binding[name] = _random_statement(rng)[name]
    root = _root(signed) if rng.random() < 0.95 else _random_ref(rng)
    return ["verifier.admit_authenticated_verifier_receipt", signed, root, binding, names]
