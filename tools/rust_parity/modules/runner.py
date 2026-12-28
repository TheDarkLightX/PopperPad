"""What recipes do when they are run, and what a check of a hypothesis records about them.

Two runs of one program never take the same time, and other computers have other programs. So an answer says of a
program's path and hash only whether they are right, and leaves the time out. The folder of a run is ``WORK``.
"""

from __future__ import annotations

import hashlib
import json
import os
import random
import re
import shutil
import tempfile
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import popperpad.engine
import popperpad.pad
from modules.pad import CONTEXT, DOMAIN, C, _hypothesis, ref_of
from parity import line
from plain import plain
from popperpad.cas import ContentAddressedStore
from popperpad.pad import PopperPad
from popperpad.runner import run_recipe

FOLDER = re.compile(r"/[^'\" :=\n]*/popperpad_recipe_[A-Za-z0-9_]{8}")


def _shown(value: Any) -> Any:
    return json.loads(FOLDER.sub("WORK", line(value)))


def _shown_bytes(data: bytes) -> str:
    return FOLDER.sub("WORK", data.decode("latin-1")).encode("latin-1").hex()


def _shown_program(name: str, found: dict[str, Any]) -> Any:
    if "sha256" not in found:
        return found
    path = found["path"]
    expected = shutil.which(name)
    known = path == name or (expected is not None and path == os.path.realpath(expected))
    return {"path": known or path, "sha256": found["sha256"] == "sha256:" + hashlib.sha256(Path(path).read_bytes()).hexdigest()}


def _without_luck(fields: dict[str, Any]) -> dict[str, Any]:
    programs = fields["toolchain"]["executables"]
    assert fields["duration_ms"] >= 0
    return {
        **{name: value for name, value in fields.items() if name != "duration_ms"},
        "toolchain": {name: _shown_program(name, found) for name, found in programs.items()},
    }


def recipe(given: Any, blobs: list[str], bindings: dict[str, str]) -> Any:
    with tempfile.TemporaryDirectory() as folder:
        cas = ContentAddressedStore(root=Path(folder) / "cas")
        for blob in blobs:
            cas.put_bytes(bytes.fromhex(blob))
        try:
            result = run_recipe(cas=cas, recipe=given, bindings=bindings)
        except Exception as error:
            raise type(error)(FOLDER.sub("WORK", str(error)).replace(str(cas.root), "CAS")) from None
        fields = _without_luck(plain(result))
        read = lambda ref: _shown_bytes(cas.get_bytes(ref)) if ref else ""  # noqa: E731
        fields |= {name: read(fields[name]) for name in ("stdout_ref", "stderr_ref")}
        fields["outputs"] = [{**output, "ref": read(output["ref"])} for output in fields["outputs"]]
        return json.loads(line(_shown(fields)).replace(str(cas.root), "CAS"))


def check(objects: list[Any], hypothesis: str, context: str | None, modes: list[str]) -> Any:
    """Run a hypothesis in each mode. Shows the answers, the objects that the commits added, and the statuses."""
    ticks = iter(f"2026-01-01T00:00:{second:02}Z" for second in range(60))
    usual = popperpad.pad.utc_now_iso, popperpad.engine.utc_now_iso
    popperpad.pad.utc_now_iso = popperpad.engine.utc_now_iso = lambda: next(ticks)
    try:
        with tempfile.TemporaryDirectory() as folder:
            pad = PopperPad(root=Path(folder) / "pad")
            pad.commit_values(objects=tuple(objects))
            try:
                return [_checked(pad, hypothesis, context, mode) for mode in modes]
            except Exception as error:
                raise type(error)(str(error).replace(str(pad.root), "PAD")) from None
    finally:
        popperpad.pad.utc_now_iso, popperpad.engine.utc_now_iso = usual


def _checked(pad: PopperPad, hypothesis: str, context: str | None, mode: str) -> Any:
    before = len(list(pad.log.iter_records()))
    done = pad.run_hypothesis(hypothesis, context_ref=context, mode=mode)
    records = list(pad.log.iter_records())[before:]
    names: dict[str, str] = {}
    added = []
    for record in records:
        if record["op"] == "add_blob":
            added.append([record["media_type"], _shown_bytes(pad.get_blob(record["blob_ref"]))])
            continue
        value = pad.get_object(record["obj_ref"])
        names[record["obj_ref"]] = f"{value['schema']} {len(names)}"
        added.append(_without_luck(value) if "duration_ms" in value else value)
    assert not records or pad.log.head() == done.record_hash
    *_, last = pad.log.iter_raw_records()
    shown = line(_shown({
        "ok": done.ok, "verdict": done.verdict, "evidence_refs": done.evidence_refs, "edge_refs": done.edge_refs,
        "added": added, "times": [record["created_at"] for record in records], "policy": last["receipt"]["policy_version"],
        "status": pad.status(hypothesis, context_ref=context).state,
    }))  # fmt: skip
    for ref, name in {**names, str(pad.root): "PAD"}.items():
        shown = shown.replace(ref, name)
    return json.loads(shown)


