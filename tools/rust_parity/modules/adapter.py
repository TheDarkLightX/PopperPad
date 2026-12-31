"""The data-only adapter: its protocol values, and the strict reading and answering of request lines.

Bytes travel as runs, ``[[hexadecimal text, repetitions], ...]``, so that a line of a megabyte stays short.
"""

from __future__ import annotations

import io
import json
import random
import re
import unicodedata
from collections.abc import Iterable, Iterator
from itertools import combinations, product
from types import FunctionType
from typing import Any

from popperpad.core import adapter_protocol as ap
from popperpad.core.codec import CANONICAL_JSON_VERSION, canonical_hash
from popperpad.core.values import freeze_json, thaw_json
from popperpad.shells import data_adapter_jsonl as shell

Fields = dict[str, Any]
Runs = list[list[Any]]

A, B = "sha256:" + "a" * 64, "sha256:" + "b" * 64
BINDING = ap.AdapterBinding(ap.BINDING_SCHEMA, A, B, None, ap.ADAPTER_PROTOCOL_VERSION, "parity")


def _adapter(_profile: None, binding: ap.AdapterBinding, request: ap.AdapterRequest) -> ap.AdapterResponse:
    """Stands in for the market adapter. Its answers show every part of the request."""
    if request.binding_hash != binding.hash():
        detail = f"expected {binding.hash()}, got {request.binding_hash}"
        invalid = ap.InvalidInput(ap.InvalidInputCode.BINDING_MISMATCH, "$.binding_hash", detail)
        return ap.build_invalid_input_response(request=request, invalid=invalid, pre_state=request.state, pre_state_hash=A)
    return ap.build_response(
        request=request,
        decision_kind=ap.AdapterDecisionKind.ACCEPT,
        reason_code=None,
        reason_details={},
        pre_state=request.state,
        pre_state_hash=request.expected_pre_state_hash,
        post_state=request.state if request.command is None else request.command,
        post_state_hash=request.expected_pre_state_hash,
        effect_plan_hash=B,
        receipt=request.execution_context.as_json(),
        projection_warnings=(request.operation.value,),
    )


def with_names(function: FunctionType, **names: Any) -> FunctionType:
    """The reference's function with other values for a few of the names it uses."""
    return FunctionType(function.__code__, {**function.__globals__, **names}, argdefs=function.__defaults__)


_process_line = with_names(shell.process_line, apply_data_adapter=_adapter)
_run_shell = with_names(
    shell.run_jsonl_shell,
    load_profile=lambda: None,
    load_binding=lambda _profile: BINDING,
    bind_market_adapter=lambda _profile, binding: binding,
    apply_bound_adapter=lambda binding, request: _adapter(None, binding, request),
)


def _bytes(runs: Runs) -> bytes:
    return b"".join(bytes.fromhex(text) * count for text, count in runs)


def _parse(runs: Runs) -> Any:
    try:
        return {"parsed": shell.parse_canonical_json(_bytes(runs))}
    except shell.StrictJSONParseError as error:
        return {"refused": [error.code.value, "$", str(error)]}


def _run(runs: Runs) -> str:
    out = io.BytesIO()
    _run_shell(io.BytesIO(_bytes(runs)), out)
    return out.getvalue().decode("utf-8")


class _Chunks:
    def __init__(self, chunks: Iterable[str]) -> None:
        self._chunks = iter(chunks)

    def readline(self, _limit: int) -> bytes:
        return bytes.fromhex(next(self._chunks, ""))


def _oversized(chunks: list[str]) -> str:
    return shell._hash_oversized_jsonl_payload(bytes.fromhex(chunks[0]), _Chunks(chunks[1:]))


def _shown(value: Any) -> Any:
    shown = thaw_json(value.as_json())
    return {"json": shown, "hash": value.hash()} if hasattr(value, "hash") else shown


def _invalid(code: str, field_path: str, detail: str) -> ap.InvalidInput:
    return ap.InvalidInput(ap.InvalidInputCode(code), field_path, detail)


def _source_file(path: str, sha256: str) -> list[str]:
    binding = ap.SourceFileBinding(path, sha256)
    return [binding.path, binding.sha256]


def read_manifest(fields: Fields) -> ap.SourceManifest:
    return ap.SourceManifest(**{**fields, "files": tuple(ap.SourceFileBinding(*pair) for pair in fields["files"])})


def _profile(fields: Fields) -> ap.DataAdapterProfile:
    semantic, nonclaims = freeze_json(fields["semantic_profile"]), tuple(fields["explicit_nonclaims"])
    return ap.DataAdapterProfile(**{**fields, "semantic_profile": semantic, "explicit_nonclaims": nonclaims})


def _request(fields: Fields) -> ap.AdapterRequest:
    return ap.AdapterRequest(**{
        **fields,
        "execution_context": ap.ExecutionContext(**fields["execution_context"]),
        "operation": ap.AdapterOperation(fields["operation"]),
        "state": freeze_json(fields["state"]),
        "command": freeze_json(fields["command"]),
    })


def _response(fields: Fields) -> ap.AdapterResponse:
    kind = ap.AdapterDecisionKind(fields["decision_kind"])
    return ap.AdapterResponse(**{**freeze_json(fields), "decision_kind": kind})


def _boundary(fields: Fields) -> ap.BoundaryFailureResponse:
    kind = ap.AdapterDecisionKind(fields["decision_kind"])
    return ap.BoundaryFailureResponse(**{**freeze_json(fields), "decision_kind": kind})


