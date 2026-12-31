"""``validate_object`` for every schema: one valid object, and what the first problem is after each damage."""

from __future__ import annotations

import random
from collections.abc import Iterator
from typing import Any

from damage import Damager, neighbours, problems, single_damages
from modules import kurate, literature, market_events, verifier
from plain import plain
from popperpad import refs, validate
from popperpad.core import verifier_receipts

A, B, C = (f"sha256:{digit * 64}" for digit in "abc")

OBJECTS: dict[str, dict[str, Any]] = {
    "domain": {"schema": "popperpad/domain/v1", "domain_id": "d", "name": "n", "tags": ["a-Z_0./:", "b"]},
    "context": {
        "schema": "popperpad/context/v1", "context_key": "k", "domain_ref": A,
        "toolchain": {"name": "lean", "digest": B}, "harness": {"id": "h", "digest": C},
    },
    "recipe": {
        "schema": "popperpad/recipe/v1", "recipe_id": "r", "argv": ["run", "it"], "verdict_on_pass": "support",
        "requires": ["lean"], "requires_paths": ["/bin/sh"], "env": {"A": "1", "B": None},
        "files": {"by ref": {"ref": A}, "by text": {"text": "t"}, "by binding": {"binding": "b"}},
        "stdin": {"ref": B, "text": 1, "binding": 1},
        "timeout_ms": 1, "max_output_bytes": 2, "max_capture_bytes": 3,
        "expect": {
            "stdout_contains": "a", "stderr_contains": "b", "stdout_not_contains": "c", "stderr_not_contains": "d",
            "stdout_regex": "e", "stderr_regex": "f", "exit_code": 0, "files_exist": ["x"], "files_not_exist": ["y"],
        },
        "capture_paths": ["out"], "artifacts": {"one": {"path": "p", "max_bytes": 1, "media_type": "text/plain"}},
    },
    "hypothesis": {
        "schema": "popperpad/hypothesis/v1", "hypothesis_id": "h", "title": "t", "kind": "other",
        "statement": {"lang": "en", "body": "b"}, "tags": ["x"], "domain_ref": A, "context_ref": B,
        "check_recipe_refs": [A, B],
    },
    "evidence": {
        "schema": "popperpad/evidence/v1", "evidence_kind": "check", "recipe_ref": A, "context_ref": B,
        "subject_refs": [C], "result": {"status": "PASS", "exit_code": 0}, "stdout_ref": A, "stderr_ref": B,
        "outputs": [{"name": "o", "ref": C}], "argv": ["x"], "duration_ms": 0, "stdout_truncated": False,
        "stderr_truncated": True, "toolchain": {"executables": {"lean": {"path": "/bin/lean", "sha256": A}}},
    },
    "artifact": {"schema": "popperpad/artifact/v1", "name": "n", "kind": "k", "media_type": "m", "blob_ref": A},
    "edge": {
        "schema": "popperpad/edge/v1", "edge_type": "supports", "from_ref": A, "to_ref": B, "context_ref": C,
        "evidence_refs": [A],
    },
    "semantic edge": {
        "schema": "popperpad/edge/v1", "edge_type": "semantic", "from_ref": A, "to_ref": B, "tag": "≅",
        "obligations": [{"obligation_id": "o", "recipe_ref": C}], "evidence_refs": [B],
    },
    "checkpoint": {"schema": "popperpad/checkpoint/v1", "created_at": "2026", "log_head": A, "event_count": 1},
    "certificate": {
        "schema": "popperpad/certificate/truth/v1", "certificate_id": "c", "certificate_kind": "proof", "claim_ref": A,
        "context_ref": B, "verifier_ref": C, "recipe_ref": A, "evidence_refs": [B], "artifact_refs": [C],
        "verifier_result": {"accepted": True, "status": "supported"}, "signatures": ["s"],
        "truth_boundary": "verifier_checked_certificate",
    },
    "work order": {
        "schema": "popperpad/market/work-order/v1", "task_type": "proof", "claim_ref": A, "context_ref": B,
        "accepted_recipe_refs": [A], "accepted_verifier_refs": [B], "max_payout": "1", "min_bond": "2",
        "deadline": "2026", "payout_condition": "verifier_passes", "challenge_window_seconds": 0,
        "scoring": {"speed": 1, "care": 0.5},
    },
    "budget": {
        "schema": "popperpad/market/resource-budget/v1", "budget_id": "b", "work_order_ref": A, "payer_ref": "p",
        "settlement_assets": ["x"], "limits": {"compute": "1", "api": "2"}, "access_paths": ["pay", "local"],
        "model_policy": {"cheap_model_first": True, "max_paid_escalations": 0},
        "truth_boundary": "resource_funding_only",
    },
    "score event": {
        "schema": "popperpad/gamification/score-event/v1", "event_id": "e", "agent_ref": "a",
        "event_kind": "proof_accepted", "point_kind": "xp", "point_delta": -1, "subject_ref": A, "domain_ref": B,
        "evidence_refs": [C], "token_reward": "1", "anti_abuse": {"verifier_required": True, "sybil_risk": 0.0},
        "truth_boundary": "gamification_only",
    },
    "quest": {
        "schema": "popperpad/gamification/quest/v1", "quest_id": "q", "title": "t", "quest_type": "season",
        "domain_ref": A, "objective": {"summary": "s", "target_ref": B},
        "accepted_event_kinds": ["proof_accepted", "quest_completed"],
        "rewards": {"points": {"xp": 0, "badge": 1}, "token_budget_ref": C},
        "completion": {"required_evidence_count": 1, "deadline": "2026"},
        "anti_abuse": {"max_rewards_per_agent": 1, "requires_independent_reproduction": False},
        "truth_boundary": "gamification_only",
    },
    "receipt": plain(verifier_receipts.verifier_receipt_object(verifier.signed_receipt())),
    "market bounty": market_events.BOUNTY,
    "market event": market_events.OPENED,
    **{f"kurate {name}": value for name, value in kurate.OBJECTS.items()},
    **{f"literature {name}": value for name, value in literature.OBJECTS.items()},
}


