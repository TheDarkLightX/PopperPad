"""What a recipe asks the shell to do, and whether a process did what the recipe expects."""

from __future__ import annotations

import random
import re
from collections.abc import Callable, Iterator
from typing import Any
from unittest.mock import patch

from changes import MISSING, Change, changed, pairs, singles
from plain import plain
from popperpad.core import recipe as reference
from popperpad.core.recipe import ProcessObservation, RecipePlan

PATTERN_KEYS = ("stdout_regex", "stderr_regex")


class Patterns:
    """Python's ``re``, noting what the reference asks it and in which order."""

    error = re.error

    def __init__(self) -> None:
        self.asked: list[list[str]] = []

    def compile(self, pattern: str) -> None:
        self.asked.append(["compile", pattern])
        re.compile(pattern)

    def search(self, pattern: str, text: str) -> object:
        self.asked.append(["search", pattern, text])
        return re.search(pattern, text)


def _with_patterns(call: Callable[[], Any]) -> dict[str, Any]:
    patterns = Patterns()
    with patch.object(reference, "re", patterns):
        return {"asked": patterns.asked, "result": plain(call())}


def _plan(recipe: Any, _engine: Any) -> Any:
    return _with_patterns(lambda: reference.plan_recipe(recipe))


def _evaluate(recipe: Any, observed: dict[str, Any], _engine: Any) -> Any:
    plan = reference.plan_recipe(recipe)
    assert isinstance(plan, RecipePlan)
    observation = ProcessObservation(
        observed["exit_code"], observed["stdout_text"], observed["stderr_text"], frozenset(observed["existing_paths"]),
        observed["stdout_cut"], observed["stderr_cut"],
    )
    return _with_patterns(lambda: reference.evaluate_observation(plan, observation))


CALLS = {
    "normalize_relative_path": lambda path, field: plain(reference.normalize_relative_path(path, field)),
    "plan_recipe": _plan,
    "evaluate_observation": _evaluate,
}


def _engine(recipe: Any, texts: tuple[str, ...] = ()) -> dict[str, Any]:
    """What Python's ``re`` says about the patterns of a recipe. The Rust core asks for it."""
    expect = recipe.get("expect") if isinstance(recipe, dict) else None
    patterns = [expect[key] for key in PATTERN_KEYS if isinstance(expect.get(key), str)] if isinstance(expect, dict) else []
    compiled: dict[str, Any] = {}
    for pattern in patterns:
        try:
            re.compile(pattern)
            compiled[pattern] = None
        except (re.error, OverflowError, RecursionError) as error:
            compiled[pattern] = {"refused": str(error)}
        except ValueError as error:
            compiled[pattern] = {"raised": str(error)}
    found = [
        [pattern, text, re.search(pattern, text) is not None]
        for pattern in compiled for text in texts if compiled[pattern] is None
    ]
    return {"compile": compiled, "search": found}


def _plan_call(recipe: Any) -> list[Any]:
    return ["recipe.plan_recipe", recipe, _engine(recipe)]


def _evaluate_call(recipe: Any, observed: dict[str, Any]) -> list[Any]:
    engine = _engine(recipe, (observed["stdout_text"], observed["stderr_text"]))
    return ["recipe.evaluate_observation", recipe, observed, engine]