def _build_response(request: Fields, decision: Fields) -> ap.AdapterResponse:
    kind = ap.AdapterDecisionKind(decision["decision_kind"])
    return ap.build_response(**{**freeze_json(decision), "decision_kind": kind}, request=_request(request))


def _build_invalid(request: Fields, invalid: list[str], pre_state: Fields, pre_state_hash: str) -> ap.AdapterResponse:
    return ap.build_invalid_input_response(
        request=_request(request), invalid=_invalid(*invalid), pre_state=freeze_json(pre_state), pre_state_hash=pre_state_hash
    )


def _build_boundary(binding_hash: str, input_bytes_hash: str, invalid: list[str]) -> ap.BoundaryFailureResponse:
    return ap.build_boundary_failure_response(
        binding_hash=binding_hash, input_bytes_hash=input_bytes_hash, invalid=_invalid(*invalid)
    )


def _constants() -> Fields:
    names = [name for name in vars(ap) if name.endswith(("_SCHEMA", "_DOMAIN", "_VERSION"))]
    enums = (ap.AdapterOperation, ap.AdapterDecisionKind, ap.InvalidInputCode)
    return {
        **{name: getattr(ap, name) for name in names},
        **{enum.__name__: [member.value for member in enum] for enum in enums},
        "limits": [shell.MAX_REQUEST_BYTES, shell.MAX_REQUEST_DEPTH],
    }


CALLS = {
    "constants": _constants,
    "parse": _parse,
    "process_line": lambda runs: _process_line(_bytes(runs), None, BINDING).decode("utf-8"),
    "run_shell": _run,
    "strip": lambda data: shell._strip_jsonl_delimiter(bytes.fromhex(data)).hex(),
    "oversized": _oversized,
    "invalid_input": lambda *parts: _shown(_invalid(*parts)),
    "source_file": _source_file,
    "manifest": lambda fields: _shown(read_manifest(fields)),
    "profile": lambda fields: _shown(_profile(fields)),
    "binding": lambda fields: _shown(ap.AdapterBinding(**fields)),
    "context": lambda fields: _shown(ap.ExecutionContext(**fields)),
    "request": lambda fields: _shown(_request(fields)),
    "response": lambda fields: _shown(_response(fields)),
    "boundary": lambda fields: _shown(_boundary(fields)),
    "build_response": lambda *parts: _shown(_build_response(*parts)),
    "build_invalid": lambda *parts: _shown(_build_invalid(*parts)),
    "build_boundary": lambda *parts: _shown(_build_boundary(*parts)),
}

# Valid values, and for each field the values that break one rule each. A field may break several rules, and rules of
# two fields may be broken at once: which one is reported is part of the behaviour.

MISSING = "<missing>"
CONTEXT = {"now_epoch_s": 1, "time_class": "open"}
REQUEST: Fields = {
    "schema": ap.REQUEST_SCHEMA,
    "protocol_version": "v1",
    "request_id": "r",
    "case_id": "c",
    "binding_hash": BINDING.hash(),
    "operation": "validate_state",
    "state": {"phase": "draft"},
    "command": None,
    "execution_context": CONTEXT,
    "expected_pre_state_hash": A,
}
STEP: Fields = {**REQUEST, "operation": "step", "command": {"kind": "open_bounty"}}
NOT_REFS = ("", A[:-1], A + "0", A.upper(), A + "\n", "sha256:" + "g" * 64)
LINE_DAMAGE: dict[str, tuple[Any, ...]] = {
    "schema": (1, "it's", ap.RESPONSE_SCHEMA),
    "protocol_version": (None, 'v2"\n', "V1"),
    "request_id": (1, "", " "),
    "case_id": (None, "", "\n"),
    "binding_hash": (1, A, *NOT_REFS),
    "operation": (True, "steps", "step", "it's"),
    "state": (None, [], "", {}),
    "command": (0, [], "x", {}, {"kind": "open_bounty"}),
    "execution_context": (
        None, [], {}, {"now_epoch_s": 1}, {"time_class": "open"}, {**CONTEXT, "b": 1, "a": 2}, {"time_class": 1, "z'": 1},
        *({"now_epoch_s": now, "time_class": time} for time in (1, "", "open") for now in (True, "1", -1, 0, 2**70)),
    ),
    "expected_pre_state_hash": (None, *NOT_REFS),
    "extra": (1,),
    "\u00e9'\n": ([],),
}
# One value for each check of the reader. All pairs of them tell every order of the checks from the right one.
LINE_PAIRS = (
    ("extra", 1), ("request_id", 1), ("case_id", 1), ("schema", 1), ("schema", "x"), ("protocol_version", 1),
    ("protocol_version", "x"), ("binding_hash", 1), ("operation", 1), ("operation", "x"), ("operation", "step"),
    ("state", 1), ("command", 1), ("command", {}), ("execution_context", 1), ("execution_context", {**CONTEXT, "x": 1}),
    ("execution_context", {"now_epoch_s": 1, "time_class": 1}), ("execution_context", {"now_epoch_s": 1, "time_class": ""}),
    ("execution_context", {"now_epoch_s": "1", "time_class": "x"}), ("expected_pre_state_hash", 1), ("binding_hash", MISSING),
)