CALLS = {"recipe": recipe, "check": check}
BLOB = b"stored\0\xff"
HERE = "sha256:" + hashlib.sha256(BLOB).hexdigest()
LOST = ref_of("lost")
BIG = 2**70


def _run(recipe: Any, bindings: dict[str, str] | None = None) -> list[Any]:
    return ["runner.recipe", recipe, [BLOB.hex()], bindings or {}]


def _sh(script: str, **fields: Any) -> dict[str, Any]:
    return {"argv": ["sh", "-c", script], **fields}


RECIPES: tuple[Any, ...] = (
    _sh("echo out; echo err >&2"), _sh("exit 3"), _sh("exit 3", expect={"exit_code": 3}), _sh("kill -9 $$"), _sh("kill -9 $$", expect={"exit_code": -9}),
    # The program sees only the environment that is written down.
    _sh("env | grep -v ^PATH= | sort"), _sh("env | sort", env={"PATH": "/usr/bin:/bin", "LANG": None, "A": "b c", "HOME": "", "E": "é"}), _sh("pwd; echo ~; ls -a"),
    # Its files and its input.
    _sh("cat a/b; cat c; ls -lR | cut -c1-10", files={"a/b": {"text": "é"}, "./c": {"ref": HERE}, "d//e/": {"text": "x"}}),
    {"argv": ["cat"], "stdin": {"text": "in"}}, {"argv": ["cat"], "stdin": {"ref": HERE}}, {"argv": ["cat"]}, {"argv": ["cat"], "stdin": {"text": "x" * 200_000}, "max_output_bytes": 199_999},
    {"argv": ["true"], "stdin": {"text": "x" * 200_000}}, _sh("exec <&-; echo done", stdin={"text": "x" * 200_000}), {"argv": ["cat"], "stdin": {"binding": "x"}},
    *({"argv": ["true"], "files": files} for files in (
        {".": {"text": "x"}}, {"a": {"text": "x"}, "a/b": {"text": "y"}}, {"a/b": {"text": "x"}, "a/b/c/d": {"text": "y"}}, {"a": {"ref": LOST}}, {"a": {"ref": "x"}},
        {"a\0b": {"text": "x"}}, {"a\0/b": {"text": "x"}}, {"a": {"binding": "none"}},
    )),
    # What it wrote, whole and cut.
    _sh("printf 'a\\377b\\303'; printf '\\303\\251' >&2", expect={"stdout_contains": "ab", "stderr_contains": "é"}), _sh("printf abc", max_output_bytes=3), _sh("printf abc", max_output_bytes=2),
    _sh("printf abc", max_output_bytes=2, expect={"stdout_contains": "c"}), _sh("printf abc >&2", max_output_bytes=2, expect={"stderr_not_contains": "b"}), _sh("printf abc", max_output_bytes=BIG),
    _sh("printf 'a\\303\\251'", max_output_bytes=2), _sh("yes | head -c 300000; yes | head -c 300000 >&2", max_output_bytes=70_000),
    *(_sh("echo one; echo two", expect={"stdout_regex": pattern}) for pattern in ("^two$", "(?m)^two$", "o.*o", "(?s)o.*w", "[", "(?a)(?u)a", "", "(?i)ONE\\s")),
    _sh("echo x", max_output_bytes=1, expect={"stdout_regex": "x"}),
    # What it left behind.
    _sh("mkdir d; echo x > d/f; ln -s d/f q; ln -s /etc/passwd p; mkfifo z; ln -s none n", capture_paths=["d", "p", "d/f", "q", "z", "./q", "n", "none", "d//f", "\0"]),
    _sh("echo abc > a", artifacts={"one": {"path": "a", "max_bytes": 2, "media_type": "text/plain"}, "all": {"path": "./a"}, "exact": {"path": "a", "max_bytes": 4}, "none": {"path": "b"}}),
    _sh("echo abc > a", capture_paths=["a", "a"], max_capture_bytes=3), _sh("echo abc > a", capture_paths=["a"], max_capture_bytes=BIG), _sh("true", capture_paths=["a"], max_capture_bytes=BIG),
    _sh("ln -s . s; echo x > a", capture_paths=["s/a", "s/s/a"]), _sh("ln -s l l", capture_paths=["l"], expect={"files_not_exist": ["l"]}),
    *(_sh("echo > a; mkdir b; ln -s none c", expect=expect) for expect in (
        {"files_exist": ["a", "b"]}, {"files_exist": ["a", "c"]}, {"files_not_exist": ["c", "a"]}, {"files_exist": ["./a", "b/"], "files_not_exist": ["d", "a/x", "\0"]},
    )),
    _sh("mkdir -p a/b; echo x > a/b/c; chmod 0 a/b a"), _sh("mkdir a; chmod 0 a", expect={"files_exist": ["a"]}),
    # Programs that cannot be run.
    *({"argv": argv} for argv in ([""], ["."], ["./"], [".."], ["/usr"], ["no such program"], ["./none"], ["/none/x"], ["a\\b"], ["true", "a\0b"], ["tr\0ue"], ["no/such/program"], ["sh/"])),
    {"argv": ["./tool"], "files": {"tool": {"text": "#!/bin/sh\n"}}}, {"argv": ["tool"], "files": {"tool": {"text": "x"}}, "env": {"PATH": ""}},
    {"argv": ["a/b"], "files": {"a": {"text": "x"}}}, {"argv": ["b"], "files": {"a": {"text": "x"}}, "env": {"PATH": "a:none"}}, {"argv": ["b"], "files": {"a": {"text": "x"}}, "env": {"PATH": "none:a"}},
    {"argv": ["b"], "files": {"d/b": {"text": "x"}}, "env": {"PATH": "a:d:none"}}, {"argv": ["true"], "env": {"PATH": None}}, {"argv": ["sh", "-c", "true"], "env": {"PATH": "none:/usr/bin:/bin"}},
    {"argv": ["true"], "env": {"A=B": "x"}}, {"argv": ["true"], "env": {"A": "x\0"}}, {"argv": ["true"], "env": {"A\0": "x"}}, {"argv": ["true\0"], "env": {"A=": "x"}},
    # Programs that do not end in time, and those that they leave behind.
    _sh("sleep 60", timeout_ms=100), _sh("echo early; sleep 60 & sleep 60", timeout_ms=100), _sh("sleep 60 & echo early", timeout_ms=100), _sh("exec >&- 2>&-; sleep 60", timeout_ms=100),
    _sh("trap '' TERM HUP; sleep 60", timeout_ms=100), _sh("sleep 60 >&- 2>&- & echo done"), {"argv": ["cat"], "stdin": {"text": "x" * 200_000}, "timeout_ms": 20_000},
    *({"argv": ["true"], "timeout_ms": time} for time in (2**31 - 1, 2**31, 9_223_372_036_854, 9_223_372_036_855, 2**64, BIG, 10**400)), {"argv": ["none"], "timeout_ms": BIG},
    # What must be there first.
    _sh("true", requires=["sh", "cat"]), _sh("true", requires=["sh", "none"]), _sh("true", requires=["sh"], requires_paths=["/", "/none"]), _sh("true", requires_paths=["/", "/usr/bin"]),
    _sh("true", requires=["/bin/sh", ""]), _sh("true", requires=["/bin/sh", "sh", "/none"]), _sh("true", requires=["/bin/sh", "./none/sh"]), _sh("true", requires_paths=["\0"]), _sh("true", requires=["s\0"]), _sh("true", requires=["/usr"]),
    {}, [], {"argv": []}, {"argv": [1]}, {"argv": ["true"], "expect": {"stdout_regex": "a{99999999999}"}}, {"argv": ["true"], "files": {"a": {"text": ""}}}, {"argv": ["true"], "files": {"../a": {"text": "x"}}},
)  # fmt: skip


