"""Whether one signed bundle may enter a pad under the local trust policy."""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from changes import MISSING, Change, changed, pairs, singles
from plain import plain
from popperpad.core import imports as reference
from popperpad.core.verifier_receipts import ReceiptSignatureAlgorithm, TrustedVerifierV1, verifier_key_ref

ED25519 = reference.SignatureAlgorithm.ED25519
RECEIPT_ED25519 = ReceiptSignatureAlgorithm.ED25519


def _policy(given: dict[str, Any]) -> reference.TrustPolicy:
    """The settings that are not given keep their defaults."""
    fields = {name: tuple(value) if isinstance(value, list) else value for name, value in given.items()}
    if "trusted_signers" in fields:
        fields["trusted_signers"] = tuple(reference.TrustedSigner(_signer(key), ED25519, bytes.fromhex(key)) for key in fields["trusted_signers"])
    if "trusted_verifiers" in fields:
        fields["trusted_verifiers"] = tuple(
            TrustedVerifierV1(_verifier(key), RECEIPT_ED25519, bytes.fromhex(key)) for key in fields["trusted_verifiers"]
        )
    if "truth_mode" in fields:
        fields["truth_mode"] = reference.ImportTruthMode(fields["truth_mode"])
    return reference.TrustPolicy(**fields)


def _signer(key: str) -> str:
    return reference.bundle_signer_ref(algorithm=ED25519, public_key=bytes.fromhex(key))


def _verifier(key: str) -> str:
    return verifier_key_ref(algorithm=RECEIPT_ED25519, public_key=bytes.fromhex(key))


def _signatures(fields: dict[str, Any]) -> reference.AuthenticatedBundleSignatures:
    return reference.AuthenticatedBundleSignatures(fields["unsigned_bundle_root"], tuple(fields["signer_key_ids"]))


def _provenance(fields: dict[str, Any]) -> reference.VerifiedImportProvenance:
    return reference.VerifiedImportProvenance(**{name: tuple(values) for name, values in fields.items()})


def _shown_policy(given: dict[str, Any]) -> Any:
    policy = _policy(given)
    return [plain(policy), policy.hash()]


def _admit(bundle: dict[str, Any], given: dict[str, Any]) -> Any:
    typed = {
        "authenticated_signatures": _signatures(bundle["authenticated_signatures"]),
        "previous_bundle_refs": tuple(bundle["previous_bundle_refs"]),
        "provenance": _provenance(bundle["provenance"]),
    }
    return plain(reference.admit_bundle_import(**{**bundle, **typed}, policy=_policy(given)))


CALLS = {
    "bundle_signer_ref": _signer,
    "bundle_signature_message": lambda root: reference.bundle_signature_message(root).hex(),
    "trusted_signer": lambda key_id, key: plain(reference.TrustedSigner(key_id, ED25519, bytes.fromhex(key))),
    "bundle_signature": lambda key_id, signature: plain(reference.BundleSignature(key_id, ED25519, bytes.fromhex(signature))),
    "authenticated_bundle_signatures": lambda fields: plain(_signatures(fields)),
    "verified_import_provenance": lambda fields: plain(_provenance(fields)),
    "trust_policy": _shown_policy,
    "admit_bundle_import": _admit,
}


def _ref(digit: str) -> str:
    return "sha256:" + digit * 64