MANIFEST: Fields = {
    "schema": ap.SOURCE_MANIFEST_SCHEMA, "repository": "a/b", "commit": "0123456789abcdef" * 2 + "0" * 8,
    "files": [["B", A], ["a/b.py", B], ["\u00e9", A]], "profile_hash": A, "codec_version": CANONICAL_JSON_VERSION,
}
PROFILE: Fields = {
    "schema": ap.PROFILE_SCHEMA, "profile_id": "p", "profile_version": "1", "protocol_version": "v1", "abstraction_id": "a",
    "codec_version": CANONICAL_JSON_VERSION, "semantic_profile": {"b": [1, {"x": None}], "a": True},
    "explicit_nonclaims": ["B", "a", "\u00e9"],
}
BINDING_FIELDS: Fields = {
    "schema": ap.BINDING_SCHEMA, "profile_hash": A, "source_manifest_hash": B, "model_ir_hash": None, "protocol_version": "v1",
    "adapter_implementation_id": "x",
}
VALUE_DAMAGE: dict[str, tuple[Fields, dict[str, tuple[Any, ...]]]] = {
    "manifest": (MANIFEST, {
        "schema": ("", ap.PROFILE_SCHEMA), "repository": ("",),
        "commit": ("", "0" * 39, "0" * 41, "A" * 40, "g" * 40, "0" * 40 + "\n"),
        "files": ([], [["b", A], ["b", B]], [["b", A], ["a", A]], [["b", A], ["a", A], ["b", A]], [["b", A], ["", ""]]),
        "profile_hash": NOT_REFS, "codec_version": ("", "popperpad-json-int-v1"),
    }),
    "profile": (PROFILE, {
        "schema": ("", ap.BINDING_SCHEMA), "profile_id": ("",), "profile_version": ("",), "protocol_version": ("", "v2"),
        "abstraction_id": ("",), "codec_version": ("", "v1"), "semantic_profile": ({},),
        "explicit_nonclaims": ([], ["b", "a"], ["a", "a"], ["b", "a", "b"], ["b", ""], ["", "a"], ["\ue000", "\U0001f600"], ["\U0001f600", "\ue000"]),
    }),
    "binding": (BINDING_FIELDS, {
        "schema": ("", ap.PROFILE_SCHEMA), "profile_hash": NOT_REFS, "source_manifest_hash": NOT_REFS, "model_ir_hash": (A, *NOT_REFS),
        "protocol_version": ("", "v2"), "adapter_implementation_id": ("",),
    }),
    "request": (REQUEST, {
        "schema": ("", ap.RESPONSE_SCHEMA), "protocol_version": ("", "v2"), "request_id": ("",), "case_id": ("",), "binding_hash": NOT_REFS,
        "operation": ("step",), "command": ({}, {"kind": 1}), "state": ({}, {"z": 1, "a": [{"\u00e9": "\u00e9"}, False]}),
        "execution_context": ({**CONTEXT, "time_class": ""}, {**CONTEXT, "now_epoch_s": -1}, {**CONTEXT, "now_epoch_s": 2**70}, {"time_class": "", "now_epoch_s": -1}),
        "expected_pre_state_hash": NOT_REFS,
    }),
}

STATE = {"n": 1, "on": [{"is": True}]}
_HEADER: Fields = {
    "schema": ap.RESPONSE_SCHEMA, "protocol_version": "v1", "request_id": "r", "case_id": "c", "binding_hash": A, "request_hash": B,
}
_OUTCOME: Fields = {
    "reason_code": None, "reason_details": {}, "pre_state": STATE, "pre_state_hash": A, "post_state": {"n": 2}, "post_state_hash": B,
    "effects": [{"kind": "pay"}, {}], "effect_plan_hash": A, "receipt": {"id": 1}, "state_violations": [{"code": "x"}],
    "projection_warnings": ["", "w"],
}
_REFUSED = {"code": "invalid_utf8", "field_path": "$", "detail": ""}
DECISIONS: dict[str, Fields] = {
    "accept": {**_OUTCOME, "decision_kind": "accept"},
    "committed_failure": {**_OUTCOME, "decision_kind": "committed_failure", "reason_code": "LATE"},
    "reject": {
        **_OUTCOME, "decision_kind": "reject", "reason_code": "WRONG_PHASE", "post_state": {"n": True, "on": [{"is": 1}]}, "post_state_hash": A,
        "effects": [], "effect_plan_hash": None, "receipt": None,
    },
    "invalid_input": {
        **_OUTCOME, "decision_kind": "invalid_input", "reason_code": "invalid_utf8", "reason_details": _REFUSED, "post_state": None,
        "post_state_hash": None, "effects": [], "effect_plan_hash": None, "receipt": None,
    },
}
_DETAILS = (
    {}, {**_REFUSED, "code": "unknown_field"}, {**_REFUSED, "field_path": ""}, {**_REFUSED, "field_path": 1}, {**_REFUSED, "detail": None},
    {**_REFUSED, "more": 1}, {"code": "invalid_utf8", "field_path": "$"}, {"code": "invalid_utf8", "field_path": "", "detail": 1},
    {"code": "invalid_utf8", "field_path": "$", "other": ""},
)
RESPONSE_DAMAGE: dict[str, tuple[Any, ...]] = {
    "schema": ("",), "protocol_version": ("v2",), "request_id": ("",), "case_id": ("",), "binding_hash": ("",), "request_hash": ("x",),
    "reason_code": (None, "", "nonsense", "unknown_field"), "reason_details": _DETAILS, "pre_state": ({},), "pre_state_hash": ("", B),
    "post_state": (None, {}, {"n": 2, "on": True}, {"n": 1, "off": True}), "post_state_hash": (None, B, "x"), "effects": ([], [{}]),
    "effect_plan_hash": (None, A, "x"), "receipt": (None, {}), "state_violations": ([],), "projection_warnings": ([],),
    "response_commitment": ("", A),
}
BOUNDARY: Fields = {
    "schema": ap.BOUNDARY_RESPONSE_SCHEMA, "protocol_version": "v1", "binding_hash": A, "input_bytes_hash": B,
    "decision_kind": "invalid_input", "reason_code": "invalid_utf8", "reason_details": _REFUSED,
}
BOUNDARY_DAMAGE: dict[str, tuple[Any, ...]] = {
    "schema": ("",), "protocol_version": ("",), "binding_hash": ("",), "input_bytes_hash": ("",), "decision_kind": ("reject", "accept"),
    "reason_code": ("", "nonsense", "unknown_field"), "reason_details": _DETAILS, "response_commitment": ("", A),
}