FULL = {
    "argv": ["${PYTHON}", "check.py", ""],
    "timeout_ms": 1_000,
    "max_output_bytes": 1,
    "max_capture_bytes": 2**70,
    "expect": {
        "exit_code": -9, "stdout_contains": "", "stderr_contains": "w", "stdout_not_contains": "x", "stderr_not_contains": "y",
        "stdout_regex": "^a", "stderr_regex": "b$", "files_exist": [" out\\a.txt "], "files_not_exist": ["b", "a"],
    },
    "capture_paths": ["b/c", "a"],
    "files": {"z\\y": {"text": "é"}, " a ": {"ref": "sha256:0"}, "m": {"binding": "name"}},
    "stdin": {"text": "in"},
    "env": {"B": "1", "A": None, "C": ""},
    "artifacts": {"two": {"path": "q\\r", "max_bytes": 5, "media_type": "text/plain"}, "one": {"path": "p"}},
    "requires": ["z3"],
    "requires_paths": ["lib", "/abs"],
}
# One change for every rejection of the reference, in no special order. Their pairs show which check comes first.
REJECTED: tuple[Change, ...] = (
    ("argv", "tool"), ("argv.0", 5), ("argv", []), ("timeout_ms", 0), ("max_output_bytes", True), ("max_capture_bytes", "1"),
    ("expect", []), ("expect.exit_code", None), ("expect.stdout_contains", 1), ("expect.stderr_contains", 1),
    ("expect.stdout_not_contains", 1), ("expect.stderr_not_contains", 1), ("expect.stdout_regex", 1), ("expect.stdout_regex", "("),
    ("expect.stderr_regex", 1), ("expect.stderr_regex", "[a-"), ("expect.files_exist", {}), ("expect.files_not_exist", {}),
    ("expect.files_exist.0", "/a"), ("expect.files_not_exist.1", ".."), ("capture_paths", 1), ("capture_paths.1", "a/../b"),
    ("files", [0]), ("files.z\\y", 5), ("files.a", {"text": "t"}), ("files. a ", {}), ("files./abs", {"text": "t"}),
    ("files", {"a": {"text": "x"}, " a": 5}),
    ("files.m", {"binding": 5}), ("files.z\\y.text", ""), ("stdin", 5), ("stdin.ref", "r"), ("stdin.text", None), ("env", 5),
    ("env.", "v"), ("env.B", 5), ("artifacts", 5), ("artifacts.", {"path": "p"}), ("artifacts.two", None), ("artifacts.two.path", 5),
    ("artifacts.two.max_bytes", 0), ("artifacts.two.media_type", ""), ("artifacts.one.path", ".."), ("requires", 5),
    ("requires_paths.0", None),
)
FALSE_VALUES = (None, False, 0, 0.0, "", [], {})
OTHERS: tuple[Change, ...] = (
    *((path, value) for path in (*FULL, *(f"expect.{key}" for key in FULL["expect"]), "stdin.text", "artifacts.two.max_bytes",
                                 "artifacts.two.media_type", "artifacts.two.path") for value in (*FALSE_VALUES, True, 5, "5")),
    *((path, MISSING) for path in (*FULL, *(f"expect.{key}" for key in FULL["expect"]), "artifacts.one.path", "stdin.text")),
    ("timeout_ms", -1), ("timeout_ms", 1.0), ("timeout_ms", 2**64), ("expect.exit_code", 2**70), ("expect.stdout_regex", "a{99999999999999999999}"),
    ("expect.stdout_regex", "(?a)(?u)a"), ("expect.stderr_regex", "(?a)(?u)a"), ("expect.stderr_regex", "^a"), ("expect.stdout_regex", "é("),
    ("stdin", {"text": "t", "binding": None}), ("stdin", {"text": "t", "other": 1}), ("stdin", {"ref": None}), ("stdin", {"binding": "x"}),
    ("files.z/y", {"text": "same path"}), ("files.  ", {"text": "t"}),
)
PATHS = (
    "a", " a ", "a/b", "a\\b", "/a", "\\a", " /a", "..", "../a", "a/..", "a/.. /b", " ../a", "a\\..\\b", "a..b", "...", ".", "./a", "a//b", "", " ", "\\",
    "C:\\a", "a\n", "\x0b\x0c\x1c\x1d\x1e\x1f\x85\xa0\u1680\u2000\u200a\u2028\u2029\u202f\u205f\u3000a\x1b", "\u200ba\ufeff", "\x00", "\u180e", "é ",
    None, 5, ["a"],
)
HOLDS = {
    "exit_code": 0, "stdout_contains": "yes", "stderr_contains": "warn", "stdout_not_contains": "no", "stderr_not_contains": "no",
    "stdout_regex": "^y.s$", "stderr_regex": "n", "files_exist": ["a", "b"], "files_not_exist": ["c", "d"],
}
# One change for every expectation, after which it does not hold.
BROKEN: tuple[Change, ...] = (
    ("exit_code", 2), ("stdout_contains", "YES"), ("stderr_contains", "yes"), ("stdout_not_contains", "e"), ("stderr_not_contains", "warn"),
    ("stdout_regex", "^es"), ("stderr_regex", "s$"), ("files_exist.1", "c"), ("files_not_exist.0", "b"),
)
OBSERVED = {
    "exit_code": 0, "stdout_text": "yes", "stderr_text": "warn", "existing_paths": ["a", "b"], "stdout_cut": False, "stderr_cut": False,
}
CUT = ({"stdout_cut": True}, {"stderr_cut": True}, {"stdout_cut": True, "stderr_cut": True})


