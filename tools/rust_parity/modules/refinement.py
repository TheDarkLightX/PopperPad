"""The finite market machine: its adapter to the market, its enumerator and its profile.

``changes`` are changes of the built-in semantic profile, as ``damage.changed`` makes them. The binding is always the
one of the changed profile, unless a call says otherwise. A state in a list of states is its values in the order of
``STATE``.
"""

from __future__ import annotations

import io
import json
import random
from collections.abc import Iterator
from dataclasses import replace
from functools import cache, lru_cache
from itertools import combinations, pairwise
from pathlib import Path
from types import SimpleNamespace
from typing import Any

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from damage import A_REF, KINDS, Change, Damager, changed, neighbours, places, problems, telling_damages
from plain import plain

from modules import market as market_calls
from modules.adapter import read_manifest, with_names
from popperpad.core import adapter_protocol as ap
from popperpad.core import market
from popperpad.core.codec import canonical_json_bytes, sha256_bytes
from popperpad.core.market_invariants import market_state_violations
from popperpad.core.values import freeze_json, is_time, thaw_json
from popperpad.refinement import enumerator, finite_state, market_adapter
from popperpad.refinement.profiles import market_single_slot_v1 as profiles
from popperpad.shells import data_adapter_jsonl as shell

Fields = dict[str, Any]
A = "sha256:" + "a" * 64
SEED = bytes(range(1, 33))
KEY = Ed25519PrivateKey.from_private_bytes(SEED)
PUBLIC_KEY = KEY.public_key().public_bytes_raw()
PROFILE = profiles.load_profile()
BINDING = profiles.load_binding(PROFILE)
SEMANTIC = thaw_json(PROFILE.semantic_profile)
STATE = thaw_json(finite_state.initial_abstract_state().as_json())
STATE_ORDER = (
    "phase",
    "escrow_atoms",
    "submission_status",
    "submission_time_class",
    "bond_atoms",
    "challenge_status",
    "challenge_opened_time_class",
    "deposit_atoms",
    "payable",
    "settled",
    "processed_command_mask",
)
TIMES = tuple(name.value for name in finite_state.TimeClass)
COMMANDS: tuple[Fields, ...] = (
    {"kind": "open_bounty"},
    {"kind": "submit_candidate"},
    {"kind": "verify_submission", "accepted": True},
    {"kind": "verify_submission", "accepted": False},
    {"kind": "open_challenge"},
    {"kind": "resolve_challenge", "upheld": True},
    {"kind": "resolve_challenge", "upheld": False},
    {"kind": "advance_bounty"},
    {"kind": "settle_bounty"},
    {"kind": "cancel_bounty"},
)


class _Adapter:
    """The adapter for a changed profile, with the questions that the calls ask it."""

    def __init__(self, changes: list[Change]) -> None:
        self.profile = replace(PROFILE, semantic_profile=freeze_json(changed(SEMANTIC, changes)))
        self.binding = replace(BINDING, profile_hash=self.profile.hash())
        self.bound = market_adapter.bind_market_adapter(self.profile, self.binding)

    @property
    def market(self) -> Any:
        return market_adapter.parse_market_profile(self.profile.semantic_profile)

    def ask(
        self,
        operation: str,
        state: Any,
        command: Any,
        time: list[Any],
        binding_hash: str | None = None,
        expected: str | None = None,
    ) -> Any:
        state = freeze_json(state)
        request = ap.AdapterRequest(
            schema=ap.REQUEST_SCHEMA,
            protocol_version=ap.ADAPTER_PROTOCOL_VERSION,
            request_id="r",
            case_id="c",
            binding_hash=binding_hash or self.binding.hash(),
            operation=ap.AdapterOperation(operation),
            state=state,
            command=freeze_json(command),
            execution_context=ap.ExecutionContext(*time),
            expected_pre_state_hash=expected or _state_hash(state),
        )
        return market_adapter.apply_bound_adapter(self.bound, request)

    def signed(self, state: Any, command: Fields) -> Any:
        """The command with the receipt that it needs, signed with the key of the built-in verifier. Rust has no
        statement about a bounty or a policy that its types cannot hold, so then there is no receipt."""
        parsed = finite_state.SingleSlotAbstractCommand.from_json(freeze_json(command))
        try:
            statement = market_adapter.verifier_statement_for_abstract_command(self.market, _state(state), parsed, 0)
            is_held = _is_held(market_adapter.concretize_state(self.market, _state(state)), self.market.policy)
        except (KeyError, TypeError, ValueError):
            return command
        if statement is None or not is_held:
            return command
        receipt = market.VerifierReceipt(
            statement, PUBLIC_KEY, KEY.sign(market.verifier_statement_signing_bytes(statement))
        )
        return thaw_json(market_adapter.command_json_with_verifier_receipt(parsed, receipt))

    def time(self, name: str) -> list[Any]:
        """The class with its time, or with 0 if the profile gives it no time."""
        time = self.market.time_representatives.get(name)
        return [name, int(time) if isinstance(time, int) else 0]


@lru_cache(maxsize=512)
def _cached(changes: str) -> _Adapter:
    return _Adapter(json.loads(changes))


def _adapter(changes: list[Change]) -> _Adapter:
    return _cached(json.dumps(changes))


def _is_held(bounty: Any, policy: Any = None) -> bool:
    """Whether Rust's types can hold this bounty and this policy."""
    times = [bounty.terms.deadline_epoch_s, bounty.terms.challenge_window_seconds]
    times += [submission.submitted_at for submission in bounty.submissions]
    times += [challenge.opened_at for challenge in bounty.challenges]
    times += [policy.challenge_resolution_seconds] if policy else []
    return all(map(is_time, times)) and all(type(name) is str for name in bounty.processed_command_ids)


def _state(value: Any) -> Any:
    return finite_state.SingleSlotAbstractState.from_json(freeze_json(value))


def _state_hash(value: Any) -> str:
    """The hash that a request about this state has to expect, or any hash if it is no state."""
    try:
        return market_adapter.abstract_state_hash(_state(value))
    except (KeyError, TypeError, ValueError):
        return A


def _short(response: Any) -> str:
    code = response.reason_code
    kind = response.decision_kind.value
    return f"{kind} {code}" if code else f"{kind} {response.receipt.get('event_kind')}"


def _digest(responses: list[Any]) -> str:
    return sha256_bytes(canonical_json_bytes([response.as_json() for response in responses]))


def _show_state(value: Any) -> Any:
    state = _state(value)
    slots = finite_state.COMMAND_SLOTS
    return {
        "json": thaw_json(state.as_json()),
        "hash": market_adapter.abstract_state_hash(state),
        "processed": [slot.value for slot in slots if state.command_processed(slot)],
        "with": [state.with_command_processed(slot).processed_command_mask for slot in slots],
    }


def _show_receipt(value: Any) -> Any:
    receipt = market_adapter.parse_verifier_receipt_value(freeze_json(value))
    return [thaw_json(market.verifier_receipt_json(receipt)), market.verifier_receipt_ref(receipt)]


CHECKS = {
    "profile": market_adapter.parse_market_profile,
    "state": finite_state.SingleSlotAbstractState.from_json,
    "command": finite_state.SingleSlotAbstractCommand.from_json,
    "receipt": market_adapter.parse_verifier_receipt_value,
}


def _problems(kind: str, value: Any, damages: list[list[Change]]) -> Any:
    return problems(value, damages, lambda value: CHECKS[kind](freeze_json(value)))


def _apply(changes: list[Change], *question: Any) -> Any:
    """The commitment covers the whole response."""
    response = _adapter(changes).ask(*question)
    return [
        response.decision_kind.value,
        response.reason_code,
        thaw_json(response.reason_details),
        response.response_commitment,
    ]


def _apply_unbound(changes: list[Change], bound_changes: list[Change]) -> Any:
    """The answer of an adapter whose profile is not the one that the binding is for."""
    profile, binding = _adapter(changes).profile, _adapter(bound_changes).binding
    request = ap.AdapterRequest(
        ap.REQUEST_SCHEMA, "v1", "r", "c", binding.hash(), ap.AdapterOperation.VALIDATE_STATE, freeze_json(STATE), None,
        ap.ExecutionContext("x", 0), _state_hash(STATE),
    )  # fmt: skip
    return thaw_json(market_adapter.apply_data_adapter(profile, binding, request).as_json())


def _named(values: list[Any]) -> Fields:
    return dict(zip(STATE_ORDER, values, strict=True))