def _set(fields: Fields, *changes: tuple[str, Any]) -> Fields:
    changed = {**fields, **dict(changes)}
    return {name: value for name, value in changed.items() if value != MISSING}


def _committed(fields: Fields, domain: str, *changes: tuple[str, Any]) -> Fields:
    """The changed fields with the commitment that belongs to them, unless the commitment is changed too."""
    body = _set(fields, *(change for change in changes if change[0] != "response_commitment"))
    return {**body, "response_commitment": canonical_hash(domain, body), **dict(changes)}


def _damages(table: dict[str, tuple[Any, ...]]) -> list[tuple[str, Any]]:
    return [(name, value) for name, values in table.items() for value in values]


def _pairs(damages: Iterable[tuple[str, Any]]) -> Iterator[tuple[tuple[str, Any], ...]]:
    return (pair for pair in combinations(damages, 2) if pair[0][0] != pair[1][0])


def _neighbours(checks: list[tuple[str, Any]]) -> Iterator[tuple[tuple[str, Any], ...]]:
    """Damages for two checks, unless a check between them can be paired with both: then those two pairs imply the order."""
    for first, last in combinations(range(len(checks)), 2):
        names = {checks[first][0], checks[last][0]}
        if len(names) == 2 and all(name in names for name, _ in checks[first + 1 : last]):
            yield checks[first], checks[last]


def _encoded(value: Any) -> bytes:
    return json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8", "surrogatepass")


def _runs(data: bytes) -> Runs:
    return [[data.hex(), 1]]


def _text(text: str) -> Runs:
    return _runs(text.encode("utf-8"))


# Pieces of a line that break one rule of reading each. Every pair is recorded in both orders.
PIECES = {
    "float": [["312e35", 1]], "constant": _text("-Infinity"), "repeat": _text('{"a":1,"a":2}'), "long": [["31", 4_301]],
    "syntax": _text("x"),
    "half": _text('"\\ud800"'), "deep": [["5b", 65], ["5d", 65]], "space": _text(" 1"), "other": _text("1"),
}
ENDS = {"": [], "trailing": _text(" x"), "utf8": [["ff", 1]], "blank": _text(" \t")}


def _line(pieces: tuple[str, ...], end: str, *, nested: bool) -> Runs:
    inner = [run for index, name in enumerate(pieces) for run in (*([["2c", 1]] if index else []), *PIECES[name])]
    opening, closing = ('{"k":[', "]}") if nested else ("[", "]")
    return [*_text(opening), *inner, *_text(closing), *ENDS[end]]