def cases() -> Iterator[list[Any]]:
    for path in PATHS:
        yield ["recipe.normalize_relative_path", path, "place"]
    for recipe in (FULL, {"argv": ["a"]}, None, [], "argv", *singles(FULL, (*REJECTED, *OTHERS)), *pairs(FULL, REJECTED)):
        yield _plan_call(recipe)
    broken = [*singles(HOLDS, BROKEN), *pairs(HOLDS, BROKEN), *singles(HOLDS, [(key, MISSING) for key in HOLDS])]
    for expect in (HOLDS, {}, *broken, changed(HOLDS, "files_exist", ["c", "d"]), changed(HOLDS, "files_not_exist", ["b", "a"])):
        yield _evaluate_call({"argv": ["a"], "expect": expect}, OBSERVED)
    for cut in CUT:
        for expect in (HOLDS, {}, *singles(HOLDS, BROKEN), *({key: value} for key, value in HOLDS.items())):
            yield _evaluate_call({"argv": ["a"], "max_output_bytes": 5, "expect": expect}, {**OBSERVED, **cut})
    for observed in ({**OBSERVED, "exit_code": -9}, {**OBSERVED, "stdout_text": "", "stderr_text": "", "existing_paths": []}):
        yield _evaluate_call({"argv": ["a"], "expect": HOLDS}, observed)


SAFE_PATTERNS = ("a", "^a", "b$", "a+b", "(a|b)*c", "[ab]{2}", "\\d", "(?i)A", ".", "", "é", "(?s)a.b", "\\bab\\b", "(?=a)", "(a)\\1")
BAD_PATTERNS = ("(", "[a-", "*", "a{3,2}", "\\", "(?P<n>a)(?P<n>b)", "a(?i)", "(?a)(?u)a", "a{99999999999999999999}", "\\8", "(?<=a+)b")
WORDS = ("a", "b", "ab", "aab", "a b", "", "1", "é", "a\nb", "abc", "aa")
DAMAGE = (None, True, False, 0, 1, -1, 1.5, 2**64, "", "x", "..", "/x", [], ["x"], [1], {}, {"text": "x"}, {"path": "x"}, MISSING)


def _choice(rng: random.Random, common: tuple[Any, ...], rare: tuple[Any, ...]) -> Any:
    return rng.choice(common if rng.random() < 0.97 else rare)


def _path(rng: random.Random) -> str:
    return _choice(rng, ("a", "b", " c", "d/e", "d\\e", "f.g", "é"), ("..", "/a", "", " ", "a/../b"))


def _some(rng: random.Random, make: Callable[[random.Random], Any]) -> list[Any]:
    return [make(rng) for _ in range(rng.choice((0, 0, 1, 1, 2, 3)))]


def _expect(rng: random.Random) -> dict[str, Any]:
    expect: dict[str, Any] = {"exit_code": rng.choice((0, 0, 0, 1, 2**65))}
    for key in ("stdout_contains", "stderr_contains", "stdout_not_contains", "stderr_not_contains"):
        expect[key] = rng.choice(WORDS)
    for key in PATTERN_KEYS:
        expect[key] = _choice(rng, SAFE_PATTERNS, BAD_PATTERNS)
    expect |= {"files_exist": _some(rng, _path), "files_not_exist": _some(rng, _path)}
    return {key: value for key, value in expect.items() if rng.random() < 0.5}


def _input(rng: random.Random) -> dict[str, str]:
    return {rng.choice(("ref", "text", "binding")): _choice(rng, ("x", "é"), ("",))}


def _artifact(rng: random.Random) -> dict[str, Any]:
    artifact = {"path": _path(rng), "max_bytes": rng.choice((1, None, 2**70)), "media_type": "text/plain"}
    return {key: value for key, value in artifact.items() if key == "path" or rng.random() < 0.5}