def _validate(changes: list[Change], states: list[list[Any]]) -> Any:
    """The codes of the broken invariants of each state, and a hash over the complete responses."""
    adapter = _adapter(changes)
    responses = [adapter.ask("validate_state", _named(state), None, ["any", 0]) for state in states]
    return [
        [[violation["code"] for violation in response.state_violations] for response in responses],
        _digest(responses),
    ]


def _tour(changes: list[Change], states: list[list[Any]]) -> Any:
    """Every command at every time in each state: the outcomes, one if it is the same at all times, and a hash over the
    complete responses."""
    adapter = _adapter(changes)
    answers = []
    for values in states:
        state = _named(values)
        outcomes, responses = [], []
        for command in COMMANDS:
            command = adapter.signed(state, command)
            answered = [adapter.ask("step", state, command, adapter.time(name)) for name in TIMES]
            short = [_short(response) for response in answered]
            outcomes.append(short if len(set(short)) > 1 else short[0])
            responses += answered
        answers.append([outcomes, _digest(responses)])
    return answers


def _walk(changes: list[Change], steps: list[list[Any]]) -> Any:
    """Commands, by their number, one after the other from the initial state. One that is refused changes nothing."""
    adapter, state, responses = _adapter(changes), STATE, []
    for number, time in steps:
        response = adapter.ask("step", state, adapter.signed(state, COMMANDS[number]), adapter.time(time))
        responses.append(response)
        state = thaw_json(response.post_state) or state
    return [[_short(response) for response in responses], state, _digest(responses)]


def _session(changes: list[Change], text: str) -> Any:
    """What the installed command writes, line by line, and its exit code."""
    adapter = _adapter(changes)
    streams = SimpleNamespace(
        stdin=SimpleNamespace(buffer=io.BytesIO(text.encode())), stdout=SimpleNamespace(buffer=io.BytesIO())
    )
    run = with_names(
        shell.run_jsonl_shell, load_profile=lambda: adapter.profile, load_binding=lambda _profile: adapter.binding
    )
    exit_code = with_names(shell.main, run_jsonl_shell=run, sys=streams)()
    return [streams.stdout.buffer.getvalue().decode().split("\n")[:-1], exit_code]


def _enumerate(changes: list[Change], key: str, max_states: int, bound_changes: list[Change] | None) -> Any:
    adapter = _adapter(changes)
    binding = adapter.binding if bound_changes is None else _adapter(bound_changes).binding
    result = enumerator.enumerate_all_transitions(
        adapter.profile, binding, verifier_private_key=bytes.fromhex(key), max_states=max_states
    )
    return plain(result)


def _concretize(changes: list[Change], state: Any) -> Any:
    """The hash of the bounty, or its violations if the market's own types cannot hold it, and the way back."""
    profile = _adapter(changes).market
    concrete = market_adapter.concretize_state(profile, _state(state))
    if not _is_held(concrete):
        return {"refused": [violation.render() for violation in market_state_violations(concrete)]}
    projected = market_adapter.project_state(profile, concrete)
    return {"hash": market.market_state_hash(concrete), "projected": thaw_json(projected.as_json())}


def _project(changes: list[Change], bounty: Any) -> Any:
    state = market_calls.read(market.BountyState, bounty)
    return thaw_json(market_adapter.project_state(_adapter(changes).market, state).as_json())


def _statement(changes: list[Change], state: Any, command: Any) -> Any:
    parsed = finite_state.SingleSlotAbstractCommand.from_json(freeze_json(command))
    statement = market_adapter.verifier_statement_for_abstract_command(
        _adapter(changes).market, _state(state), parsed, 0
    )
    return None if statement is None else market.verifier_statement_signing_bytes(statement).hex()


class _File:
    """A file in memory that the loader reads as if it were on a disk. A folder of them joins paths."""

    def __init__(self, contents: dict[str, bytes], path: str = "") -> None:
        self.contents, self.path = contents, path

    def __truediv__(self, path: Path) -> _File:
        return _File(self.contents, str(path))

    def is_file(self) -> bool:
        return self.path in self.contents

    def read_bytes(self) -> bytes:
        return self.contents[self.path]

    def read_text(self, encoding: str) -> str:
        return io.TextIOWrapper(io.BytesIO(self.read_bytes()), encoding).read()


def _verifier(sources: dict[str, str]) -> Any:
    root = _File({path: contents.encode() for path, contents in sources.items()})
    return lambda manifest: profiles.verify_source_manifest_files(manifest, source_roots=(root,))


def _load(profile: str | None, manifest: str, sources: dict[str, str]) -> Any:
    """Loads all three from the bytes of the files, or from the built-in profile, and shows the binding."""
    parts = {
        "_PROFILE_JSON_PATH": profiles._PROFILE_JSON_PATH if profile is None else _File({"": bytes.fromhex(profile)}),
        "_SOURCE_MANIFEST_PATH": _File({"": bytes.fromhex(manifest)}),
        "verify_source_manifest_files": _verifier(sources),
    }
    parts["load_profile"] = with_names(profiles.load_profile, **parts)
    parts["load_source_manifest"] = with_names(profiles.load_source_manifest, **parts)
    return _show_binding(parts["load_source_manifest"](), with_names(profiles.load_binding, **parts)())


def _show_binding(manifest: Any, binding: Any) -> Any:
    return {"manifest": manifest.hash(), "binding": thaw_json(binding.as_json()), "hash": binding.hash()}


def _built_in() -> Any:
    """The profile, the manifest and the binding from the files of this checkout."""
    return _show_binding(profiles.load_source_manifest(), profiles.load_binding())


def _bind(manifest_fields: Fields, sources: dict[str, str]) -> Any:
    """The binding of the built-in profile to any manifest."""
    manifest = read_manifest(manifest_fields)
    binding = with_names(profiles.load_binding, verify_source_manifest_files=_verifier(sources))(PROFILE, manifest)
    return _show_binding(manifest, binding)


CALLS = {
    "problems": _problems,
    "state": _show_state,
    "command": lambda value: thaw_json(finite_state.SingleSlotAbstractCommand.from_json(freeze_json(value)).as_json()),
    "receipt": _show_receipt,
    "apply": _apply,
    "apply_unbound": _apply_unbound,
    "validate": _validate,
    "tour": _tour,
    "walk": _walk,
    "session": _session,
    "enumerate": _enumerate,
    "concretize": _concretize,
    "project": _project,
    "statement": _statement,
    "load": _load,
    "built_in": _built_in,
    "bind": _bind,
}


def _in(*values: Any) -> Fields:
    return _named(list(values))


PENDING = _in("open", 1000, "pending", "pre_deadline", 100, "none", "none", 0, False, False, 3)
CHALLENGED = _in("open", 1000, "verified", "pre_deadline", 100, "open", "pre_deadline", 50, False, False, 15)
OPENED: Fields = {"phase": "open", "escrow_atoms": 1000, "processed_command_mask": 1}
RECEIPTS = [
    _adapter([]).signed(state, COMMANDS[number])["verifier_receipt"]
    for state, number in ((PENDING, 2), (CHALLENGED, 5))
]

# The parsers only see frozen values, which have no floats.
FROZEN_KINDS = tuple(kind for kind in KINDS if type(kind) is not float)
# For each kind of object, a few kinds of values that together fail every check.
FAILING_KINDS: dict[str, tuple[Any, ...]] = {
    "profile": (None, "", -1, 0, 1000, [], [""], [1]),
    "state": (None, -1, "pre_deadline", "pending", "open", "none"),
    "command": (None, 1, "word", True),
    "receipt": (None, "", [""], [1], "submitted"),
}


HEX_FIELDS = ("public_key_hex", "signature_hex")


def _hex_texts(text: str) -> tuple[str, ...]:
    """Texts that are close to this one in hexadecimal. The first is well formed too."""
    return (
        "0a" + text[2:],
        "0A" + text[2:],
        text.upper(),
        "0g" + text[2:],
        "0 " + text[2:],
        "é" + text[1:],
        text[2:],
        text[1:],
        text + "00",
        text + "\n",
    )