TEXTS = (
    "", " ", " {}", "\ufeff{}", "{}", "[]", "null", "true", "false", "0", "-0", "1", "-1", "01", "1.0", "1e5", "-", "NaN", '"', '""', '"a',
    "{", "[",
    "[1", "[1,", "[1,]", "[1 2]", '{"a"', '{"a":', '{"a":1', '{"a":1,', '{"a":1,}', '{"a" 1}', "{a:1}", '{"a":1}', '{"b":1,"a":2}',
    '{"a":1 }', "{}{}", "[]]", "[}",
    '[{"a":1,"a":2}', '{"a":1,"a":2', '{"a":{"b":1,"b":2},"a":1}', '{"a":1,"b":1,"b":1,"a":1}', '{"":1,"":2}', "[1.5", "[1.5,NaN]",
    "[NaN,1.5]", "-Infinity]",
    '"\\u0041"', '"\\u00e9"', '"\u00e9"', '"\\/"', '"/"', '"\\n"', '"\\u000a"', '"\\u001f"', '"\\u001F"', '"\x7f"', '"\\u007f"', '"\u2028"',
    '"\\"\\\\"', '"\n"', '"\x00"',
    '"\\x"', '"\\', '"\\u12', '"\\u12g4"', '"\\ud83d\\ude00"', '"\U0001f600"', '{"\u00e9":1,"z":2}', '{"z":2,"\u00e9":1}',
    '{"\ue000":1,"\U0001f600":2}', '{"\U0001f600":2,"\ue000":1}',
)
HALVES = (
    '"\\ud800"', '"\\udfff"', '"\\ud800\\ud801"', '"\\udc00\\ud800"', '"\\ud800a\\ud801"', '"\\ud83d\\ud83d\\ude00"', '"\\ud800\\u0041"',
    '"\\udbff\\udfff"', '"\\ud800\\udfff"', '"\\udbff\\udc00"', '"\\ud800\\n"', '"a\u00e9\U0001f600\\"\\udbff"',
    '["\\ufffd","\ufffd\\ud800"]', '{"\\ud800":1,"\\ud801":2}', '{"\\ud800":1,"\\ud800":2}', '{"\\ud801":1,"\\ud800":2}',
    '{"\\ud800":1,"\\ufffd":2}', '{"\ue000":"\\ud801","\\ud800":1}',
    '{"\U0001f600":"\\ud801","\\ud800":1}', '{"\\ud7ff":"\\ud801","\\ud800":1}',
    '{"it\'s\\ud800":1,"it\'s\\ud800":1}', '{"\u00e9\\ud800\u00ad":1,"\u00e9\\ud800\u00ad":1}',
    '{"b":"\\ud800","a":[1,"\\udead"]}', '"\\ud800" x', '["\\ud800",1.5]', '["\\ud800",x]', '["\\ud800"', '"\\ud800\\u12"', '"\\ud800\\x"',
    '"\\ud800', '{"\u00e9":1,"\u00e9":2}', '{"\x7f":1,"\x7f":2}',
    '{"\\ud83d\\ude00":1,"\U0001f600":2}', '{"a\'\\"b":1,"a\'\\"b":1}', '{"\\\\":1,"\\\\":1}', '{"\u0800":1,"\u0800":1}',
    '{"\U0010ffff":1,"\U0010ffff":1}',
)
SPACES = "\t\n\v\f\r\x1b\x1c\x1d\x1e\x1f \x85\xa0\u1680\u180e\u2000\u200a\u200b\u2028\u2029\u202f\u205f\u3000\ufeff"
NOT_UTF8 = (
    "ff", "c3", "c328", "e282", "e28228", "f09f98", "f0288cbc", "eda080", "f4908080", "c080", "22e2828222", "223d80", "5bffff5d", "7b7dff",
    "e0808080", "5b" * 70 + "80",
)


def _nested(depth: int, opening: str = "[", closing: str = "]", core: str = "") -> Runs:
    return [[opening.encode().hex(), depth], *_text(core), [closing.encode().hex(), depth]]


LIMIT = shell.MAX_REQUEST_BYTES
VALID = _encoded(REQUEST)
SHELL_INPUTS: tuple[Runs, ...] = (
    [], _text("\n"), _text("\r\n"), _text("\r"), _text("x"), _text("\n\n1\n2"), _runs(VALID),
    _runs(VALID + b"\n" + VALID + b"\r\n" + VALID + b"\r\r\n"),
    *([["78", LIMIT + size], *_text(end + "[1]\n")] for size in (0, 1, 2, 3) for end in ("\n", "\r\n", "\r\r\n")),
    [["78", LIMIT + 1]], [["78", LIMIT + 1], ["0d", 1]], [["78", LIMIT + 2], ["0d", 1]],
    [["78", LIMIT + 1], ["0d", 1], ["79", LIMIT + 1], ["0d", 2], ["0a", 2]],
    [["78", 2 * LIMIT + 4], ["0d0a", 1], ["32", 1]],
)
SOURCE_PATHS = (
    "a", "a/b.py", "", "/", "/a", "/..", "a/..", "../a", "a/../b", "..a", "a..", "a/...", ".", "a/.", "./a", "./..", "a\\b", "..\\a",
    "./a\\b", "a//b", "a//\\b", "a//.", "a/", "\u00e9", "a b\n",
)