NOT_REFS = ("", "x", _ref("a")[:-1], _ref("a") + "0", _ref("A"), _ref("a") + "\n", _ref("é"))
# Every spelling of the eight points of small order, and keys one bit away from some of them.
KEYS_OF_NOBODY = [
    f"{first}{middle}{last ^ sign:02x}"
    for first, middle, last in (
        ("01", "00" * 30, 0), ("ec", "ff" * 30, 0x7F), ("00", "00" * 30, 0), ("ed", "ff" * 30, 0x7F), ("ee", "ff" * 30, 0x7F),
        ("26", "e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc", 0x05),
        ("c7", "176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03", 0x7A),
        ("02", "00" * 30, 0), ("ef", "ff" * 30, 0x7F), ("01", "00" * 29 + "01", 0), ("00", "00" * 30, 0x40),
    )
    for sign in (0, 0x80)
]
UNSORTED = [_ref("7"), _ref("6")]
SIGNERS = sorted((f"{number:02x}" * 32 for number in range(2, 8)), key=_signer)
VERIFIERS = sorted((f"{number:02x}" * 32 for number in range(2, 8)), key=_verifier)
POLICY = {
    "require_signatures": True, "require_bundle_root_match": True, "expected_bundle_root": _ref("1"),
    "expected_previous_bundle_refs": [_ref("4"), _ref("5")], "trusted_signers": SIGNERS[:3], "minimum_signatures": 2, "accept_adapters": ["a", "é"],
    "require_anchors": ["b", "c"], "trusted_verifiers": VERIFIERS[:2], "accept_verifier_versions": ["1", "2"],
    "accept_receipt_policy_hashes": [_ref("6")], "accept_toolchain_hashes": [_ref("7"), _ref("8")], "truth_mode": "trusted_receipt",
}
BUNDLE = {
    "bundle_root": _ref("1"), "unsigned_bundle_root": _ref("2"), "content_root": _ref("3"),
    "authenticated_signatures": {"unsigned_bundle_root": _ref("2"), "signer_key_ids": [_signer(key) for key in SIGNERS[1:3]]},
    "previous_bundle_refs": [_ref("4"), _ref("5")],
    "provenance": {"storage_adapters": ["é"], "anchor_adapters": ["b", "bb", "c"], "receipt_refs": [_ref("9")]},
}
# One change for every reason to refuse a policy, and then one for every reason to refuse a bundle.
POLICY_REFUSED: tuple[Change, ...] = (
    ("expected_bundle_root", "x"), ("expected_previous_bundle_refs", ["x"]), ("expected_previous_bundle_refs", UNSORTED),
    ("trusted_signers", SIGNERS[1::-1]), ("minimum_signatures", 0), ("accept_adapters", [""]), ("accept_adapters", ["b", "a"]),
    ("require_anchors", [""]), ("require_anchors", ["a", "a"]), ("trusted_verifiers", VERIFIERS[:1] * 2), ("accept_verifier_versions", ["a", ""]),
    ("accept_verifier_versions", ["é", "z"]), ("accept_receipt_policy_hashes", ["x"]), ("accept_receipt_policy_hashes", UNSORTED),
    ("accept_toolchain_hashes", [""]), ("accept_toolchain_hashes", UNSORTED), ("require_signatures", False), ("trusted_verifiers", []),
    ("accept_verifier_versions", []), ("accept_receipt_policy_hashes", []), ("accept_toolchain_hashes", []),
)
POLICY_OTHERS: tuple[Change, ...] = (
    *((name, MISSING) for name in POLICY), ("expected_bundle_root", None), ("expected_previous_bundle_refs", None),
    ("expected_previous_bundle_refs", []), ("trusted_signers", []), ("minimum_signatures", 2**64), ("minimum_signatures", -1), ("accept_adapters", []),
    ("require_anchors", []), ("require_bundle_root_match", False), *(("expected_bundle_root", value) for value in NOT_REFS),
)
BUNDLE_REFUSED: tuple[Change, ...] = (
    ("bundle.bundle_root", "x"), ("bundle.unsigned_bundle_root", ""), ("bundle.content_root", "é"), ("bundle.previous_bundle_refs", ["x"]),
    ("bundle.previous_bundle_refs", UNSORTED), ("policy.expected_bundle_root", None), ("policy.expected_bundle_root", _ref("c")),
    ("bundle.authenticated_signatures.unsigned_bundle_root", _ref("c")), ("policy.expected_previous_bundle_refs", []),
    ("policy.trusted_signers", SIGNERS[2:4]), ("policy.minimum_signatures", 3), ("bundle.provenance.storage_adapters", []),
    ("bundle.provenance.storage_adapters", ["a", "b", "c"]), ("bundle.provenance.anchor_adapters", ["c"]),
)
BUNDLE_OTHERS: tuple[Change, ...] = (
    *((f"bundle.{name}", value) for name in ("bundle_root", "unsigned_bundle_root", "content_root") for value in NOT_REFS),
    ("bundle.previous_bundle_refs", []), ("bundle.previous_bundle_refs", [_ref("4")]), ("bundle.previous_bundle_refs", [_ref("4")] * 2),
    ("policy.trusted_signers", []), ("bundle.authenticated_signatures.signer_key_ids", []),
    ("bundle.authenticated_signatures.signer_key_ids", [_signer(key) for key in SIGNERS[:3]]), ("bundle.provenance.anchor_adapters", []),
    ("bundle.provenance", {"storage_adapters": ["a"], "anchor_adapters": ["b", "c"], "receipt_refs": []}),
    ("policy.accept_adapters", []), ("policy.require_anchors", []), ("policy.expected_previous_bundle_refs", None), ("policy.truth_mode", "quarantined"),
    ("policy.accept_toolchain_hashes", UNSORTED),
)
# Settings that switch off the check of the change beside them.
SWITCHED_OFF: tuple[tuple[Change, Change], ...] = (
    (("policy.require_bundle_root_match", False), ("policy.expected_bundle_root", None)),
    (("policy.require_bundle_root_match", False), ("policy.expected_bundle_root", _ref("c"))),
    (("policy.expected_previous_bundle_refs", None), ("bundle.previous_bundle_refs", [])),
    (("policy.accept_adapters", []), ("bundle.provenance.storage_adapters", [])),
    (("policy.require_anchors", []), ("bundle.provenance.anchor_adapters", [])),
)