def _parts(value: Any) -> dict[str, Any] | None:
    ref = refs.Ref.parse(value)
    return ref and {"ref": ref, "hex_part": ref.hex_part, "hex_pair": list(ref.hex_pair)}


CALLS = {
    "check": validate.validate_object,
    "problems": lambda value, damages: problems(value, damages, validate.validate_object),
    "optional_ref": _parts,
}

# Every closed vocabulary, at a place where its texts are taken.
VOCABULARIES: tuple[tuple[str, list[Any], set[str]], ...] = (
    ("edge", ["edge_type"], validate._EDGE_TYPES),
    ("semantic edge", ["tag"], validate._SEMANTIC_TAGS),
    ("recipe", ["verdict_on_pass"], validate._RECIPE_VERDICTS),
    ("certificate", ["certificate_kind"], validate._TRUTH_CERTIFICATE_KINDS),
    ("certificate", ["verifier_result", "status"], validate._TRUTH_CERTIFICATE_STATUSES),
    ("work order", ["task_type"], validate._MARKET_TASK_TYPES),
    ("work order", ["payout_condition"], validate._PAYOUT_CONDITIONS),
    ("budget", ["access_paths", 0], validate._MARKET_ACCESS_PATHS),
    ("score event", ["event_kind"], validate._SCORE_EVENT_KINDS),
    ("score event", ["point_kind"], validate._POINT_KINDS),
    ("quest", ["quest_type"], validate._QUEST_TYPES),
    ("quest", ["accepted_event_kinds", 0], validate._SCORE_EVENT_KINDS),
)
EXECUTABLES = ["toolchain", "executables"]
# What the kinds of values do not show.
DETAILS: dict[str, list[list[Any]]] = {
    "domain": [
        *([[["tags", 0], text]] for text in ("x" * 64, "x" * 65, "word\n", "a b", "~", "", "A-9_./:", "a\\b")),
        *([[["tags", 0], text]] for text in ("@", "[", "`", "{", ";", ",")),
        *([[["domain_id"], name], [["schema"], name]] for name in ("popperpad/domain/v1\n", "popperpad/domain/v2")),
    ],
    "context": [
        [[["domain_ref"], text]]
        for text in (A + "\n", A.upper(), A[:-1], A + "a", A[:-1] + "g", A[:-1] + "A", A[7:], "sha256:")
    ],
    "recipe": [
        [[["files"], {"f": {"ref": A, "text": 1}}]], [[["files"], {"f": {"ref": None, "text": "t"}}]],
        [[["files"], {"f": {"text": "t", "binding": 1}}]], [[["files"], {"f": {"text": None, "binding": "b"}}]],
        [[["files"], {"f": {"binding": 1}}]], [[["files"], {"f": {"other": 1}}]], [[["files"], {"f": {"text": ""}}]],
        [[["env"], {"A": 1, "": "x"}]], [[["env"], {"": "x", "A": 1}]], [[["env"], {"": 1}]],
        [[["stdin"], {"text": 1}]], [[["artifacts"], {"a": {"path": "p"}, "b": {}}]],
    ],
    "semantic edge": [[[["context_ref"], "x"], [["tag"], "x"]]],
    "evidence": [
        *([[[*EXECUTABLES, "lean", "sha256"], text]] for text in ("", None, "x", 0, 1)),
        [[[*EXECUTABLES, "x"], {"path": 1}]], [[["outputs", 1], {"name": "p"}]], [[["result"], {"status": "x"}]],
    ],
    "market bounty": [[[["asset"], ""]], [[["terms", "claim_ref"], 1.5]]],
    "market event": [[[["action"], {}]], [[["occurred_at"], 2]]],
    "work order": [[[["scoring", "speed"], number]] for number in (1e-300, float("inf"), float("-inf"), -1e-300)],
    "budget": [
        *([[["limits"], {name: "1"}]] for name in (*sorted(validate._RESOURCE_LIMIT_KEYS), "x")),
        [[["limits"], {"x": 1}]], [[["limits"], {"api": 1, "x": 1}]],
        [[["access_paths"], ["pay", "x", 1]]], [[["access_paths"], ["pay", 1, "x"]]],
    ],
    "quest": [
        *([[["rewards", "points"], {name: 0}]] for name in (*sorted(validate._POINT_KINDS), "x")),
        [[["rewards", "points"], {"x": -1}]], [[["rewards", "points"], {"xp": -1, "x": 1}]],
        [[["accepted_event_kinds"], ["proof_accepted", 1, "x"]]],
    ],
}
SCHEMAS = (None, 1, "x", "", "popperpad/domain/v1 ", "popperpad/verifier-receipt/v2")