def cases() -> Iterator[list[Any]]:
    yield ["adapter.constants"]
    for text in (*TEXTS, *HALVES, *("{}" + space for space in SPACES), *("{}" + space + "x" for space in SPACES)):
        yield ["adapter.parse", _text(text)]
    for data in NOT_UTF8:
        yield ["adapter.parse", _runs(bytes.fromhex(data))]
    for depth in (64, 65, 200_000):
        yield ["adapter.parse", _nested(depth)]
        yield ["adapter.parse", _nested(depth, '{"a":', "}", "1")]
    for runs in (
        [["5d", 5], ["5b", 69]], [["5d", 5], ["5b", 70]], [["5c5b", 70]], [["5c5c5b", 65]], [["22", 1], ["5b", 70], ["22", 1]],
        [["225c22", 1], ["5b", 70], ["22", 1]],
        [["5b", 1], ["5b5d2c", 70], ["315d", 1]], [["5b", 1], ["7b7d2c", 70], ["315d", 1]], [["5b7b", 33]],
        [["5b", 64], ["7d", 1], ["5b", 1]], [["5b", 64], ["7d", 1], ["5b", 2]],
        [["5b", 64], ["5c", 1]], [["31", 4_300]], [["2d", 1], ["39", 4_301]], [["30", 1], ["2e", 1], ["31", 5_000]],
    ):
        yield ["adapter.parse", runs]
    for pieces in (*((name,) for name in PIECES), *product(PIECES, repeat=2)):
        for end in ENDS if len(pieces) == 1 else ("",):
            yield ["adapter.process_line", _line(pieces, end, nested=True)]
    for name in PIECES:
        yield ["adapter.process_line", _line((name,), "", nested=False)]
        yield ["adapter.process_line", _line((name,), "trailing", nested=False)]
    for end in ("trailing", "utf8"):
        yield ["adapter.process_line", _line(("deep", "half"), end, nested=True)]
    for text in ("", "null", "[]", '"{}"', "1", "{}", '{"state":{}}', '{"z":1,"a":[]}'):
        yield ["adapter.process_line", _text(text)]
    for size in (LIMIT, LIMIT + 1):
        yield ["adapter.process_line", [["22", 1], ["78", size - 2], ["22", 1]]]
        yield ["adapter.process_line", [["ff", size]]]

    for valid in (REQUEST, STEP):
        yield ["adapter.process_line", _runs(_encoded(valid))]
        for change in (*_damages(LINE_DAMAGE), *((name, MISSING) for name in REQUEST)):
            yield ["adapter.process_line", _runs(_encoded(_set(valid, change)))]
    for pair in _pairs(LINE_PAIRS):
        yield ["adapter.process_line", _runs(_encoded(_set(REQUEST, *pair)))]

    for runs in SHELL_INPUTS:
        yield ["adapter.run_shell", runs]
    for size in range(5):
        for data in product("\r\nx", repeat=size):
            yield ["adapter.strip", "".join(data).encode().hex()]
    chunks = [text.encode().hex() for text in ("x", "\r", "\n", "x\r", "x\n", "x\r\n", "\r\r", "\r\r\n")]
    for size in (1, 2, 3):
        for chosen in product(chunks, repeat=size):
            yield ["adapter.oversized", list(chosen)]

    for code in ("invalid_utf8", "input_too_large"):
        for path in ("$", "", "$.\u00e9"):
            yield ["adapter.invalid_input", code, path, ""]
    for path in SOURCE_PATHS:
        for sha256 in (A, "x"):
            yield ["adapter.source_file", path, sha256]
    for time in ("open", ""):
        for now in (0, -1, 2**64, 2**200):
            yield ["adapter.context", {"time_class": time, "now_epoch_s": now}]
    for name, (valid, table) in VALUE_DAMAGE.items():
        first = [(field, values[0]) for field, values in table.items()]
        for changes in ((), *((change,) for change in _damages(table)), *_pairs(first)):
            yield [f"adapter.{name}", _set(valid, *changes)]
    yield ["adapter.request", STEP]
    yield ["adapter.request", {**STEP, "operation": "validate_state"}]

    for decision in DECISIONS.values():
        valid = {**_HEADER, **decision}
        for changes in ((), *((change,) for change in _damages(RESPONSE_DAMAGE))):
            yield ["adapter.response", _committed(valid, ap.RESPONSE_HASH_DOMAIN, *changes)]
        for pair in _neighbours(CHECKS[decision["decision_kind"]]):
            yield ["adapter.response", _committed(valid, ap.RESPONSE_HASH_DOMAIN, *pair)]
        yield ["adapter.build_response", STEP, decision]
        yield ["adapter.build_response", STEP, {**decision, "pre_state_hash": "x"}]
        yield ["adapter.build_response", STEP, {**decision, "receipt": None, "effect_plan_hash": A}]
    for changes in ((), *((change,) for change in _damages(BOUNDARY_DAMAGE)), *_neighbours(BOUNDARY_CHECKS)):
        yield ["adapter.boundary", _committed(BOUNDARY, ap.BOUNDARY_RESPONSE_HASH_DOMAIN, *changes)]
    for invalid in (["binding_mismatch", "$", "d"], ["binding_mismatch", "", "d"]):
        for text in (A, "x"):
            yield ["adapter.build_invalid", REQUEST, invalid, STATE, text]
            yield ["adapter.build_boundary", text, B, invalid]
            yield ["adapter.build_boundary", B, text, invalid]


_FIRST = [("schema", ""), ("protocol_version", "v2"), ("request_id", ""), ("case_id", "")]
_IDS = [("binding_hash", ""), ("request_hash", "x")]
_COMMITMENTS = [("response_commitment", ""), ("response_commitment", A)]
_HASHES = [*_IDS, ("pre_state_hash", ""), _COMMITMENTS[0], ("post_state_hash", "x"), ("effect_plan_hash", "x"), _COMMITMENTS[1]]
_GONE = [("post_state", None), ("post_state_hash", None), ("effect_plan_hash", None), ("receipt", None)]
_KEPT = [("effects", [{}]), ("effect_plan_hash", A), ("receipt", {})]
# The checks of each kind of response in their order, with one damage for each. No two of a kind have the same text.
CHECKS = {
    "accept": [*_FIRST, ("reason_code", "x"), *_GONE, *_HASHES],
    "committed_failure": [*_FIRST, ("reason_code", ""), *_GONE, *_HASHES],
    "reject": [
        *_FIRST, ("reason_code", ""), ("post_state", None), ("post_state", {}), ("post_state_hash", None), ("post_state_hash", B), *_KEPT,
        *_IDS, *_COMMITMENTS,
    ],
    "invalid_input": [
        *_FIRST, ("post_state", {}), ("post_state_hash", A), *_KEPT, ("reason_code", ""), ("reason_code", "nonsense"),
        *(("reason_details", details) for details in (_DETAILS[1], _DETAILS[2], _DETAILS[4])), *_IDS, ("pre_state_hash", ""), *_COMMITMENTS,
    ],
}
BOUNDARY_CHECKS = [
    ("schema", ""), ("protocol_version", ""), ("binding_hash", ""), ("input_bytes_hash", ""), ("response_commitment", ""),
    ("decision_kind", "reject"),
    ("reason_code", "nonsense"), ("reason_details", {}), ("reason_details", _DETAILS[1]), ("reason_details", _DETAILS[2]),
    ("reason_details", _DETAILS[4]),
    ("response_commitment", A),
]