def _problem_cases() -> Iterator[list[Any]]:
    large = [[[["bounty_terms", "reward_atoms"], atoms]] for atoms in (2**128 - 1, 2**128)]
    others = {
        "profile": [
            *large,
            [[["time_representatives", "pre_deadline"], 1], [["time_representatives", "extra"], True]],
            [[["time_representatives", "pre_deadline"], [1]], [["time_representatives", "extra"], [True]]],
            [[["time_representatives", "pre_deadline"], {"a": 1}], [["time_representatives", "extra"], {"a": 1}]],
            [[["bounty_terms", "accepted_recipe_refs", 1], A], [["bounty_terms", "accepted_recipe_refs", 2], "word"]],
        ],
        "state": [
            [[["b"], 1], [["a"], 1], [["é'"], 1]],
            [[["phase"]], [["settled"]], [["a"], 1]],
            [[["phase"]], [["settled"]], [["bond_atoms"]]],
            [[["phase"], [1, {"b": ["a"], "a": None}]]],
            [[["processed_command_mask"], 255]],
            [[["processed_command_mask"], 256]],
            [[["submission_status"], "pending"], [["submission_time_class"], "pre_deadline"]],
            [[["submission_status"], "none"], [["submission_time_class"], "none"]],
            [[["submission_status"], "pending"]],
            [[["submission_time_class"], "none"]],
            [[["submission_status"], "none"]],
            [[["challenge_status"], "open"], [["challenge_opened_time_class"], "pre_deadline"]],
            [[["challenge_status"], "none"], [["challenge_opened_time_class"], "none"]],
            [[["challenge_status"], "open"]],
            [[["challenge_opened_time_class"], "none"]],
            [[["challenge_status"], "none"]],
            [[["submission_status"], "pending"], [["challenge_status"], "open"]],
            [[["submission_status"], "none"], [["challenge_status"], "none"]],
        ],
        "command": [[[["b"], 1], [["a"], 1]], [[["accepted"], True], [["upheld"], True]]],
        "receipt": [
            [[["statement", "evidence_refs", 1], A], [["statement", "evidence_refs", 2], A]],
            [[["extra"], None]],
            [[["statement", "extra"], None]],
            [[["schema"]], [["extra"], None]],
            [[["statement", "outcome"]], [["statement", "extra"], None]],
            *([[[name], text]] for name in HEX_FIELDS for text in _hex_texts(RECEIPTS[0][name])),
        ],
    }
    objects = [("profile", SEMANTIC), ("state", STATE), ("state", CHALLENGED)]
    objects += [("command", COMMANDS[number]) for number in (0, 2, 5)] + [("receipt", receipt) for receipt in RECEIPTS]
    for kind, value in objects:

        def check(value: Any, kind: str = kind) -> None:
            CHECKS[kind](freeze_json(value))

        damages = telling_damages(value, check, FROZEN_KINDS) + neighbours(value, check, FAILING_KINDS[kind])
        yield ["refinement.problems", kind, value, damages + others[kind]]


LATE = 2**64  # no market state holds this time
CLAIMED = "claim.py"
MANIFEST = {
    "schema": ap.SOURCE_MANIFEST_SCHEMA,
    "repository": "parity",
    "commit": "0" * 40,
    "files": [
        {"path": CLAIMED, "sha256": sha256_bytes(b"1")},
        {"path": "src/b/c.py", "sha256": sha256_bytes("é".encode())},
    ],
    "profile_hash": PROFILE.hash(),
    "codec_version": PROFILE.codec_version,
}
SOURCES = {CLAIMED: "1", "src/b/c.py": "é"}


def _loading(profile: Any, manifest: Any, sources: dict[str, str]) -> list[Any]:
    """A call with the text of the files, or with what the text says."""

    def data(value: Any) -> str:
        return (value if isinstance(value, bytes) else json.dumps(value).encode()).hex()

    return ["refinement.load", None if profile is None else data(profile), data(manifest), sources]


def _load_cases() -> Iterator[list[Any]]:
    yield _loading(None, MANIFEST, SOURCES)
    small = {"b": [1, None], "a": {"é": True}}
    small_profile = replace(PROFILE, semantic_profile=freeze_json(small))
    yield _loading(small, {**MANIFEST, "profile_hash": small_profile.hash()}, SOURCES)
    yield _loading(small, MANIFEST, SOURCES)
    for text in (
        b"[]",
        b"1.5",
        b'{"a":1.5}',
        b"",
        b"\xff",
        b'{\r\n"a"\r:\n1,}',
        b'{"a":"\r\n"}',
        b'{"a":1,"a":2}\r\n ',
    ):
        yield _loading(text, MANIFEST, SOURCES)
    for text in (b"[]", b'"files"', b"1", b"null", b"\xff", b"{\r\n\r}\r\nx"):
        yield _loading(None, text, SOURCES)
    changes: list[Change] = [[[name]] for name in MANIFEST]
    changes += [[[name], 1] for name in MANIFEST] + [
        [["files"], value] for value in (None, "ab", {"path": 1}, [], [[]], [{"sha256": 1}])
    ]
    changes += [
        [["files", 1, "path"]],
        [["files", 1, "path"], 1],
        [["files", 1, "path"], "a.py"],
        [["files", 1, "path"], CLAIMED],
    ]
    changes += [[["files", 1, "sha256"]], [["files", 1, "sha256"], None], [["files", 1, "sha256"], A], [["extra"], 1]]
    changes += [[["profile_hash"], A], [["codec_version"], "v"], [["files", 1], "ab"], [["files", 1], None]]
    for change in changes:
        yield _loading(None, changed(MANIFEST, [change]), SOURCES)
    # Two problems at once show which comes first.
    order: list[Change] = [
        [["files", 1, "sha256"]], [["commit"]], [["schema"], "x"], [["profile_hash"], A], [["files", 0, "path"], "a.py"],
    ]  # fmt: skip
    for first, second in pairwise(order):
        yield _loading(None, changed(MANIFEST, [first, second]), {})
    yield _loading(None, MANIFEST, {**SOURCES, CLAIMED: "2", "src/b/c.py": ""})
    yield _loading(None, MANIFEST, {CLAIMED: "1"})
    yield _loading(None, MANIFEST, {CLAIMED: "2"})
    yield _loading(None, {**MANIFEST, "files": [{}]}, {})
    pairs = [[file["path"], file["sha256"]] for file in MANIFEST["files"]]
    for change, sources in (
        ([], SOURCES),
        ([[["profile_hash"], A]], {}),
        ([], {CLAIMED: "1"}),
        ([[["repository"], "other"]], SOURCES),
    ):
        yield ["refinement.bind", changed({**MANIFEST, "files": pairs}, change), sources]


def _question(operation: str, state: Fields, number: int | None, *faults: list[Change]) -> list[Any]:
    """A question with some changes. One that starts with ``profile`` changes the profile."""
    question = {
        "state": state,
        "command": None if number is None else COMMANDS[number],
        "time": ["pre_deadline", 100],
        "binding_hash": None,
        "expected": None,
    }
    changes = []
    for [first, *path], *new in (change for fault in faults for change in fault):
        if first == "profile":
            changes.append([path, *new])
        else:
            question = changed(question, [[[first, *path], *new]])
    return ["refinement.apply", changes, operation, *question.values()]


# One way to fail each check of a request, in their order. The later ones are decisions of the market.
FAULTS: list[list[Change]] = [
    [[["profile", "bounds", "bond_atoms"], "x"]],
    [[["binding_hash"], A]],
    [[["state", "settled"], 1], [["expected"], A]],
    [[["state", "deposit_atoms"], 51]],
    [[["profile", "time_representatives", "pre_deadline"], None]],
    [[["expected"], A]],
    [[["command", "verifier_receipt"], {"schema": 1}]],
    [[["time"], ["pre_deadline", 101]]],
    [[["profile", "command_ids", "verify_submission"]]],
    [[["state", "escrow_atoms"], 0]],
    [[["profile", "market_policy", "challenge_resolution_seconds"], LATE]],
    [[["profile", "command_ids", "verify_submission"], [1, {"é": None}]]],
    [
        [["profile", "time_representatives", "pre_deadline"], LATE],
        [["time"], ["pre_deadline", LATE]],
        [["state"], STATE],
    ],
    [[["state", "phase"], "expired"], [["state", "escrow_atoms"], 0], [["state", "bond_atoms"], 0]],
]