def _stored(name: str, verdict: str, given: dict[str, Any]) -> dict[str, Any]:
    return {"schema": "popperpad/recipe/v1", "recipe_id": name, "verdict_on_pass": verdict, **given}


SUITES: tuple[tuple[Any, ...], ...] = (
    (("support", _sh("echo yes")),),
    (("support", _sh("exit 1")), ("refute", _sh("echo no > proof", capture_paths=["proof"], artifacts={"why": {"path": "proof", "media_type": "text/plain"}}))),
    (("support", _sh("echo same")), ("support", _sh("echo same", timeout_ms=9_000)), ("refute", _sh("exit 1")), ("refute", _sh("echo same"))),
    (("support", _sh("true")), ("support", {"argv": ["none"]})), (("refute", _sh("exit 1")), ("refute", {"argv": ["none"]})), (("neutral", _sh("true")),),
    (("support", _sh("true")), ("support", _sh("sleep 60", timeout_ms=50)), ("support", _sh("exit 2"))),
    (("support", _sh("echo a; echo a >&2; echo a > a", capture_paths=["a"])),), (("support", _sh("printf abc", max_output_bytes=2)),),
)  # fmt: skip


def _suite(recipes: tuple[Any, ...], context: str | None, modes: tuple[str, ...] = ("prove", "refute", "prove")) -> list[Any]:
    stored = [_stored(f"r{at}", verdict, given) for at, (verdict, given) in enumerate(recipes)]
    claim = _hypothesis("claim", [ref_of(recipe) for recipe in stored])
    return ["runner.check", [DOMAIN, CONTEXT, *stored, claim], ref_of(claim), context, list(modes)]