_CHARACTERS = "aZ09 _-./\\\"'\n\t\r\x00\x1f\x7f\x85\xa0\xad\u00e9\u0301\u200b\u2028\ue000\ufeff\ufffd\U0001f600\U000e0001"
_WORDS = (
    "", "r", "v1", "v2", "open", "step", "validate_state", "$", A, B, A[:-1], BINDING.hash(), ap.REQUEST_SCHEMA, ap.RESPONSE_SCHEMA,
    "invalid_utf8", "unknown_field", "nonsense",
)


LONGEST = 10**4_299  # one digit more is refused


def _any_text(rng: random.Random) -> str:
    if rng.random() < 0.5:
        return rng.choice(_WORDS)
    return "".join(rng.choice(_CHARACTERS) for _ in range(rng.randrange(6)))


def _any_value(rng: random.Random, depth: int = 0) -> Any:
    kind = rng.randrange(8 if depth < 3 else 5)
    if kind < 2:
        return _any_text(rng)
    if kind < 5:
        return rng.choice((None, True, False, 0, 1, -1, rng.randrange(-9, 9), rng.randrange(-(2**70), 2**70), LONGEST if rng.random() < 0.03 else 7))
    if kind == 5:
        return [_any_value(rng, depth + 1) for _ in range(rng.randrange(4))]
    return _any_object(rng, depth + 1)


def _any_object(rng: random.Random, depth: int = 0) -> Fields:
    return {_any_text(rng): _any_value(rng, depth) for _ in range(rng.randrange(4))}


def _any_request(rng: random.Random) -> Fields:
    """A valid request with other data."""
    step = rng.random() < 0.5
    return {
        **REQUEST,
        "request_id": _any_text(rng) or "r",
        "case_id": _any_text(rng) or "c",
        "binding_hash": A if rng.random() < 0.05 else REQUEST["binding_hash"],
        "operation": "step" if step else "validate_state",
        "state": _any_object(rng),
        "command": _any_object(rng) if step else None,
        "execution_context": {"now_epoch_s": rng.randrange(2 ** rng.choice((1, 31, 64, 90))), "time_class": _any_text(rng) or "open"},
    }


def _damage_request(rng: random.Random, request: Fields) -> Fields:
    name = rng.choice((*REQUEST, _any_text(rng)))
    kind = rng.randrange(6)
    if kind == 0:
        return _set(request, (name, MISSING))
    if kind == 1 and name in LINE_DAMAGE:
        return _set(request, (name, rng.choice(LINE_DAMAGE[name])))
    if kind == 2:
        context = {**request["execution_context"], rng.choice(("now_epoch_s", "time_class", _any_text(rng))): _any_value(rng)}
        if rng.random() < 0.3:
            del context[rng.choice(tuple(context))]
        return {**request, "execution_context": context}
    return {**request, name: _any_value(rng)}


_INSERTS = (
    b" ", b"\n", b"\r", b"\t", b",", b":", b'"', b"[", b"]", b"{", b"}", b"\\", b"0", b"-", b"1.5", b"1e9", b"NaN", b"-Infinity", b"null",
    b"\\ud800", b"\\udc00", b"\\ud83d\\ude00", b"\\u0041",
    b"\\u00", b"\\/", b"\xff", b"\xc3", b"\xed\xa0\x80", b"\xf0\x9f", b"\xef\xbb\xbf", b"\x00", b"\x1c", b"\xc2\xa0", b'"a":1,',
    b'"a":1,"a":1,', b"[" * 64, b"[" * 65, b'{"a":' * 60, b"]" * 9, b"9" * 4_301,
)


_VALUE = re.compile(rb'(?<=:)(?:null|true|false|-?[0-9]+|"[^"\\\\]*"|\{\}|\[\])')
_STRANGE_VALUES = (
    b"1.5", b"-0.0", b"1e9", b"NaN", b"Infinity", b"-Infinity", b"-0", b"01", b'"\\ud800"', b'"a\\udfff\\ud800"', b'{"a":1,"a":2}',
    b'{"\\ud800":1,"\\ud800":2}', b'{"b":1,"a":2}',
    b"[" * 63 + b"]" * 63, b"[" * 64 + b"]" * 64, b"9" * 4_300, b"9" * 4_301, b"[1,]", b"[1.5,x]", b"tru", b"'a'", b'"\\u0041"', b'"\t"',
    b" 1",
)


def _damage_bytes(rng: random.Random, data: bytes) -> bytes:
    values = list(_VALUE.finditer(data))
    if values and rng.random() < 0.25:
        start, end = rng.choice(values).span()
        return data[:start] + rng.choice(_STRANGE_VALUES) + data[end:]
    at, kind = rng.randrange(len(data) + 1), rng.randrange(8)
    if kind == 0:
        return data[:at]
    if kind == 1:
        return data[:at] + bytes([rng.randrange(256)]) + data[at + 1 :]
    if kind == 2:
        return data[:at] + data[at + 1 + rng.randrange(8) :]
    if kind == 3:  # one part of the line twice
        end = at + rng.randrange(40)
        return data[:end] + data[at:end] + data[end:]
    if kind == 4 and at < len(data):
        return data[:at] + bytes([data[at] ^ (1 << rng.randrange(8))]) + data[at + 1 :]
    if kind == 5:  # inside a text, where most inserts are still JSON
        at = data.find(b'"', at) + 1
    return data[:at] + rng.choice(_INSERTS) + data[at:]


