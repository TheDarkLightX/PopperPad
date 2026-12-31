"""A pad in a folder, used step by step. Each answer comes with what the step left in the folder.

A step is ``[name, argument, ...]``, for a method of ``Session``.
"""

from __future__ import annotations

import hashlib
import http.client
import io
import json
import os
import random
import shutil
import sys
import tempfile
import urllib.error
import urllib.request
from collections.abc import Callable, Iterator
from contextlib import redirect_stderr, redirect_stdout, suppress
from itertools import product
from pathlib import Path
from typing import Any
from unittest import mock

import popperpad.adapters.flow
import popperpad.adapters.ipfs
import popperpad.cli_bundle
import popperpad.engine
import popperpad.pad
from modules import graph, validate
from modules.graph import shown_provenance
from one_change import MISSING, changed
from parity import line
from plain import plain
from popperpad import cli, literature_importer
from popperpad.canonical import canonical_json_bytes, stable_sha256
from popperpad.core.codec import sha256_bytes
from popperpad.outbox import Outbox, RegisteredHandler
from popperpad.pad import PopperPad
from session import request


class Session:
    def __init__(self, root: Path) -> None:
        self.root = root
        self.ticks = 0
        self.visit = b""
        self.files = ""
        self.variables = {"COLUMNS": "80"}
        self.answer: Any = None
        self.asked_for: list[Any] = []
        self.open()

    def now(self) -> str:
        """A second passes every time that someone asks, so that the answers show who asks and how often."""
        self.ticks += 1
        visit, self.visit = self.visit, b""
        if visit:
            with suppress(Exception):  # The pad can be damaged.
                PopperPad(root=self.root / "pad").put_blob(visit)
        return f"2026-01-01T00:{self.ticks // 60:02}:{self.ticks % 60:02}Z"

    def step(self, name: str, *arguments: Any) -> dict[str, Any]:
        try:
            shown = {"value": getattr(self, name)(*arguments)}
        except Exception as error:
            shown = {"error": [type(error).__name__, str(error)]}
        shown = json.loads(line(shown).replace(str(self.root), "PAD"))
        files = self._files()
        if files != self.files:
            self.files = shown["files"] = files
        return shown

    def _files(self) -> str:
        """A digest of every name, mode and content. Temporary files would show too."""
        digest = hashlib.sha256()
        for path in sorted(self.root.rglob("*")):
            name = str(path.relative_to(self.root))
            if path.is_symlink():
                digest.update(f"{name} -> {path.readlink().relative_to(self.root)}\n".encode())
            elif path.is_dir():
                digest.update(f"{name}/\n".encode())
            else:
                data = path.read_bytes()
                digest.update(f"{name} {path.stat().st_mode & 0o777:o} {len(data)}\n".encode() + data)
        return digest.hexdigest()

    def open(self) -> None:
        """Go on with a new pad object, which remembers nothing."""
        self.pad = PopperPad(root=self.root / "pad")
        self.outbox = Outbox(log=self.pad.log, journal_path=self.root / "acks" / "acks.jsonl")

    def visitor(self, data: str) -> None:
        """Someone else stores a blob in this pad when the time is asked next."""
        self.visit = bytes.fromhex(data)

    def init(self) -> None:
        self.pad.init()

    def put_object(self, value: Any) -> Any:
        return plain(self.pad.put_object(value))

    def put_blob(self, data: str, media_type: str) -> Any:
        return plain(self.pad.put_blob(bytes.fromhex(data), media_type=media_type))

    def commit(self, fields: dict[str, Any]) -> Any:
        return plain(self.pad.commit_values(**request(fields)))

    def commit_prevalidated(self, fields: dict[str, Any]) -> Any:
        return plain(self.pad.commit_prevalidated_values(**request(fields)))

    def store(self, value: Any) -> str:
        """Put an object in the store without a word in the log."""
        return self.pad.cas.put_json(value).ref

    def get_object(self, ref: str) -> Any:
        return self.pad.get_object(ref)

    def get_blob(self, ref: str) -> str:
        return self.pad.get_blob(ref).hex()

    def by_schema(self, schema: str) -> Any:
        return plain(list(self.pad._iter_objects_by_schema(schema)))

    def status(self, hypothesis: str, context: str | None) -> Any:
        return plain(self.pad.status(hypothesis, context_ref=context))

    def provenance(self, hypothesis: str, context: str | None, coalesce: bool = False) -> Any:
        return shown_provenance(self.pad.provenance(hypothesis, context_ref=context, coalesce_receipt_reads=coalesce))

    def plan(self, hypotheses: list[str], context: str | None, pending_cost: int, budget: int, costs: dict[str, int]) -> Any:
        return plain(self.pad.plan_checks(
            hypotheses, context_ref=context, pending_cost=pending_cost, regret_budget=budget, costs=costs,
        ))

    def paths(self, from_ref: str, to_ref: str, max_depth: int, require_validated: bool) -> Any:
        return plain(self.pad.transfer_paths(
            from_ref=from_ref, to_ref=to_ref, max_depth=max_depth, require_validated=require_validated,
        ))

    def checkpoint(self) -> Any:
        return plain(self.pad.checkpoint())

    def doctor(self, strict: bool) -> Any:
        return plain(self.pad.doctor(strict=strict))

    def head(self) -> str:
        return self.pad.log.head()

    def stats(self) -> Any:
        stats = self.pad.log.stats()
        return [stats["head"], stats["event_count"]]

    def verify(self) -> None:
        self.pad.log.verify()

    def records(self) -> Any:
        return plain(list(self.pad.log.iter_records()))

    def pending(self) -> Any:
        return [effect.effect_id for effect in self.outbox.pending().effects]

    def deliver(self, handlers: dict[str, Any]) -> Any:
        """Each handler has one receipt for every effect of its kind. A receipt that is text is an error instead."""
        def handler(name: str, receipt: Any) -> RegisteredHandler:
            def deliver(effect_id: str, payload: Any) -> Any:
                if isinstance(receipt, str):
                    raise ValueError(f"{receipt} {effect_id}")
                return {**receipt, "payload": payload} if isinstance(receipt, dict) else receipt
            return RegisteredHandler(handler_id=name, deliver=deliver)

        run = self.outbox.deliver_pending(
            handlers={kind: handler(*given) for kind, given in handlers.items()}, delivered_at=self.now
        )
        return plain(run.attempts)

    def write(self, name: str, data: str) -> None:
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(bytes.fromhex(data))

    def add_bytes(self, name: str, data: str) -> None:
        with (self.root / name).open("ab") as file:
            file.write(bytes.fromhex(data))

    def add_padding(self, name: str, size: int) -> None:
        with (self.root / name).open("ab") as file:
            file.write(b" " * size)

    def remove(self, name: str) -> None:
        path = self.root / name
        if path.is_dir():
            shutil.rmtree(path)
        else:
            path.unlink(missing_ok=True)

    def make_folder(self, name: str) -> None:
        (self.root / name).mkdir(parents=True, exist_ok=True)

    def replace(self, name: str, old: str, new: str) -> None:
        path = self.root / name
        path.write_text(path.read_text(encoding="utf-8").replace(old, new), encoding="utf-8")

    def link(self, name: str, target: str) -> None:
        (self.root / name).parent.mkdir(parents=True, exist_ok=True)
        (self.root / name).symlink_to(self.root / target)

    def screen(self, variables: dict[str, str]) -> None:
        """Take these for what the environment says about the screen."""
        self.variables = {"COLUMNS": "80", **variables}

    def page(self, answer: Any) -> None:
        """What the next web page is: a status, the start of the page and how many spaces follow. Or no page."""
        self.answer = answer

    def asked(self) -> list[Any]:
        """Which pages were asked for since the last time."""
        asked, self.asked_for = self.asked_for, []
        return asked

    def _fetch(self, request: urllib.request.Request, timeout: int) -> Any:
        headers = {name.lower(): value for name, value in request.header_items()}
        self.asked_for.append({"url": request.full_url, "headers": headers, "seconds": timeout})
        if self.answer is None:
            raise urllib.error.URLError("no network")
        if isinstance(self.answer, str):
            raise http.client.BadStatusLine(self.answer)
        status, start, spaces = self.answer
        if not 200 <= status < 300:
            raise urllib.error.HTTPError(request.full_url, status, "", http.client.HTTPMessage(), None)
        response = io.BytesIO(bytes.fromhex(start) + b" " * spaces)
        response.status = status  # type: ignore[attr-defined]
        return response

    def importer(self, arguments: list[str]) -> Any:
        return self.command(arguments, "", literature_importer.run)

    def command(self, arguments: list[str], given: str, program: Callable[[list[str]], int] = cli.main) -> Any:
        """What a program does with these arguments and this input. Every command starts at a new minute."""
        self.ticks = (self.ticks // 60 + 1) * 60
        output, errors = (io.TextIOWrapper(io.BytesIO(), encoding="utf-8") for _ in range(2))
        environment = dict(os.environ)
        for name in SCREEN:
            os.environ.pop(name, None)
        os.environ.update(self.variables)
        usual, sys.stdin = sys.stdin, io.TextIOWrapper(io.BytesIO(bytes.fromhex(given)), encoding="utf-8")
        try:
            with redirect_stdout(output), redirect_stderr(errors), mock.patch("urllib.request.urlopen", self._fetch):
                code = program([argument.replace("PAD", str(self.root)) for argument in arguments])
        except SystemExit as end:
            if not isinstance(end.code, str):  # The two programs explain usage in their own words.
                return end.code
            code = 1
            errors.write(f"{end.code}\n")
        finally:
            sys.stdin = usual
            os.environ.clear()
            os.environ.update(environment)
        return [code, *map(_written, (output, errors))]

    def append(self, record: dict[str, Any]) -> str:
        return self.pad.log.append(record).record_hash

    def nested_blob(self, levels: int) -> str:
        return self.pad.put_blob(b"[" * levels + b"]" * levels).obj_ref


# What the environment can say about a screen.
SCREEN = ("COLUMNS", "LINES", "TERM", "COLORTERM", "FORCE_COLOR", "NO_COLOR", "TTY_COMPATIBLE", "TTY_INTERACTIVE")
# The modules that ask for the time, apart from the one that only says when it has checked a bundle.
CLOCKS: tuple[Any, ...] = (popperpad.pad, popperpad.engine, popperpad.cli_bundle, popperpad.adapters.flow, popperpad.adapters.ipfs)


def _written(stream: io.TextIOWrapper) -> Any:
    stream.flush()
    data = stream.buffer.getvalue()
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return {"hex": data.hex()}


def run(steps: list[list[Any]], kind: type[Session] = Session) -> list[dict[str, Any]]:
    with tempfile.TemporaryDirectory(prefix="popperpad-parity-") as folder:
        session = kind(Path(folder).resolve())
        usual = popperpad.pad.utc_now_iso
        for module in CLOCKS:
            module.utc_now_iso = session.now
        try:
            return [session.step(*step) for step in steps]
        finally:
            for module in CLOCKS:
                module.utc_now_iso = usual


CALLS = {"run": run}


def ref_of(value: Any) -> str:
    return stable_sha256(value)


def file_of(ref: str) -> str:
    return f"pad/cas/objects/sha256/{ref[7:9]}/{ref[9:]}"


def _edge(kind: str, source: str, target: str, context: str | None, evidence: list[str]) -> dict[str, Any]:
    edge = {"schema": "popperpad/edge/v1", "edge_type": kind, "from_ref": source, "to_ref": target, "evidence_refs": evidence}
    return edge if context is None else edge | {"context_ref": context}


def _semantic(source: str, target: str, tag: str, recipes: list[str], evidence: list[str]) -> dict[str, Any]:
    obligations = [{"obligation_id": f"o{at}", "recipe_ref": recipe} for at, recipe in enumerate(recipes)]
    return _edge("semantic", source, target, None, evidence) | {"tag": tag, "obligations": obligations}


def _recipe(name: str, verdict: str, timeout_ms: int | None = None) -> dict[str, Any]:
    recipe = {"schema": "popperpad/recipe/v1", "recipe_id": name, "argv": ["true"], "verdict_on_pass": verdict}
    return recipe if timeout_ms is None else recipe | {"timeout_ms": timeout_ms}


DOMAIN = {"schema": "popperpad/domain/v1", "domain_id": "d", "name": "é"}
CONTEXT = {
    "schema": "popperpad/context/v1", "context_key": "k", "domain_ref": ref_of(DOMAIN),
    "toolchain": {"name": "sh", "digest": ref_of(1)}, "harness": {"id": "h", "digest": ref_of(2)},
}
RECIPES = [_recipe("yes", "support", 1), _recipe("no", "refute", 2_001), _recipe("plain", "support"), _recipe("so so", "neutral")]
R = [ref_of(recipe) for recipe in RECIPES]


def _hypothesis(name: str, recipes: list[str]) -> dict[str, Any]:
    return {
        "schema": "popperpad/hypothesis/v1", "hypothesis_id": name, "title": "t", "kind": "other",
        "statement": {"lang": "en", "body": "b"}, "tags": [], "domain_ref": ref_of(DOMAIN), "check_recipe_refs": recipes,
    }


HYPOTHESES = [_hypothesis("one", R), _hypothesis("two", R[1:]), _hypothesis("three", [R[0]])]
H = [ref_of(hypothesis) for hypothesis in HYPOTHESES]


def _evidence(recipe: str, subjects: list[str], status: str, context: str | None = None) -> dict[str, Any]:
    evidence = {
        "schema": "popperpad/evidence/v1", "evidence_kind": "check", "recipe_ref": recipe, "subject_refs": subjects,
        "result": {"status": status, "exit_code": 0}, "stdout_ref": ref_of("out"), "stderr_ref": ref_of("err"),
        "argv": ["true"], "duration_ms": 1,
    }
    return evidence if context is None else evidence | {"context_ref": context}


C = ref_of(CONTEXT)
EVIDENCE = [
    _evidence(R[0], [H[0], H[2]], "PASS"), _evidence(R[1], H, "pass"), _evidence(R[2], H, "PASS", C),
    _evidence(R[0], H, "fail"), _evidence(ref_of("nowhere"), H, "PASS"),
]
E = [ref_of(evidence) for evidence in EVIDENCE]
EDGES = [
    _edge("supports", E[0], H[0], None, [E[0]]), _edge("refutes", E[1], H[0], None, [E[1], E[3]]),
    _edge("supports", E[2], H[1], C, [E[2]]), _edge("refutes", E[1], H[1], None, [E[1]]),
    _edge("supports", E[0], H[2], None, [E[0], E[4], ref_of("lost")]), _edge("supports", E[3], H[2], None, [E[3]]),
    _semantic(H[0], H[1], "↦", [R[0]], [E[0]]), _semantic(H[1], H[2], "≅", [R[1], R[0]], [E[1]]),
    _semantic(H[2], H[0], "↦", [], []), _semantic(H[0], H[2], "≅", [R[3]], [ref_of("lost")]),
]
K = [ref_of(edge) for edge in EDGES]
BASE = [DOMAIN, CONTEXT, *RECIPES, *HYPOTHESES, *EVIDENCE]
OBJECTS = [*BASE, *EDGES]
REFS = [ref_of(value) for value in OBJECTS]
FLOATS = {
    "schema": "popperpad/market/work-order/v1", "task_type": "proof", "claim_ref": H[0], "context_ref": C,
    "accepted_recipe_refs": [R[0]], "accepted_verifier_refs": [R[0]], "max_payout": "1", "min_bond": "2",
    "deadline": "2026", "payout_condition": "verifier_passes", "challenge_window_seconds": 0, "scoring": {"care": 0.5},
}
HANDLERS = {"note": ["h", {"done": True}], "bad": ["b", [1]], "down": ["d", "offline"], "": ["e", {}]}
QUESTIONS = [
    ["head"], ["stats"], ["verify"], ["records"], ["pending"],
    *(["status", hypothesis, context] for hypothesis in H for context in (None, C)),
    *(["provenance", hypothesis, None] for hypothesis in H), ["provenance", H[0], None, True], ["doctor", False],
    ["plan", H, None, 3, 1, {}], ["plan", H, C, 1, 0, {R[2]: 1}],
    *(["paths", H[0], H[2], depth, checked] for depth, checked in product((1, 4), (False, True))), ["paths", H[1], H[1], 3, False],
]


def _commit(*objects: Any, **fields: Any) -> list[Any]:
    return ["commit", {"objects": list(objects), **fields}]


def _exact(value: Any) -> list[Any]:
    return [canonical_json_bytes(value).hex(), value["schema"]]


def _raw(*records: Any) -> list[Any]:
    """Records that no pad has checked, as someone could write them into the log."""
    return ["add_bytes", "pad/log.jsonl", "".join(line(record) + "\n" for record in records).encode().hex()]


def _names(ref: str, schema: Any = "popperpad/edge/v1") -> dict[str, Any]:
    return {"op": "add_object", "obj_ref": ref, "obj_schema": schema}


def cases() -> Iterator[list[Any]]:
    for steps in _stories():
        yield ["pad.run", steps]


def _stories() -> Iterator[list[Any]]:
    yield [["head"], ["stats"], ["verify"], ["records"], ["pending"], ["get_object", H[0]], ["get_blob", "x"], ["get_object", ""]]
    yield [["init"], ["init"], *QUESTIONS, ["checkpoint"], ["checkpoint"], ["records"]]
    # Everything at once, asked, and asked again of a pad that remembers nothing.
    yield [_commit(*OBJECTS), *QUESTIONS, *(["by_schema", schema] for schema in ("popperpad/edge/v1", "x")), ["open"], *QUESTIONS]
    # One object at a time, with a question in between, so that what the pad remembers has to change.
    grown = [step for edge in EDGES for step in (["put_object", edge], ["status", H[0], None], ["paths", H[0], H[2], 4, False])]
    yield [["status", H[0], None], _commit(*BASE), *grown, *QUESTIONS]
    # The same for objects with a float, which are stored without a commit.
    grown = [step for edge in EDGES for step in (["put_object", edge | {"x": 0.5}], ["status", H[0], None], ["paths", H[0], H[2], 4, False])]
    yield [["status", H[0], None], _commit(*BASE), *grown, *QUESTIONS]
    yield [["put_object", value] for value in (DOMAIN, DOMAIN, {}, FLOATS, FLOATS, {"schema": 1.5}, DOMAIN | {"more": 1})]
    yield [["put_blob", "00ff", "a/b"], ["put_blob", "", ""], ["put_blob", "00ff", "é"], ["get_blob", sha256_bytes(b"\0\xff")], ["records"]]
    # A blob can hold anything, and a ref does not say whether it is an object's.
    yield [["put_blob", b"{ }".hex(), "a/b"], ["get_object", sha256_bytes(b"{ }")], ["status", sha256_bytes(b"{ }"), None]]
    yield [_commit(DOMAIN), ["status", REFS[0], None], ["plan", REFS[:1], None, 1, 1, {}]]
    # The last record is longer than what is first read of the log's end.
    for size in (4_000, 9_000, 40_000):
        yield [_commit(DOMAIN, outbox=[["note", {"text": "é" * size}]]), ["head"], ["put_object", CONTEXT], ["head"], ["verify"]]
    yield from _commits()
    yield from _damages()


def _commits() -> Iterator[list[Any]]:
    given = {
        "created_at": "then", "evidence_root": ref_of("evidence"), "policy_version": "p", "core_version": "c",
        "blobs": [["00", "a/b"]], "outbox": [["note", {"n": 1}], ["note", {"n": 2}], ["bad", {}], ["down", {}], ["other", {}]],
    }
    yield [_commit(DOMAIN, **given), ["records"], ["pending"], ["deliver", HANDLERS], ["deliver", HANDLERS], ["pending"], ["deliver", {}]]
    yield [_commit(), _commit(created_at=""), _commit(DOMAIN, expected_head=""), _commit(CONTEXT, expected_head=""), _commit(DOMAIN, DOMAIN)]
    yield [_commit(DOMAIN, **{name: value}) for name, value in (
        ("evidence_root", "x"), ("policy_version", ""), ("core_version", ""), ("expected_head", "x"), ("outbox", [["", {}]]),
        ("outbox", [["note", {"n": 0.5}]]), ("blobs", [["00", ""]]),
    )]
    for step in (["put_object", CONTEXT], ["put_object", FLOATS], ["put_blob", "00", "a/b"], ["checkpoint"], _commit(expected_head="")):
        yield [_commit(DOMAIN), ["visitor", "00"], step, step, ["records"]]
    exact = ["commit_prevalidated", {"prevalidated": [_exact(DOMAIN), _exact(FLOATS)], "blobs": [["00", "a/b"]]}]
    yield [exact, exact, ["records"], ["by_schema", DOMAIN["schema"]]]
    for payload, schema in (
        ("ff", "x"), ("5b5d", "x"), ("7b", "x"), ("7b7d", "x"), ("7b7d", ""), (_exact(DOMAIN)[0], "x"), (_exact(DOMAIN)[0] + "20", DOMAIN["schema"]),
    ):
        yield [["commit_prevalidated", {"prevalidated": [_exact(CONTEXT), [payload, schema]]}], ["head"]]


def _damages() -> Iterator[list[Any]]:
    base = [*RECIPES[:2], HYPOTHESES[0], *EVIDENCE[:2]]
    whole = [_commit(*base, EDGES[0], EDGES[1], EDGES[9]), ["status", H[0], None]]
    asked = [
        ["status", H[0], None], ["provenance", H[0], None], ["provenance", H[0], None, True], ["paths", H[0], H[2], 4, False],
        ["plan", H[:1], None, 3, 1, {}], ["doctor", False],
    ]
    for ref in (H[0], R[0], E[0], K[0], K[9]):
        for damage in (["remove"], ["write", ""], ["write", "7b7d"], ["add_bytes", "20"], ["make_folder"]):
            steps = [["remove", file_of(ref)]] if damage[0] == "make_folder" else []
            broken = [*steps, [damage[0], file_of(ref), *damage[1:]]]
            yield [*whole, *broken, *asked, ["get_object", ref], ["put_object", OBJECTS[REFS.index(ref)]], ["open"], *asked]
    # The edge is there but the log names it as something else, or names what is no edge.
    for value in ([], [1], 0, True, "x", None, {}, {"to_ref": H[0]}, EDGES[0] | {"evidence_refs": "x"}, EDGES[0] | {"evidence_refs": [1, E[0]]}):
        yield [_commit(*base), ["store", value], _raw(_names(ref_of(value))), *asked, ["by_schema", "popperpad/edge/v1"], ["head"], ["verify"]]
    for record in (_names(H[0], 1), _names("x"), _names(1), {"op": "add_object"}, _names(H[0]) | {"op": "x"}, [], 1, None):
        yield [_commit(*base), _raw(record), *asked, ["head"], ["stats"], ["records"], ["put_object", DOMAIN | {"name": "n"}], ["checkpoint"]]
    # An object is read before the log's next line is.
    yield [_commit(*base, EDGES[0]), ["remove", file_of(ref_of(EDGES[0]))], _raw(None), ["by_schema", "popperpad/edge/v1"], ["by_schema", "x"]]
    for value in (changed(HYPOTHESES[0], ("check_recipe_refs",), refs) for refs in (MISSING, "x", 1, True, None, [1, R[0]], {R[0]: 1})):
        yield [_commit(*base), ["store", value], ["status", ref_of(value), None], ["plan", [ref_of(value)], None, 3, 1, {}]]
    for data in ("", "0a", "0a0a20", "7b", "7b7d0a", "ff0a", "6e756c6c0a"):
        yield [
            ["write", "pad/log.jsonl", data], ["head"], ["stats"], ["verify"], ["records"], ["doctor", False], ["doctor", True],
            ["put_object", DOMAIN], ["checkpoint"], ["status", H[0], None],
        ]
    for name in ("pad/log.jsonl", "pad/log.jsonl.lock", "pad/cas", "acks/acks.jsonl"):
        yield [_commit(DOMAIN, outbox=[["note", {}]]), ["remove", name], ["make_folder", name], ["init"], ["put_object", CONTEXT], ["head"], ["deliver", HANDLERS]]
        yield [["write", name, "78"], ["init"], _commit(DOMAIN, outbox=[["note", {}]]), ["head"], ["deliver", HANDLERS], ["pending"]]
    yield [["write", "pad", ""], ["init"], ["put_object", DOMAIN], ["head"], ["stats"], ["get_object", H[0]]]
    yield [["write", "acks", ""], _commit(DOMAIN, outbox=[["note", {}]]), ["pending"], ["deliver", HANDLERS]]
    yield [_commit(DOMAIN, outbox=[["note", {}]]), ["replace", "pad/log.jsonl", '"note"', '"node"'], ["pending"], ["deliver", HANDLERS], ["head"]]
    # What an edge cites is no evidence, or its evidence names no recipe.
    for cited in ([1], {}, {"recipe_ref": ref_of([1])}, EVIDENCE[0] | {"recipe_ref": [R[0]]}):
        edges = [EDGES[0] | {"evidence_refs": [ref_of(cited)]}, _semantic(H[0], H[2], "↦", [R[0]], [ref_of(cited)])]
        yield [_commit(*base), ["store", cited], ["store", [1]], _commit(*edges), *asked]
    deep = 100_000
    cites = _semantic(H[0], H[2], "↦", [], [sha256_bytes(b"[" * deep + b"]" * deep)])
    yield [_commit(*base, cites), ["nested_blob", deep], *asked, ["get_object", cites["evidence_refs"][0]]]
    # What a check costs, for recipes that no pad has checked.
    limits = (MISSING, 0, -1, 1, 1_000, 1_001, 10**30, True, "x", None, 2_000.0)
    recipes = [*(changed(RECIPES[0], ("timeout_ms",), limit) for limit in limits),
               *(changed(RECIPES[0], ("verdict_on_pass",), verdict) for verdict in (MISSING, "x", 1, None, "neutral")), [1]]
    for some in ([recipe] for recipe in recipes):
        open_question = _hypothesis("open", [ref_of(recipe) for recipe in some])
        yield [*(["store", value] for value in (*some, open_question)), ["plan", [ref_of(open_question)], None, 3, 1, {}]]
    yield [["make_folder", "elsewhere"], ["link", "pad", "elsewhere"], ["open"], _commit(DOMAIN), ["head"], ["get_object", REFS[0]]]
    for target in ("elsewhere", "elsewhere/deeper"):  # Links that lead nowhere yet, or into a folder that is not there.
        yield [["link", file_of(REFS[0]), target], ["put_object", DOMAIN], ["put_object", DOMAIN], ["get_object", REFS[0]]]
        yield [["link", file_of(REFS[0]).rpartition("/")[0], target], ["put_object", DOMAIN], ["get_object", REFS[0]]]
        yield [["link", "pad/log.jsonl", target], ["open"], ["init"], ["put_object", DOMAIN], ["head"]]
    # The store forgets that it has synced a folder which someone else removes.
    yield [["put_object", DOMAIN], ["remove", "pad/cas"], ["put_object", DOMAIN], ["put_object", CONTEXT], ["get_object", REFS[0]]]


def _random_object(rng: random.Random) -> Any:
    if rng.random() < 0.9:
        return rng.choice(OBJECTS)
    if rng.random() < 0.5:
        return rng.choice(list(validate.OBJECTS.values()))
    value = rng.choice(OBJECTS)
    return changed(value, (rng.choice(list(value)),), rng.choice(graph.VALUES))


def _random_step(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.35:
        return ["put_object", _random_object(rng)]
    if kind < 0.6:
        extra = {
            "blobs": [[rng.randbytes(rng.randrange(3)).hex(), rng.choice(("a/b", "a/b", ""))]],
            "outbox": [[rng.choice(("note", "note", "bad", "down", "other")), {"n": rng.randrange(3)}] for _ in range(rng.randrange(3))],
            "expected_head": rng.choice(("", "x", H[0])), "created_at": rng.choice(("", "then")),
        }
        chosen = {name: value for name, value in extra.items() if rng.random() < (0.05 if name == "expected_head" else 0.4)}
        return _commit(*(_random_object(rng) for _ in range(rng.randrange(5))), **chosen)
    if kind < 0.65:
        return ["open"]
    if kind < 0.7:
        return ["deliver", {name: given for name, given in HANDLERS.items() if rng.random() < 0.8}]
    if kind < 0.75:
        return rng.choice((["checkpoint"], ["init"], ["put_blob", rng.randbytes(2).hex(), "a/b"], ["store", _random_object(rng)], ["visitor", rng.randbytes(1).hex()]))
    if kind < 0.8:
        return _raw(rng.choice((_names(rng.choice(REFS)), _names(rng.choice(REFS), rng.choice(graph.VALUES[1:])), {}, None)))
    if kind < 0.9:
        ref = rng.choice(REFS)
        return rng.choice((["remove", file_of(ref)], ["write", file_of(ref), rng.choice(("", "7b7d", "5b5d", "ff"))], ["add_bytes", file_of(ref), "20"]))
    name = rng.choice(("pad/log.jsonl", "acks/acks.jsonl"))
    if kind < 0.93:
        return ["remove", rng.choice((name, "pad/cas", "pad/log.jsonl.lock"))]
    return rng.choice((["get_object", rng.choice(REFS)], ["by_schema", rng.choice(OBJECTS)["schema"]]))


def random_call(rng: random.Random) -> list[Any]:
    steps = [_commit(*(value for value in OBJECTS if rng.random() < 0.8))] if rng.random() < 0.7 else []
    for _ in range(rng.randrange(1, 9)):
        steps.append(_random_step(rng))
        steps.extend(rng.sample(QUESTIONS, rng.randrange(3)))
    return ["pad.run", [*steps, *rng.sample(QUESTIONS, 4)]]