def _apply_cases() -> Iterator[list[Any]]:
    for at in range(len(FAULTS)):
        for later in range(at, len(FAULTS)):
            faults = [FAULTS[at]] if later == at else [FAULTS[later], FAULTS[at]]
            yield _question("step", PENDING, 2, *faults)
    for fault in FAULTS[:6] + FAULTS[9:]:
        if not any(path[0] in ("command", "time") for path, *_ in fault):
            yield _question("validate_state", PENDING, None, fault)

    receipt = RECEIPTS[0]
    signed = [["command", "verifier_receipt"], receipt]
    for number in range(len(COMMANDS)):
        yield _question("step", PENDING, number, [signed])
    for changes in (
        [[["command", "accepted"], False]],
        [[["command", "verifier_receipt"], None]],
        [[["command", "verifier_receipt"], [receipt]]],
        [[["command", "verifier_receipt"], []], [["command", "kind"], "open_bounty"]],
        [[["command", "verifier_receipt", "statement", "bounty_id"], "bounty-2"]],
        [[["command", "verifier_receipt", "signature_hex"], "0" * 128]],
        [[["command", "verifier_receipt", "public_key_hex"], "0" * 64]],
        [[["profile", "bounty_terms", "context_ref"], A]],
        [[["profile", "market_policy", "treasury_ref"], "other"]],
        [[["state", "processed_command_mask"], 1]],
        [[["state", "bond_atoms"], 0]],
        [[["time"], ["at_deadline", 1000]]],
        [[["time"], ["at_deadline", 1001]]],
        [[["time"], ["later", 100]]],
        [[["profile", "time_representatives", "later"], 100], [["profile", "time_representatives", "pre_deadline"], 99], [["time"], ["later", 100]]],
    ):  # fmt: skip
        yield _question("step", PENDING, 2, [signed], changes)
    challenge = [[["command", "verifier_receipt"], RECEIPTS[1]], [["time"], ["at_deadline", 1000]]]
    yield _question("step", CHALLENGED, 5, challenge)
    yield _question("step", CHALLENGED, 6, challenge)
    yield _question("step", CHALLENGED, 2, challenge)

    # What a profile may name as a time or as the id of a command, and the market refuses.
    times = [0, 1, True, False, None, "1", -1, LATE - 1, LATE, 2**70]
    for time in times:
        now = [["time"], ["pre_deadline", int(time) if isinstance(time, int) and time >= 0 else 1]]
        named = [["profile", "time_representatives", "pre_deadline"], time]
        yield _question("step", {**STATE, **OPENED}, 1, [named, now])
        yield _question(
            "step", {**STATE, **OPENED}, 1, [named, now, [["profile", "command_ids", "submit_candidate"], "not an id"]]
        )
        yield _question("validate_state", PENDING, None, [named])
    yield _question(
        "step",
        {**STATE, **OPENED},
        1,
        [[["profile", "time_representatives", "extra"], 500], [["time"], ["extra", 500]]],
    )
    for name in (None, True, 5, 2**70, [1], [], {"a": "b'"}, "", " ", "é", "it's", "cmd-open", "x" * 256, "x" * 257):
        named = [["profile", "command_ids", "submit_candidate"], name]
        yield _question("step", {**STATE, **OPENED}, 1, [named])
        yield _question("validate_state", PENDING, None, [named])
    for path, name in (("bounty_terms", "deadline_epoch_s"), ("bounty_terms", "challenge_window_seconds")):
        for time in (LATE - 1, LATE):
            yield _question("step", {**STATE, **OPENED}, 1, [[["profile", path, name], time]])
            yield _question(
                "validate_state", PENDING, None, [[["profile", path, name], time], [["state", "escrow_atoms"], 0]]
            )
    for number, name in ((0, "reward_atoms"), (1, "bond_atoms"), (4, "deposit_atoms"), (8, "reward_atoms")):
        for atoms in (-1, 2**128 - 1, 2**128):
            yield _question("step", STATE, number, [[["profile", "bounds", name], atoms]])
    for name, bound in (
        ("escrow_atoms", "reward_atoms"),
        ("bond_atoms", "bond_atoms"),
        ("deposit_atoms", "deposit_atoms"),
    ):
        for atoms in (2**128 - 1, 2**128):
            yield _question(
                "validate_state", CHALLENGED, None, [[["profile", "bounds", bound], 2**200], [["state", name], atoms]]
            )
    # Of several violations the first is the reason, also if the command or the policy is refused.
    for refused in (
        [["profile", "command_ids", "advance_bounty"], "not an id"],
        [["profile", "market_policy", "challenge_resolution_seconds"], LATE],
    ):
        yield _question("step", {**PENDING, "phase": "settled", "escrow_atoms": 0}, 7, [refused])
    # A value may nest 128 levels. A request and a profile are one level deeper than what they hold.
    for levels in range(123, 129):
        nested: Any = None
        for _ in range(levels):
            nested = [nested]
        yield _question("step", STATE, 0, [[["command", "kind"], nested]])
        yield _question("step", {**STATE, **OPENED}, 1, [[["profile", "command_ids", "submit_candidate"], nested]])
        yield ["refinement.command", {"kind": nested}]
    # Two problems at once show which comes first.
    now, too_much = ["pre_deadline", 100], [["bounds", "reward_atoms"], 2**128]
    yield ["refinement.apply", [too_much, [["command_ids", "open_bounty"]]], "step", STATE, COMMANDS[0], now]
    yield ["refinement.apply", [], "step", STATE, {**COMMANDS[0], "verifier_receipt": {}}, now]
    yield ["refinement.apply", [], "validate_state", {**CHALLENGED, "bond_atoms": 101, "deposit_atoms": 51}, None, ["any", 0]]
    late: list[Change] = [[["bounty_terms", name], LATE] for name in ("deadline_epoch_s", "challenge_window_seconds")]
    yield ["refinement.apply", late, "validate_state", STATE, None, ["any", 0]]
    yield ["refinement.apply_unbound", [], []]
    yield ["refinement.apply_unbound", [], [[["bounds", "bond_atoms"], 7]]]
    yield ["refinement.apply_unbound", [[["bounds"], [1]]], [[["bounds"], [1]]]]


def _concretize_cases() -> Iterator[list[Any]]:
    late: list[Change] = [[["time_representatives", "pre_deadline"], LATE]]
    later: list[Change] = [[["time_representatives", "at_deadline"], 2**70]]
    bad_submission: list[Change] = [
        [["identities", "submission_id"], "not an id"],
        [["identities", "artifact_refs"], []],
    ]
    bad_challenge: list[Change] = [
        [["identities", "challenge_id"], ""],
        [["identities", "challenge_evidence_refs"], [A, A]],
    ]
    bad_others: list[Change] = [[["identities", "settlement_ref"], " "], [["command_ids", "open_bounty"], 5]]
    bad_terms: list[Change] = [[["bounty_terms", "challenge_window_seconds"], LATE]]
    every: list[list[Change]] = [late, later, bad_submission, bad_challenge, bad_others, bad_terms]
    settled = {**CHALLENGED, "payable": True, "settled": True, "challenge_opened_time_class": "at_deadline"}
    for state in (STATE, PENDING, CHALLENGED, settled):
        for changes in [[], *every, *(one + other for one, other in combinations(every, 2))]:
            yield ["refinement.concretize", changes, state]
    yield ["refinement.concretize", [[["bounty_terms", "deadline_epoch_s"], LATE], *bad_terms, *late], settled]
    for atoms in ({}, {"bond_atoms": 2**128}, {"escrow_atoms": 2**128}):
        yield ["refinement.concretize", [[["time_representatives", "pre_deadline"]]], {**CHALLENGED, **atoms}]
    yield [
        "refinement.concretize",
        [[["time_representatives", "at_deadline"], True]],
        {**settled, "bond_atoms": 2**128},
    ]
    yield ["refinement.concretize", [], {**settled, "deposit_atoms": 2**128, "escrow_atoms": 2**128}]
    yield [
        "refinement.concretize",
        [[["command_ids", "open_bounty"]], [["command_ids", "settle_bounty"], None]],
        {**settled, "processed_command_mask": 255},
    ]

    bounty = market_calls.shown(market_adapter.concretize_state(_adapter([]).market, _state(settled)))
    submission, challenge = bounty["submissions"][0], bounty["challenges"][0]
    other_submission = {**submission, "submission_id": "other", "submitted_at": 7, "bond_locked_atoms": 7}
    other_challenge = {**challenge, "challenge_id": "other", "opened_at": 7, "deposit_locked_atoms": 7}
    for change in (
        [],
        [[["submissions"], [other_submission, submission, {**submission, "submitted_at": 1101}]]],
        [[["challenges"], [other_challenge, challenge, {**challenge, "opened_at": 1101}]]],
        [[["submissions"], [other_submission]], [["challenges"], [other_challenge]]],
        [[["submissions", 0, "submitted_at"], 101], [["challenges", 0, "opened_at"], 102]],
        [[["challenges", 0, "opened_at"], 102]],
        [[["payable_submission_ids"], ["other"]]],
        [
            [["phase"], "settled"],
            [["payable_submission_ids"], []],
            [["processed_command_ids"], ["cmd-cancel", "other", "cmd-open"]],
        ],
    ):
        yield ["refinement.project", [], changed(bounty, change)]
    yield [
        "refinement.project",
        [[["time_representatives", "pre_deadline"]], [["command_ids", "open_bounty"], True]],
        bounty,
    ]
    yield [
        "refinement.project",
        [[["time_representatives", "post_challenge_window"], 100], [["time_representatives", "pre_deadline"], 1101]],
        bounty,
    ]
    longest = "c" * 128
    processed: Change = [["processed_command_ids"], [longest]]
    yield ["refinement.project", [[["command_ids", "open_bounty"], longest]], changed(bounty, [processed])]
    for state in (STATE, PENDING, CHALLENGED):
        for command in COMMANDS:
            yield ["refinement.statement", [], state, command]
    yield ["refinement.statement", [[["command_ids", "verify_submission"]]], PENDING, COMMANDS[2]]
    yield ["refinement.statement", [[["bounds", "reward_atoms"], -1]], PENDING, COMMANDS[0]]
    yield ["refinement.statement", [[["bounty_terms", "deadline_epoch_s"], LATE]], PENDING, COMMANDS[5]]