def _rewrite(rng: random.Random, request: Fields) -> bytes:
    """The same value in bytes that are not canonical, or a text with a repeated key."""
    kind = rng.randrange(5)
    if kind == 0:
        return json.dumps(request, sort_keys=True).encode()
    if kind == 1:
        return json.dumps(request, sort_keys=True, separators=(",", ":")).encode()
    items = [f"{json.dumps(name)}:{_encoded(value).decode()}" for name, value in sorted(request.items())]
    if kind == 2:
        rng.shuffle(items)
    else:
        items.insert(rng.randrange(len(items) + 1), rng.choice(items))
    return ("{" + ",".join(items) + "}").encode()


def _any_line(rng: random.Random) -> bytes:
    request = _any_request(rng)
    if rng.random() < 0.4:
        return _encoded(request)
    for _ in range(rng.choice((0, 1, 1, 2, 3))):
        request = _damage_request(rng, request)
        if "execution_context" not in request or type(request["execution_context"]) is not dict:
            break
    data = _encoded(request) if rng.random() < 0.8 else _rewrite(rng, request)
    for _ in range(rng.choice((0, 0, 1, 1, 2, 4))):
        data = _damage_bytes(rng, data)
    return data


def _is_exempt(data: bytes) -> bool:
    """Characters without a meaning yet: whether ``repr`` escapes them depends on the Python version."""
    text = data.decode("utf-8", "ignore")
    escaped = "".join(chr(int(code, 16)) for code in re.findall(r"\\u([0-9a-fA-F]{4})", text))
    joined = escaped.encode("utf-16-le", "surrogatepass").decode("utf-16-le", "ignore")
    return any(unicodedata.category(character) == "Cn" for character in {*text, *escaped, *joined})


def _damage_value(rng: random.Random, valid: Fields, table: dict[str, tuple[Any, ...]]) -> list[tuple[str, Any]]:
    names = [name for name in table if name in valid or name == "response_commitment"]
    return [(name, rng.choice(table[name])) for name in rng.sample(names, rng.choice((0, 0, 1, 1, 2, 3)))]


def _value_call(rng: random.Random) -> list[Any]:
    kind = rng.randrange(7)
    if kind < 2:
        name = rng.choice(tuple(VALUE_DAMAGE))
        valid, table = VALUE_DAMAGE[name]
        if name == "request":
            valid = _any_request(rng)
        elif name == "profile":
            valid = {**valid, "semantic_profile": _any_object(rng), "profile_id": _any_text(rng) or "p"}
        return [f"adapter.{name}", _set(valid, *_damage_value(rng, valid, table))]
    if kind == 2:
        changes = _damage_value(rng, BOUNDARY, BOUNDARY_DAMAGE)
        return ["adapter.boundary", _committed(BOUNDARY, ap.BOUNDARY_RESPONSE_HASH_DOMAIN, *changes)]
    if kind == 3:
        return ["adapter.source_file", "".join(rng.choice(("a", "b", "/", "/", ".", ".", "\\", "\u00e9")) for _ in range(rng.randrange(6))), A]
    if kind == 6:
        invalid = [rng.choice(tuple(ap.InvalidInputCode)).value, _any_text(rng) or "$", _any_text(rng)]
        if rng.random() < 0.5:
            return ["adapter.build_boundary", A, rng.choice((A, B, "")), invalid]
        return ["adapter.build_invalid", _any_request(rng), invalid, _any_object(rng), rng.choice((A, B, ""))]
    decision = dict(rng.choice(tuple(DECISIONS.values())))
    if rng.random() < 0.7:
        decision |= {"state_violations": [_any_object(rng)], "projection_warnings": [_any_text(rng)], "pre_state": _any_object(rng)}
        if decision["decision_kind"] == "reject":
            decision["post_state"] = decision["pre_state"]
    if kind == 4:
        table = {name: values for name, values in RESPONSE_DAMAGE.items() if name in decision}
        return ["adapter.build_response", _any_request(rng), _set(decision, *_damage_value(rng, decision, table))]
    valid = {**_HEADER, **decision}
    return ["adapter.response", _committed(valid, ap.RESPONSE_HASH_DOMAIN, *_damage_value(rng, valid, RESPONSE_DAMAGE))]


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.15:
        return _value_call(rng)
    if kind < 0.2:
        chunks = ["".join(rng.choice("xy\r\r") for _ in range(rng.randrange(1, 4))) + rng.choice(("", "", "\n")) for _ in range(rng.randrange(1, 6))]
        return ["adapter.oversized", [chunk.encode().hex() for chunk in chunks]]
    data = _any_line(rng)
    if kind < 0.3:
        data = rng.choice((b"\n", b"\r\n", b"")).join((data, _any_line(rng), rng.choice((b"", b"\r", b"\n"))))
    if _is_exempt(data):
        return random_call(rng)
    if kind < 0.3:
        return ["adapter.run_shell", _runs(data)]
    return ["adapter.parse" if kind < 0.4 else "adapter.process_line", _runs(data)]