def cases() -> Iterator[list[Any]]:
    for size in (0, 31, 32, 33):
        yield ["imports.bundle_signer_ref", "a5" * size]
        yield ["imports.trusted_signer", _signer(SIGNERS[0]), SIGNERS[0][:2] * size]
        for key_id in (_ref("1"), "x"):
            yield ["imports.bundle_signature", key_id, "5a" * 2 * size]
    for key_id in (_verifier(SIGNERS[0]), "", _ref("1")):
        yield ["imports.trusted_signer", key_id, SIGNERS[0]]
    for key in KEYS_OF_NOBODY:
        yield ["imports.trusted_signer", _signer(key), key]
        yield ["imports.trusted_signer", "x", key]
    for value in (_ref("1"), *NOT_REFS):
        yield ["imports.bundle_signature_message", value]
        yield ["imports.bundle_signature", value, "00" * 64]
        yield ["imports.authenticated_bundle_signatures", {"unsigned_bundle_root": value, "signer_key_ids": UNSORTED}]
        yield ["imports.authenticated_bundle_signatures", {"unsigned_bundle_root": _ref("1"), "signer_key_ids": [value]}]
    for ids in ([], UNSORTED[::-1], UNSORTED, UNSORTED[:1] * 2):
        yield ["imports.authenticated_bundle_signatures", {"unsigned_bundle_root": _ref("1"), "signer_key_ids": ids}]
    provenance = BUNDLE["provenance"]
    refused = [*((name, value) for name in ("storage_adapters", "anchor_adapters") for value in ([""], ["b", "a"])),
               ("receipt_refs", ["x"]), ("receipt_refs", UNSORTED)]
    for fields in ({}, provenance, *singles(provenance, refused), *pairs(provenance, refused)):
        yield ["imports.verified_import_provenance", fields]
    for policy in ({}, POLICY, *singles(POLICY, (*POLICY_REFUSED, *POLICY_OTHERS)), *pairs(POLICY, POLICY_REFUSED)):
        yield ["imports.trust_policy", policy]
    quarantined = {**POLICY, "truth_mode": "quarantined"}
    for policy in (quarantined, *singles(quarantined, POLICY_REFUSED)):
        yield ["imports.trust_policy", policy]
    everything = {"bundle": BUNDLE, "policy": POLICY}
    off = [changed(changed(everything, *first), *second) for first, second in SWITCHED_OFF]
    unsigned = {"bundle": BUNDLE, "policy": {**quarantined, "require_signatures": False, "minimum_signatures": 9}}
    for case in (everything, unsigned, *off, *singles(everything, (*BUNDLE_REFUSED, *BUNDLE_OTHERS)), *pairs(everything, BUNDLE_REFUSED)):
        yield ["imports.admit_bundle_import", case["bundle"], case["policy"]]
    for policy in ({"accept_adapters": ["a"]}, {"require_anchors": ["a"]}):
        without = {**BUNDLE, "provenance": {}}
        yield ["imports.admit_bundle_import", without, {"require_signatures": False, "require_bundle_root_match": False, **policy}]


NAMES = ("a", "b", "c", "z/1", "é")


def _some(rng: random.Random, values: tuple[Any, ...] | list[Any], least: int = 0) -> list[Any]:
    """A few of the values, in their order."""
    chosen = set(rng.sample(range(len(values)), rng.randint(least, len(values))))
    return [value for index, value in enumerate(values) if index in chosen]


REFS = tuple(_ref(digit) for digit in "0123456789abcdef")