# The commands of a bounty that is settled after a challenge failed, of one whose challenge is upheld and of two that
# end early. Between them, some are repeated or come at the wrong time.
WALKS = (
    [[0, "at_deadline"], [0, "pre_deadline"], [0, "pre_deadline"], [1, "at_deadline"], [1, "pre_deadline"], [4, "pre_deadline"],
     [2, "at_deadline"], [9, "pre_deadline"], [4, "challenge_window"], [7, "challenge_window"], [6, "challenge_window"],
     [7, "challenge_window"], [8, "post_challenge_window"], [7, "post_challenge_window"], [8, "post_challenge_window"]],
    [[0, "pre_deadline"], [1, "pre_deadline"], [3, "pre_deadline"], [2, "pre_deadline"], [4, "at_deadline"], [4, "pre_deadline"],
     [5, "at_deadline"], [7, "at_deadline"], [8, "post_challenge_window"], [7, "post_challenge_window"]],
    [[0, "pre_deadline"], [7, "pre_deadline"], [9, "at_deadline"], [9, "pre_deadline"], [0, "pre_deadline"]],
    [[0, "pre_deadline"], [1, "pre_deadline"], [2, "pre_deadline"], [4, "at_deadline"], [7, "post_challenge_window"],
     [5, "post_resolution_deadline"], [7, "post_resolution_deadline"], [8, "post_resolution_deadline"]],
)  # fmt: skip


def _line(state: Any, command: Any, time: list[Any], **others: Any) -> bytes:
    """One canonical request line, with its line feed."""
    fields = {
        "schema": ap.REQUEST_SCHEMA,
        "protocol_version": ap.ADAPTER_PROTOCOL_VERSION,
        "request_id": "r",
        "case_id": "c",
        "binding_hash": BINDING.hash(),
        "operation": "validate_state" if command is None else "step",
        "state": state,
        "command": command,
        "execution_context": {"time_class": time[0], "now_epoch_s": time[1]},
        "expected_pre_state_hash": _state_hash(state),
    }
    return canonical_json_bytes({**fields, **others})


def _walk_lines(walk: list[list[Any]]) -> Iterator[bytes]:
    adapter, state = _adapter([]), STATE
    for step, (number, name) in enumerate(walk):
        command, time = adapter.signed(state, COMMANDS[number]), adapter.time(name)
        yield _line(state, command, time, request_id=f"step-{step}")
        state = thaw_json(adapter.ask("step", state, command, time).post_state)
    yield _line(state, None, ["end", 0])


def _session_cases() -> Iterator[list[Any]]:
    for walk in WALKS:
        yield ["refinement.session", [], b"".join(_walk_lines(walk)).decode()]
    good, now = _line(STATE, COMMANDS[0], ["pre_deadline", 100]), ["pre_deadline", 100]
    odd_lines = [
        good[:-1] + b"\r\n",
        b"\n",
        good.replace(b":", b": ", 1),
        good.replace(b'"case_id":"c"', b'"case_id":"c","case_id":"c"'),
        _line({**STATE, "é": 1}, COMMANDS[0], now),
        _line({**STATE, "phase": "é"}, COMMANDS[0], now),
        _line(STATE, {"kind": "open_bounty", "accepted": True}, now),
        _line(STATE, None, now, operation="step"),
        _line(STATE, COMMANDS[0], ["pre_deadline", 101]),
        _line(STATE, COMMANDS[0], now, binding_hash=A),
        _line(STATE, COMMANDS[0], now, expected_pre_state_hash=A),
        _line(STATE, COMMANDS[0], now, extra=1),
        _line(STATE, COMMANDS[0], now, request_id="\u2028\x85"),
        good[:-1],
    ]
    yield ["refinement.session", [], b"".join(odd_lines).decode()]
    yield ["refinement.session", [], ""]
    unbound: list[Change] = [[["identities", "challenge_id"], None]]
    yield ["refinement.session", unbound, good.decode()]
    # The reference checks the time of a commit only when it names the state after it. It ends with that error.
    extra: list[Change] = [[["time_representatives", "extra"], 500]]
    binding_hash = _adapter(extra).binding.hash()
    lines = [_line(STATE, COMMANDS[0], ["extra", 500], binding_hash=binding_hash)]
    lines += [_line({**STATE, **OPENED}, COMMANDS[1], ["extra", 500], binding_hash=binding_hash), good]
    yield ["refinement.session", extra, b"".join(lines[:1]).decode()]
    yield ["refinement.session", extra, b"".join(lines).decode()]


def _enumerate_cases() -> Iterator[list[Any]]:
    key = SEED.hex()
    for max_states in (0, 1, 2, 3, 6, 66):  # there are 66 states
        yield ["refinement.enumerate", [], key, max_states, None]
    yield ["refinement.enumerate", [], key[2:], 1, None]
    yield ["refinement.enumerate", [], "00" * 32, 1, None]
    yield ["refinement.enumerate", [], key, 1, [[["bounds", "bond_atoms"], 7]]]
    for change in (
        [["bounds", "bond_atoms"], None],
        [["time_representatives", "pre_deadline"]],
        [["time_representatives", "pre_deadline"], -1],
        [["time_representatives", "pre_deadline"], True],
        [["time_representatives", "at_deadline"], None],
        [["time_representatives", "post_resolution_deadline"], LATE],
        [["command_ids", "open_bounty"]],
        [["command_ids", "open_bounty"], "not an id"],
        [["command_ids", "open_bounty"], 5],
        [["bounty_terms", "deadline_epoch_s"], LATE],
        [["market_policy", "challenge_resolution_seconds"], LATE],
        [["bounty_terms", "accepted_verifier_refs"], [A]],
        [["bounds", "deposit_atoms"], 49],
        [["bounds", "bond_atoms"], -1],
    ):
        yield ["refinement.enumerate", [change], key, 6, None]
    # The first problem of two.
    yield ["refinement.enumerate", [[["bounds", "bond_atoms"], None]], "", 0, None]
    yield ["refinement.enumerate", [[["bounds", "bond_atoms"], None]], "", 1, None]
    yield [
        "refinement.enumerate",
        [[["time_representatives", "pre_deadline"]], [["command_ids", "open_bounty"]]],
        key,
        1,
        None,
    ]
    yield [
        "refinement.enumerate",
        [[["time_representatives", "at_deadline"]], [["command_ids", "open_bounty"]]],
        key,
        1,
        None,
    ]


# States by their values in the order of STATE_ORDER, with short names of the time classes.
SHORT = {
    "pre": "pre_deadline",
    "at": "at_deadline",
    "window": "challenge_window",
    "post": "post_challenge_window",
    "late": "post_resolution_deadline",
    "-": "none",
}


def _states(text: str) -> list[list[Any]]:
    states = []
    for line in text.strip().splitlines():
        values: list[Any] = [int(word) if word.isdigit() else SHORT.get(word, word) for word in line.split()]
        states.append([*values[:8], bool(values[8]), bool(values[9]), values[10]])
    return states