def _recipe(rng: random.Random) -> dict[str, Any]:
    recipe = {
        "argv": ["tool", *_some(rng, lambda rng: rng.choice(WORDS))],
        "timeout_ms": rng.choice((1, None, 2**70)),
        "max_output_bytes": rng.randrange(1, 9),
        "max_capture_bytes": rng.randrange(1, 9),
        "expect": _expect(rng),
        "capture_paths": _some(rng, _path),
        "files": {f"{_path(rng)}{index}": _input(rng) for index in range(rng.randrange(3))},
        "stdin": _input(rng),
        "env": {rng.choice("ABC"): rng.choice(("v", None)) for _ in range(rng.randrange(3))},
        "artifacts": {rng.choice("ABC"): _artifact(rng) for _ in range(rng.randrange(3))},
        "requires": _some(rng, lambda rng: rng.choice(WORDS)),
        "requires_paths": _some(rng, lambda rng: rng.choice(WORDS)),
    }
    return {key: value for key, value in recipe.items() if key == "argv" or rng.random() < 0.6}


def _places(value: Any, prefix: str = "") -> Iterator[str]:
    """The path of every value inside nested JSON."""
    entries = value.items() if isinstance(value, dict) else enumerate(value) if isinstance(value, list) else ()
    for key, child in entries:
        if "." not in str(key):
            yield f"{prefix}{key}"
            yield from _places(child, f"{prefix}{key}.")


def _random_observation(rng: random.Random) -> dict[str, Any]:
    texts = [rng.choice(WORDS) + rng.choice(WORDS) for _ in range(2)]
    paths = sorted({_path(rng) for _ in range(rng.randrange(4))} - {""})
    return {
        "exit_code": rng.choice((0, 0, 0, 1)), "stdout_text": texts[0], "stderr_text": texts[1], "existing_paths": paths,
        "stdout_cut": rng.random() < 0.2, "stderr_cut": rng.random() < 0.2,
    }


def _kept_expect(rng: random.Random, observed: dict[str, Any]) -> dict[str, Any]:
    """Expectations that mostly hold for the observation, so that every one of them can be the first that does not."""
    expect: dict[str, Any] = {"exit_code": observed["exit_code"] if rng.random() < 0.9 else 7}
    for stream in ("stdout", "stderr"):
        text = observed[f"{stream}_text"]
        start = rng.randrange(len(text) + 1)
        expect[f"{stream}_contains"] = text[start:start + 2] if rng.random() < 0.9 else rng.choice(WORDS)
        absent = [word for word in WORDS if word not in text]
        expect[f"{stream}_not_contains"] = rng.choice(absent) if rng.random() < 0.9 else rng.choice(WORDS)
        found = [pattern for pattern in SAFE_PATTERNS if re.search(pattern, text)]
        expect[f"{stream}_regex"] = rng.choice(found) if rng.random() < 0.9 else rng.choice(SAFE_PATTERNS)
    for key, wanted in (("files_exist", True), ("files_not_exist", False)):
        expect[key] = [path for path in _some(rng, _path) if (path in observed["existing_paths"]) is wanted or rng.random() < 0.1]
    return {key: value for key, value in expect.items() if key == "exit_code" or rng.random() < 0.7}


def random_call(rng: random.Random) -> list[Any]:
    if rng.random() < 0.4:
        observed = _random_observation(rng)
        recipe = {"argv": ["tool"], "expect": _kept_expect(rng, observed)}
        if isinstance(reference.plan_recipe(recipe), RecipePlan):
            return _evaluate_call(recipe, observed)
    if rng.random() < 0.05:
        path = "".join(rng.choice((" ", "\t", "\\", "/", ".", "a", "\x1c", "\u2003", "é")) for _ in range(rng.randrange(8)))
        return ["recipe.normalize_relative_path", path, "place"]
    recipe = _recipe(rng)
    if rng.random() < 0.5:
        place, value = rng.choice(list(_places(recipe))), rng.choice(DAMAGE)
        if value is not MISSING or not place.rpartition(".")[2].isdigit():
            recipe = changed(recipe, place, value)
    return _plan_call(recipe)