def cases() -> Iterator[list[Any]]:
    for value in (None, True, 1, 1.5, "x", [], {}, *({"schema": schema} for schema in SCHEMAS)):
        yield ["validate.check", value]
    for value in (None, "", A, A + "\n", "x", 0, False, [], {}, "sha256:", B[:-1], "it's", 1.5, {"a": [None, True]}):
        yield ["validate.optional_ref", value]
    for name, value in OBJECTS.items():
        yield ["validate.check", value]
        if name.startswith("market"):  # recorded by the module that checks them, except for the details below
            continue
        if name.startswith(("kurate", "literature")):  # recorded by the modules that check them
            yield ["validate.problems", value, _one_of_each_class(name, value)]
            continue
        yield ["validate.problems", value, [[[["extra"], 1]], *single_damages(value)]]
        yield ["validate.problems", value, neighbours(value, validate.validate_object)]
    for name, damages in DETAILS.items():
        yield ["validate.problems", OBJECTS[name], damages]
    for name, path, texts in VOCABULARIES:
        yield ["validate.problems", OBJECTS[name], [[[path, text]] for text in sorted(texts)]]


def _one_of_each_class(name: str, value: Any) -> list[list[Any]]:
    """One damage for each class of error that an adapter raises; here they all have the same class."""
    adapter, kind = name.split()
    own_check = {"kurate": kurate, "literature": literature}[adapter].CHECKS[kind]
    damages = [changes for changes in single_damages(value) if changes[0][0] != ["schema"]]
    found = problems(value, damages, own_check)
    return list({problem[0]: changes for changes, problem in zip(damages, found, strict=True) if problem}.values())


_DAMAGERS: dict[str, Damager] = {}


def random_call(rng: random.Random) -> list[Any]:
    name = rng.choice(list(OBJECTS))
    if name not in _DAMAGERS:
        _DAMAGERS[name] = Damager(OBJECTS[name], validate.validate_object)
    return ["validate.check", _DAMAGERS[name](rng)]