# Of the 801 states without a processed command that break no invariant, one for each of the 34 groups that some command
# at some time tells apart. Commands lead from the initial state to only some of them.
VALID_STATES = _states("""
draft 0 - - 0 - - 0 0 0 0
open 1000 - - 0 - - 0 0 0 0
open 1000 pending pre 0 - - 0 0 0 0
open 1000 pending pre 0 open pre 50 0 0 0
open 1000 pending pre 0 open window 50 0 0 0
open 1000 pending pre 0 open post 50 0 0 0
open 1000 pending pre 0 upheld pre 0 0 0 0
open 1000 pending pre 0 rejected pre 0 0 0 0
open 1000 pending pre 100 - - 0 0 0 0
open 1000 pending pre 100 open pre 50 0 0 0
open 1000 pending pre 100 open window 50 0 0 0
open 1000 pending pre 100 open post 50 0 0 0
open 1000 pending pre 100 upheld pre 0 0 0 0
open 1000 pending pre 100 rejected pre 0 0 0 0
open 1000 verified pre 0 - - 0 0 0 0
open 1000 verified pre 0 open pre 50 0 0 0
open 1000 verified pre 0 open window 50 0 0 0
open 1000 verified pre 0 open post 50 0 0 0
open 1000 verified pre 0 upheld pre 0 0 0 0
open 1000 verified pre 0 rejected pre 0 0 0 0
open 1000 verified pre 100 open pre 50 0 0 0
open 1000 verified pre 100 open window 50 0 0 0
open 1000 verified pre 100 open post 50 0 0 0
open 1000 rejected pre 0 - - 0 0 0 0
open 1000 rejected pre 0 open pre 50 0 0 0
open 1000 rejected pre 0 open window 50 0 0 0
open 1000 rejected pre 0 open post 50 0 0 0
open 1000 rejected pre 0 upheld pre 0 0 0 0
open 1000 rejected pre 0 rejected pre 0 0 0 0
payable 1000 verified pre 0 - - 0 1 0 0
payable 1000 verified pre 100 - - 0 1 0 0
settled 0 verified pre 0 - - 0 1 1 0
expired 0 - - 0 - - 0 0 0 0
canceled 0 - - 0 - - 0 0 0 0
""")
# Of the 66 states that commands reach, one for each of the 20 groups that some commands tell apart.
REACHED_STATES = _states("""
draft 0 - - 0 - - 0 0 0 0
open 1000 - - 0 - - 0 0 0 1
open 1000 pending pre 100 - - 0 0 0 3
expired 0 - - 0 - - 0 0 0 33
canceled 0 - - 0 - - 0 0 0 129
open 1000 verified pre 100 - - 0 0 0 7
open 1000 rejected pre 0 - - 0 0 0 7
expired 0 pending pre 0 - - 0 0 0 35
open 1000 verified pre 100 open pre 50 0 0 15
open 1000 verified pre 100 open window 50 0 0 15
payable 1000 verified pre 100 - - 0 1 0 39
expired 0 rejected pre 0 - - 0 0 0 39
open 1000 rejected pre 0 upheld pre 0 0 0 31
open 1000 verified pre 100 rejected pre 0 0 0 31
payable 1000 verified pre 100 rejected pre 0 1 0 47
settled 0 verified pre 0 - - 0 1 1 103
expired 0 rejected pre 0 upheld pre 0 0 0 63
payable 1000 verified pre 100 rejected pre 0 1 0 63
settled 0 verified pre 0 rejected pre 0 1 1 111
settled 0 verified pre 0 rejected pre 0 1 1 127
""")
# Together these states break every invariant that a state can break, each one without each other one,
# and any two together that occur together.
BROKEN_STATES = _states("""
expired 1000 rejected pre 100 open pre 50 1 1 0
open 0 - - 0 upheld pre 50 1 1 0
settled 1000 - - 0 open pre 0 0 0 0
canceled 1000 pending pre 100 upheld pre 50 1 0 0
payable 0 rejected pre 100 open pre 0 0 0 0
draft 1000 rejected pre 100 upheld pre 50 1 0 0
canceled 1000 - - 0 open pre 0 1 1 0
settled 1000 rejected pre 100 upheld pre 50 0 0 0
open 0 pending pre 0 open pre 0 1 1 0
expired 1000 - - 0 upheld pre 50 1 0 0
draft 1000 - - 0 open pre 0 1 1 0
payable 0 - - 0 upheld pre 50 0 1 0
expired 1000 pending pre 100 open pre 0 1 0 0
open 0 rejected pre 100 open pre 0 1 0 0
payable 0 rejected pre 0 open pre 50 1 1 0
settled 1000 - - 0 - - 0 1 0 0
open 1000 rejected pre 100 - - 0 1 1 0
canceled 1000 rejected pre 100 - - 0 1 0 0
payable 1000 - - 0 open pre 50 1 0 0
settled 0 - - 0 - - 0 0 1 0
settled 1000 rejected pre 0 - - 0 1 1 0
settled 0 rejected pre 0 - - 0 1 0 0
draft 0 pending pre 0 - - 0 1 0 0
settled 1000 pending pre 0 - - 0 1 0 0
open 0 - - 0 - - 0 0 1 0
payable 0 pending pre 0 open pre 50 1 0 0
payable 1000 - - 0 - - 0 0 0 0
expired 1000 - - 0 - - 0 0 0 0
draft 1000 - - 0 - - 0 0 0 0
canceled 1000 - - 0 - - 0 0 0 0
expired 0 verified pre 0 - - 0 1 0 0
canceled 0 pending pre 0 - - 0 0 0 0
payable 0 - - 0 - - 0 1 0 0
draft 1000 pending pre 0 - - 0 1 0 0
""")


# These states show every outcome of a command at a time that the ones above show.
TELLING_STATES = _states("""
draft 0 - - 0 - - 0 0 0 0
open 1000 - - 0 - - 0 0 0 0
payable 1000 verified pre 100 rejected pre 0 1 0 63
open 1000 pending pre 0 open post 50 0 0 0
open 1000 verified pre 0 upheld pre 0 0 0 0
canceled 0 - - 0 - - 0 0 0 129
settled 0 verified pre 0 - - 0 1 1 103
open 1000 pending pre 0 open pre 50 0 0 0
open 1000 pending pre 0 - - 0 0 0 0
open 1000 verified pre 0 - - 0 0 0 0
""")
GONE = object()
# Of the 1,040 changes of one value that a profile allows here, one for each of the 93 groups that some command in some
# state tells apart, with the numbers of the telling states that tell it from the other groups.
TELLING_CHANGES: list[tuple[str, Any, str]] = [
    ("bounds.bond_atoms", 0, "12"), ("bounds.bond_atoms", -1, "0"), ("bounds.deposit_atoms", 0, "93"),
    ("bounds.reward_atoms", 0, "10"), ("bounds.reward_atoms", 1001, "2"), ("identities.recipe_ref", A_REF, "13"),
    ("bounty_terms.accepted_verifier_refs", [A_REF], "3"), ("bounty_terms.challenge_window_seconds", 0, "3"),
    ("bounty_terms.challenge_window_seconds", LATE, "0"), ("bounty_terms.challenge_window_seconds", 101, "3"),
    ("bounty_terms.challenge_window_seconds", 200, "1"), ("bounty_terms.deadline_epoch_s", 0, "1"),
    ("bounty_terms.deadline_epoch_s", LATE, "0"), ("bounty_terms.deadline_epoch_s", 1001, "1"),
    ("bounty_terms.deadline_epoch_s", 999, "1"), ("bounty_terms.deadline_epoch_s", 2000, "0"),
    ("bounty_terms.deadline_epoch_s", 100, "1"), ("bounty_terms.deadline_epoch_s", 101, "1"),
    ("bounty_terms.deadline_epoch_s", 1050, "1"), ("bounty_terms.deadline_epoch_s", 1100, "1"),
    ("bounty_terms.deadline_epoch_s", 1101, "1"), ("bounty_terms.deadline_epoch_s", 1149, "1"),
    ("bounty_terms.deadline_epoch_s", 1200, "1"), ("bounty_terms.minimum_submission_bond_atoms", 101, "12"),
    ("bounty_terms.reward_atoms", 1001, "02"), ("identities.sponsor_ref", "", "0"), ("command_ids", {}, "0"),
    ("command_ids.advance_bounty", GONE, "0"), ("command_ids.advance_bounty", 0, "0"),
    ("command_ids.advance_bounty", "cmd-open", "5"), ("command_ids.cancel_bounty", GONE, "0"),
    ("command_ids.cancel_bounty", 0, "0"), ("command_ids.cancel_bounty", "cmd-open", "2"),
    ("command_ids.open_bounty", GONE, "0"), ("command_ids.open_bounty", 0, "0"),
    ("command_ids.open_challenge", GONE, "0"), ("command_ids.open_challenge", 0, "3"),
    ("command_ids.open_challenge", "cmd-open", "5"), ("command_ids.resolve_challenge", GONE, "0"),
    ("command_ids.resolve_challenge", 0, "0"), ("command_ids.resolve_challenge", "cmd-open", "5"),
    ("command_ids.settle_bounty", GONE, "0"), ("command_ids.settle_bounty", 0, "06"),
    ("command_ids.settle_bounty", "cmd-open", "2"), ("command_ids.submit_candidate", GONE, "0"),
    ("command_ids.submit_candidate", 0, "0"), ("command_ids.submit_candidate", "cmd-open", "5"),
    ("command_ids.verify_submission", GONE, "0"), ("command_ids.verify_submission", 0, "0"),
    ("command_ids.verify_submission", "cmd-open", "5"), ("identities.challenge_evidence_refs.0", GONE, "9"),
    ("identities.challenge_id", "", "0"), ("identities.challenger_ref", "", "2"),
    ("identities.evidence_refs.0", GONE, "1"), ("identities.settlement_ref", "", "6"),
    ("identities.submission_id", "", "0"), ("identities.submitter_ref", "", "0"),
    ("identities.verifier_ref", A_REF, "2"), ("market_policy.challenge_resolution_seconds", 0, "3"),
    ("market_policy.challenge_resolution_seconds", -1, "0"),
    ("market_policy.challenge_resolution_seconds", 1100, "7"),
    ("market_policy.challenge_resolution_seconds", 1001, "7"),
    ("market_policy.minimum_challenge_deposit_atoms", 51, "93"), ("market_policy.slashable_findings.0", " ", "9"),
    ("time_representatives.at_deadline", GONE, "0"), ("time_representatives.at_deadline", False, "0"),
    ("time_representatives.at_deadline", True, "0"), ("time_representatives.at_deadline", 0, "1"),
    ("time_representatives.at_deadline", -1, "3"), ("time_representatives.at_deadline", LATE, "0"),
    ("time_representatives.at_deadline", 2000, "3"), ("time_representatives.at_deadline", 1149, "3"),
    ("time_representatives.challenge_window", GONE, "0"), ("time_representatives.challenge_window", 0, "0"),
    ("time_representatives.challenge_window", -1, "3"), ("time_representatives.challenge_window", LATE, "0"),
    ("time_representatives.challenge_window", 2100, "3"), ("time_representatives.post_challenge_window", GONE, "0"),
    ("time_representatives.post_challenge_window", 0, "0"), ("time_representatives.post_challenge_window", -1, "3"),
    ("time_representatives.post_challenge_window", LATE, "0"),
    ("time_representatives.post_challenge_window", 1001, "3"),
    ("time_representatives.post_resolution_deadline", GONE, "0"),
    ("time_representatives.post_resolution_deadline", 0, "0"),
    ("time_representatives.post_resolution_deadline", LATE, "0"),
    ("time_representatives.post_resolution_deadline", 1001, "1"), ("time_representatives.pre_deadline", GONE, "0"),
    ("time_representatives.pre_deadline", -1, "2"), ("time_representatives.pre_deadline", LATE, "0"),
    ("time_representatives.pre_deadline", LATE - 1, "3"), ("time_representatives.pre_deadline", 1001, "7"),
    ("time_representatives.pre_deadline", 1100, "7"), ("time_representatives.pre_deadline", 1149, "3"),
]  # fmt: skip