def cases() -> Iterator[list[Any]]:
    for given in RECIPES:
        yield _run(given)
    for bindings in ({"x": HERE}, {"x": LOST}, {"x": ""}, {"y": HERE}, {"x": "x"}):
        yield _run({"argv": ["cat"], "stdin": {"binding": "x"}}, bindings)
    for suite in SUITES:
        for context in (None, C):
            yield _suite(suite, context)
    yield _suite(SUITES[0], "x")
    twice = _suite(SUITES[0], None)
    claim = {**twice[1][-1], "check_recipe_refs": twice[1][-1]["check_recipe_refs"] * 2}
    yield ["runner.check", [*twice[1][:-1], claim], ref_of(claim), None, ["prove"]]
    for refs in ([], [LOST], [C]):
        claim = _hypothesis("claim", refs)
        yield ["runner.check", [CONTEXT, claim], ref_of(claim), None, ["prove"]]


WORDS = ("a", "b", "ab", "é", "\\377", "", "a b")
STEPS = (
    "echo {}", "echo {} >&2", "printf '{}'", "printf '{}' >&2", "echo {} > out", "echo {} >> a", "mkdir d", "echo {} > d/f", "ln -s out link", "rm -f a", "cat", "cat a", "ls", "exit 1", "exit 0", "kill -15 $$",
    "false", "head -c 1", "env | grep ^A", "yes | head -c 5000", "exec <&-", "exec >&-", "sleep 0.01", "echo {} | tr a b",
)  # fmt: skip
PATHS = ("a", "out", "d", "d/f", "link", "./a", "none", "d/", "a/b")
PATTERNS = ("a", "^a", "b$", "\\w+\\s", "é", "(?m)^b$", "(a|b)+\\n\\Z", "[^a]", "(")


def _random_recipe(rng: random.Random) -> dict[str, Any]:
    steps = [rng.choice(STEPS).format(rng.choice(WORDS)) for _ in range(rng.randrange(1, 6))]
    texts = lambda: rng.choice(("a", "b", "é", "a\n", "x"))  # noqa: E731
    fields = {
        "files": {rng.choice(("a", "out", "d/f", "e")): {"text": rng.choice(WORDS) or "x"} for _ in range(rng.randrange(3))},
        "stdin": rng.choice(({"text": "in\nab\n"}, {"ref": HERE}, {"ref": LOST})) if rng.random() < 0.6 else None,
        "env": {"A": rng.choice(("1", None, "a b"))},
        "expect": {name: value for name, value in {
            "exit_code": rng.choice((0, 0, 1, -15)), "stdout_contains": texts(), "stderr_not_contains": texts(), "stdout_regex": rng.choice(PATTERNS),
            "files_exist": [rng.choice(PATHS)], "files_not_exist": [rng.choice(PATHS)],
        }.items() if rng.random() < 0.3},
        "capture_paths": rng.choices(PATHS, k=2),
        "artifacts": {rng.choice("xy"): {"path": rng.choice(PATHS), "max_bytes": rng.choice((1, 3, 100))}},
        "max_output_bytes": rng.choice((1, 3, 4_096, 5_000, 65_536)),
        "max_capture_bytes": rng.choice((1, 2, 10)),
    }  # fmt: skip
    return _sh("; ".join(steps), **{name: value for name, value in fields.items() if rng.random() < 0.5})


def random_call(rng: random.Random) -> list[Any]:
    if rng.random() < 0.7:
        return _run(_random_recipe(rng))
    recipes = tuple((rng.choice(("support", "support", "refute", "neutral")), _random_recipe(rng)) for _ in range(rng.randrange(1, 4)))
    return _suite(recipes, rng.choice((None, C)), (rng.choice(("prove", "refute")), "prove"))