def _random_policy(rng: random.Random, bundle: dict[str, Any]) -> dict[str, Any]:
    """A policy that admits the bundle, unless a check about it is made up as well."""
    signers = [key for key in SIGNERS if _signer(key) in bundle["authenticated_signatures"]["signer_key_ids"] or rng.random() < 0.3]
    storage, anchors = bundle["provenance"]["storage_adapters"], bundle["provenance"]["anchor_adapters"]
    policy = {
        "require_signatures": rng.random() < 0.8, "require_bundle_root_match": rng.random() < 0.8, "expected_bundle_root": bundle["bundle_root"],
        "expected_previous_bundle_refs": rng.choice((None, bundle["previous_bundle_refs"])), "trusted_signers": signers,
        "minimum_signatures": rng.randint(1, max(1, len(bundle["authenticated_signatures"]["signer_key_ids"]))),
        "accept_adapters": [name for name in NAMES if name in storage or rng.random() < 0.3] if storage else [],
        "require_anchors": _some(rng, anchors), "trusted_verifiers": _some(rng, VERIFIERS, 1), "accept_verifier_versions": _some(rng, NAMES, 1),
        "accept_receipt_policy_hashes": _some(rng, REFS, 1), "accept_toolchain_hashes": _some(rng, REFS, 1), "truth_mode": "quarantined",
    }
    if policy["require_signatures"]:
        policy["truth_mode"] = rng.choice(("quarantined", "trusted_receipt"))
    needed = {"expected_bundle_root", "trusted_signers", "minimum_signatures", "truth_mode", "trusted_verifiers", "accept_verifier_versions",
              "accept_receipt_policy_hashes", "accept_toolchain_hashes", "require_signatures"}
    return {name: value for name, value in policy.items() if name in needed or rng.random() < 0.9}


def _damaged_list(rng: random.Random, values: list[Any]) -> list[Any]:
    refs = any(str(value).startswith("sha256:") for value in values)
    other = rng.choice((*NOT_REFS, *REFS[:3]) if refs else ("", *NAMES))
    return rng.choice(([], values[1:], values[::-1], values + values[:1], [*values, other], sorted({*values, other})))


def random_call(rng: random.Random) -> list[Any]:
    root, unsigned, content = rng.choices(REFS, k=3)
    bundle = {
        "bundle_root": root, "unsigned_bundle_root": unsigned, "content_root": content,
        "authenticated_signatures": {"unsigned_bundle_root": unsigned, "signer_key_ids": [_signer(key) for key in _some(rng, SIGNERS)]},
        "previous_bundle_refs": _some(rng, REFS[:4]),
        "provenance": {"storage_adapters": _some(rng, NAMES), "anchor_adapters": _some(rng, NAMES), "receipt_refs": _some(rng, REFS[:4])},
    }
    everything = {"bundle": bundle, "policy": _random_policy(rng, bundle)}
    for _ in range(rng.choice((0, 0, 1, 1, 2))):
        place = rng.choice(list(_places(everything)))
        everything = changed(everything, place, _damage(rng, place, everything))
    if rng.random() < 0.3:
        return ["imports.trust_policy", everything["policy"]]
    return ["imports.admit_bundle_import", everything["bundle"], everything["policy"]]


def _places(everything: dict[str, Any]) -> Iterator[str]:
    for part, name in ((part, name) for part in ("bundle", "policy") for name in everything[part]):
        inside = everything[part][name]
        yield from (f"{part}.{name}.{child}" for child in inside) if isinstance(inside, dict) else (f"{part}.{name}",)


def _damage(rng: random.Random, place: str, everything: dict[str, Any]) -> Any:
    value: Any = everything
    for key in place.split("."):
        value = value[key]
    if place in ("policy.trusted_signers", "policy.trusted_verifiers"):
        return rng.choice(([], value[1:], value[::-1], value + value[:1]))
    if isinstance(value, list):
        return _damaged_list(rng, value)
    if isinstance(value, bool):
        return not value
    if isinstance(value, int):
        return rng.choice((0, -1, 1, value + 1, 7, 2**64))
    if place == "policy.truth_mode":
        return rng.choice(("quarantined", "trusted_receipt"))
    optional = place in ("policy.expected_bundle_root", "policy.expected_previous_bundle_refs")
    others = [[], list(REFS[:2])] if place.endswith("_refs") else [*NOT_REFS, *REFS[:3]]
    return rng.choice([*others, None] if optional else others)