def _changed_profile_cases() -> Iterator[list[Any]]:
    everything = [CHALLENGED | {"payable": True, "settled": True, "processed_command_mask": 255}, PENDING, STATE]
    for place, new, numbers in TELLING_CHANGES:
        path = [int(step) if step.isdigit() else step for step in place.split(".")]
        changes = [[path] if new is GONE else [path, new]]
        yield ["refinement.validate", changes, [[state[name] for name in STATE_ORDER] for state in everything]]
        yield ["refinement.tour", changes, [TELLING_STATES[int(number)] for number in numbers]]


def cases() -> Iterator[list[Any]]:
    yield ["refinement.built_in"]
    yield from _load_cases()
    yield from _problem_cases()
    for state in (
        STATE,
        PENDING,
        CHALLENGED,
        {**CHALLENGED, "bond_atoms": 2**200, "processed_command_mask": 0b10100101},
    ):
        yield ["refinement.state", state]
    for command in COMMANDS:
        yield ["refinement.command", command]
    for receipt in RECEIPTS:
        yield ["refinement.receipt", receipt]
    yield [
        "refinement.receipt",
        changed(RECEIPTS[0], [[["statement", "evidence_refs", 1], A], [["statement", "evidence_refs", 2], A]]),
    ]
    yield from _apply_cases()
    yield from _concretize_cases()
    yield ["refinement.validate", [], BROKEN_STATES + VALID_STATES + REACHED_STATES]
    yield ["refinement.tour", [], [["no phase", *VALID_STATES[0][1:]]]]
    yield ["refinement.tour", [], VALID_STATES]
    yield ["refinement.tour", [], REACHED_STATES]
    yield from _changed_profile_cases()
    for walk in WALKS:
        yield ["refinement.walk", [], walk]
    yield from _session_cases()
    yield from _enumerate_cases()


# Times at and next to every limit that the profile's times and deadlines have, and the limits of a time itself.
NEAR_TIMES = (
    0,
    1,
    99,
    100,
    101,
    999,
    1000,
    1001,
    1050,
    1099,
    1100,
    1101,
    1149,
    1150,
    1151,
    1199,
    1200,
    1201,
    2000,
    LATE - 1,
    LATE,
)


@cache
def _machine() -> list[tuple[Fields, list[list[Any]]]]:
    """Every state that commands reach, with the steps that lead on from it."""
    adapter, states, known = _adapter([]), [STATE], {json.dumps(STATE)}
    machine = []
    for state in states:
        steps = []
        for number, command in enumerate(COMMANDS):
            command = adapter.signed(state, command)
            for time in TIMES:
                response = adapter.ask("step", state, command, adapter.time(time))
                if response.decision_kind is not ap.AdapterDecisionKind.REJECT:
                    steps.append([number, time])
                    following = thaw_json(response.post_state)
                    if json.dumps(following) not in known:
                        known.add(json.dumps(following))
                        states.append(following)
        machine.append((state, steps))
    return machine


@cache
def _steps() -> list[tuple[Fields, list[Any]]]:
    """Every accepted step, with the state where it starts."""
    return [(state, step) for state, steps in _machine() for step in steps]


@cache
def _damager(kind: str, number: int = 0) -> Damager:
    objects = {"profile": [SEMANTIC], "state": [STATE, PENDING, CHALLENGED], "command": COMMANDS, "receipt": RECEIPTS}
    return Damager(objects[kind][number], lambda value: CHECKS[kind](freeze_json(value)))


def _random_changes(rng: random.Random) -> list[Change]:
    """Changes of the profile, most of which it allows."""
    kind = rng.random()
    if kind < 0.45:
        return []
    changes: list[Change] = []
    for _ in range(rng.choice((1, 1, 1, 2, 3))):
        kind = rng.random()
        if kind < 0.35:
            place, new, _ = rng.choice(TELLING_CHANGES)
            path = [int(step) if step.isdigit() else step for step in place.split(".")]
            change = [path] if new is GONE else [path, new]
        elif kind < 0.6:
            place = rng.choice([["time_representatives", rng.choice((*TIMES, "extra"))]] * 3 + [
                ["bounty_terms", "deadline_epoch_s"], ["bounty_terms", "challenge_window_seconds"],
                ["market_policy", "challenge_resolution_seconds"],
            ])  # fmt: skip
            change = [place, rng.choice(NEAR_TIMES)]
        elif kind < 0.7:
            name = rng.choice(list(SEMANTIC["bounds"]))
            place = rng.choice(
                (["bounds", name], ["bounty_terms", "reward_atoms"], ["market_policy", "minimum_bounty_atoms"])
            )
            change = [place, rng.choice((0, 1, 49, 50, 51, 99, 100, 101, 999, 1000, 1001, 2**128 - 1, 2**128, -1))]
        elif kind < 0.97:
            change = rng.choice(_damager("profile").harmless)[0]
        else:
            change = rng.choice(_damager("profile").damages)[0]
        if len(changes) == 0 or (len(change[0]) > 1 and all(len(path) > 1 for path, *_ in changes)):
            changes.append(change)
    try:
        changed(SEMANTIC, changes)
    except (IndexError, KeyError, TypeError):  # an earlier change removed the place
        return changes[:1]
    return changes


def _random_state(rng: random.Random) -> Fields:
    kind = rng.random()
    if kind < 0.35:
        return rng.choice(_machine())[0]
    if kind < 0.65:
        mask = rng.choice((0, 0, 0, 1, rng.randrange(256)))
        return {**_named(rng.choice(VALID_STATES + REACHED_STATES)), "processed_command_mask": mask}
    if kind < 0.8:
        submission = rng.choice(("none", "pending", "verified", "rejected"))
        challenge = rng.choice(("none", "open", "upheld", "rejected"))
        return _in(
            rng.choice(("draft", "open", "open", "payable", "settled", "expired", "canceled")),
            rng.choice((0, 1000, 1000, rng.randrange(1002))),
            submission, "none" if submission == "none" else rng.choice(TIMES), rng.choice((0, 0, 100, rng.randrange(102))),
            challenge, "none" if challenge == "none" else rng.choice(TIMES), rng.choice((0, 0, 50, rng.randrange(52))),
            rng.random() < 0.5, rng.random() < 0.5, rng.randrange(256),
        )  # fmt: skip
    return _damager("state", rng.randrange(3))(rng)


def _random_command(rng: random.Random, adapter: _Adapter, state: Any) -> Any:
    number = rng.choice((*range(10), 2, 3, 5, 6))
    if rng.random() < 0.06:
        return _damager("command", number)(rng)
    command = COMMANDS[number]
    if not isinstance(adapter.bound, ap.InvalidInput):
        try:
            command = adapter.signed(state, command)
        except (KeyError, TypeError, ValueError):  # not a state
            pass
    receipt = command.get("verifier_receipt")
    if receipt and rng.random() < 0.25:
        damage = rng.random()
        if damage < 0.2:
            command = {name: value for name, value in command.items() if name != "verifier_receipt"}
        elif damage < 0.7:
            name = rng.choice(("verifier_receipt", "statement"))
            change = [
                [
                    *(["verifier_receipt"] if name == "statement" else []),
                    name,
                    rng.choice((*receipt, *receipt["statement"])),
                ],
                rng.choice(KINDS),
            ]
            command = changed(command, [change])
        elif damage < 0.8:
            name = rng.choice(HEX_FIELDS)
            command = changed(command, [[["verifier_receipt", name], rng.choice(_hex_texts(receipt[name]))]])
        else:
            command = {**command, "verifier_receipt": _damager("receipt", rng.randrange(2))(rng)}
    elif rng.random() < 0.04:
        command = {**command, "verifier_receipt": rng.choice((*RECEIPTS, None, [], {}))}
    return command


def _random_question(rng: random.Random, adapter: _Adapter) -> list[Any]:
    if not isinstance(adapter.bound, ap.InvalidInput) and rng.random() < 0.45:
        # A step that the built-in profile accepts.
        state, (number, name) = rng.choice(_steps())
        return ["step", state, adapter.signed(state, COMMANDS[number]), [name, max(adapter.time(name)[1], 0)]]
    state = _random_state(rng)
    time = [rng.choice(TIMES), 0] if isinstance(adapter.bound, ap.InvalidInput) else adapter.time(rng.choice(TIMES))
    time[1] = max(time[1], 0)
    if rng.random() < 0.05:
        time[1] = rng.choice(NEAR_TIMES)
    if rng.random() < 0.05:
        time[0] = rng.choice(("extra", "none", "é"))
    command = None if rng.random() < 0.15 else _random_command(rng, adapter, state)
    operation = "validate_state" if command is None else "step"
    question = [operation, state, command, time]
    if rng.random() < 0.05:
        question += [rng.choice((None, A)), rng.choice((None, A))]
    return question


def _random_line(rng: random.Random, adapter: _Adapter) -> bytes:
    _, state, command, time, *_ = _random_question(rng, adapter)
    others: Fields = {"binding_hash": adapter.binding.hash()}
    if rng.random() < 0.1:
        others[
            rng.choice(
                ("schema", "request_id", "case_id", "binding_hash", "expected_pre_state_hash", "operation", "extra")
            )
        ] = rng.choice(KINDS)
    try:
        line = _line(state, command, time, **others)
    except (TypeError, ValueError):  # a float, which has no canonical bytes
        return b"{}\n"
    return line[:-1] + rng.choice((b"\r\n", b"", b" \n")) if rng.random() < 0.05 else line


def _random_walk(rng: random.Random, changes: list[Change]) -> list[Any]:
    """Mostly steps that the built-in profile accepts."""
    onward = {json.dumps(state): steps for state, steps in _machine()}
    adapter, state, walk = _adapter([]), STATE, []
    for _ in range(rng.randrange(1, 11)):
        steps = onward[json.dumps(state)]
        if steps and rng.random() < 0.8:
            # Without the steps that end most bounties, if there are others.
            longer = [step for step in steps if COMMANDS[step[0]]["kind"] not in ("advance_bounty", "cancel_bounty")]
            number, time = rng.choice(longer if longer and rng.random() < 0.8 else steps)
            state = thaw_json(
                adapter.ask("step", state, adapter.signed(state, COMMANDS[number]), adapter.time(time)).post_state
            )
        else:
            number, time = rng.randrange(10), rng.choice(TIMES)
        walk.append([number, time])
    return ["refinement.walk", changes, walk]


def _random_load(rng: random.Random) -> list[Any]:
    manifest = MANIFEST
    for _ in range(rng.choice((0, 0, 1, 1, 2))):
        path = rng.choice([list(path) for path in places(manifest) if path])
        new = rng.choice(([], [rng.choice((*KINDS, CLAIMED, "x/y", "x ", "z.", MANIFEST["commit"]))]))
        manifest = changed(manifest, [[path, *new]])
    files = manifest.get("files")
    sources = dict(SOURCES)
    for file in files if isinstance(files, list) else []:
        if isinstance(file, dict) and isinstance(file.get("path"), str) and rng.random() < 0.9:
            sources.setdefault(file["path"], rng.choice(("1", "é", "")))
    if rng.random() < 0.2:
        sources[rng.choice(list(SOURCES))] = rng.choice(("1", "é", "1\r\n", "\0"))
    text = json.dumps(manifest, indent=rng.choice((None, 1))).encode()
    if rng.random() < 0.3:
        text = text.replace(b"\n", rng.choice((b"\r\n", b"\r")))
    if rng.random() < 0.1:
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice((b"", b"\r", b"\xff", b",", b'"')) + text[at + rng.randrange(2) :]
    return ["refinement.load", None, text.hex(), sources]


def _random_bounty(rng: random.Random, adapter: _Adapter) -> Any:
    """A bounty that an abstract state stands for, or one close to it."""
    try:
        concrete = market_adapter.concretize_state(adapter.market, _state(_random_state(rng)))
    except (KeyError, TypeError, ValueError):
        return None
    if not _is_held(concrete):
        return None
    bounty = market_calls.shown(concrete)
    for name, time in (("submissions", "submitted_at"), ("challenges", "opened_at")):
        if bounty[name] and rng.random() < 0.3:
            other = {**bounty[name][0], time: rng.choice(NEAR_TIMES[:-1])}
            if rng.random() < 0.5:
                other[f"{name[:-1]}_id"] = "other"
            bounty[name].insert(rng.randrange(2), other)
    return bounty


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.05:
        return _random_load(rng)
    if kind < 0.2:
        name = rng.choice(("profile", "state", "command", "receipt"))
        value = _damager(name, rng.randrange({"profile": 1, "state": 3, "command": 10, "receipt": 2}[name]))(rng)
        if name != "profile" and rng.random() < 0.7:
            return [f"refinement.{name}", value]
        return ["refinement.problems", name, value, [[]]]
    changes = _random_changes(rng)
    try:
        adapter = _adapter(changes)
    except (TypeError, ValueError):  # a value that no profile can have
        return ["refinement.apply", changes, "validate_state", STATE, None, ["x", 0]]
    if kind < 0.28:
        return _random_walk(rng, changes)
    if kind < 0.33:
        return [
            "refinement.session",
            changes,
            b"".join(_random_line(rng, adapter) for _ in range(rng.randrange(1, 4))).decode(),
        ]
    if kind < 0.332:
        budget = rng.choice((0, 1, 1, 2, 3))
        return [
            "refinement.enumerate",
            changes,
            rng.choice((SEED, SEED, SEED, SEED[1:], bytes(32))).hex(),
            budget,
            None,
        ]
    if kind < 0.42:
        return ["refinement.concretize", changes, _random_state(rng)]
    if kind < 0.47 and (bounty := _random_bounty(rng, adapter)):
        return ["refinement.project", changes, bounty]
    if kind < 0.5:
        return ["refinement.statement", [], _random_state(rng), rng.choice(COMMANDS)]
    if kind < 0.52:
        return ["refinement.apply_unbound", changes, _random_changes(rng) if rng.random() < 0.5 else changes]
    return ["refinement.apply", changes, *_random_question(rng, adapter)]
