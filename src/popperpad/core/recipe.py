from __future__ import annotations

import re
from dataclasses import dataclass
from typing import Any, Iterator, Mapping

from .result import Reject
from .values import DeeplyImmutable, FrozenDict, freeze_json


@dataclass(frozen=True, slots=True)
class InputSpec(DeeplyImmutable):
    kind: str  # ref|text|binding
    value: str

    def __post_init__(self) -> None:
        if type(self.kind) is not str or self.kind not in {"ref", "text", "binding"}:
            raise ValueError("input kind must be ref, text, or binding")
        _require_exact_string("value", self.value)
        DeeplyImmutable.__post_init__(self)


@dataclass(frozen=True, slots=True)
class ArtifactPlan(DeeplyImmutable):
    path: str
    max_bytes: int | None = None
    media_type: str = "application/octet-stream"

    def __post_init__(self) -> None:
        _require_exact_string("path", self.path)
        if self.max_bytes is not None and (
            type(self.max_bytes) is not int or self.max_bytes <= 0
        ):
            raise TypeError("max_bytes must be null or a positive integer")
        _require_exact_string("media_type", self.media_type)
        DeeplyImmutable.__post_init__(self)


@dataclass(frozen=True, slots=True)
class Expectations(DeeplyImmutable):
    exit_code: int = 0
    stdout_contains: str | None = None
    stderr_contains: str | None = None
    stdout_not_contains: str | None = None
    stderr_not_contains: str | None = None
    stdout_regex: str | None = None
    stderr_regex: str | None = None
    files_exist: tuple[str, ...] = ()
    files_not_exist: tuple[str, ...] = ()

    def __post_init__(self) -> None:
        if type(self.exit_code) is not int:
            raise TypeError("exit_code must be an integer")
        for field_name in (
            "stdout_contains",
            "stderr_contains",
            "stdout_not_contains",
            "stderr_not_contains",
            "stdout_regex",
            "stderr_regex",
        ):
            value = getattr(self, field_name)
            if value is not None and type(value) is not str:
                raise TypeError(f"{field_name} must be null or a string")
        _require_exact_string_tuple("files_exist", self.files_exist)
        _require_exact_string_tuple("files_not_exist", self.files_not_exist)
        DeeplyImmutable.__post_init__(self)


@dataclass(frozen=True, slots=True)
class RecipePlan(DeeplyImmutable):
    argv: tuple[str, ...]
    timeout_ms: int
    max_output_bytes: int
    max_capture_bytes: int
    expectations: Expectations
    capture_paths: tuple[str, ...]
    artifacts: FrozenDict[ArtifactPlan]
    stdin: InputSpec | None
    env: FrozenDict[str | None]
    files: FrozenDict[InputSpec]
    requires: tuple[str, ...]
    requires_paths: tuple[str, ...]

    def __post_init__(self) -> None:
        _require_exact_string_tuple("argv", self.argv, non_empty=True)
        for field_name in ("timeout_ms", "max_output_bytes", "max_capture_bytes"):
            value = getattr(self, field_name)
            if type(value) is not int or value <= 0:
                raise TypeError(f"{field_name} must be a positive integer")
        if type(self.expectations) is not Expectations:
            raise TypeError("expectations must be Expectations")
        _require_exact_string_tuple("capture_paths", self.capture_paths)
        if type(self.artifacts) is not FrozenDict or not all(
            type(value) is ArtifactPlan for value in self.artifacts.values()
        ):
            raise TypeError("artifacts must contain ArtifactPlan values")
        if self.stdin is not None and type(self.stdin) is not InputSpec:
            raise TypeError("stdin must be null or InputSpec")
        if type(self.env) is not FrozenDict or not all(
            value is None or type(value) is str for value in self.env.values()
        ):
            raise TypeError("env must contain strings or null")
        if type(self.files) is not FrozenDict or not all(
            type(value) is InputSpec for value in self.files.values()
        ):
            raise TypeError("files must contain InputSpec values")
        _require_exact_string_tuple("requires", self.requires)
        _require_exact_string_tuple("requires_paths", self.requires_paths)
        DeeplyImmutable.__post_init__(self)


@dataclass(frozen=True, slots=True)
class ProcessObservation(DeeplyImmutable):
    """What a finished process left behind. A text that was cut holds only the first part of the output."""

    exit_code: int
    stdout_text: str
    stderr_text: str
    existing_paths: frozenset[str]
    stdout_cut: bool
    stderr_cut: bool

    def __post_init__(self) -> None:
        if type(self.exit_code) is not int:
            raise TypeError("exit_code must be an integer")
        _require_exact_string("stdout_text", self.stdout_text, non_empty=False)
        _require_exact_string("stderr_text", self.stderr_text, non_empty=False)
        if type(self.existing_paths) is not frozenset or not all(
            type(path) is str for path in self.existing_paths
        ):
            raise TypeError("existing_paths must be a frozenset of strings")
        if type(self.stdout_cut) is not bool or type(self.stderr_cut) is not bool:
            raise TypeError("stdout_cut and stderr_cut must be booleans")
        DeeplyImmutable.__post_init__(self)


@dataclass(frozen=True, slots=True)
class RecipeEvaluation(DeeplyImmutable):
    status: str  # PASS|FAIL|ERROR
    reason: str

    def __post_init__(self) -> None:
        if type(self.status) is not str or self.status not in {"PASS", "FAIL", "ERROR"}:
            raise ValueError("status must be PASS, FAIL or ERROR")
        _require_exact_string("reason", self.reason, non_empty=False)
        DeeplyImmutable.__post_init__(self)


def _require_exact_string(field_name: str, value: object, *, non_empty: bool = True) -> None:
    if type(value) is not str or (non_empty and not value):
        suffix = "non-empty " if non_empty else ""
        raise TypeError(f"{field_name} must be a {suffix}string")


def _require_exact_string_tuple(
    field_name: str,
    value: object,
    *,
    non_empty: bool = False,
) -> None:
    if type(value) is not tuple or (non_empty and not value) or not all(
        type(item) is str for item in value
    ):
        raise TypeError(f"{field_name} must be a tuple of strings")


def _reject(code: str, *, field: str, reason: str) -> Reject:
    details = freeze_json({"field": field, "reason": reason})
    assert isinstance(details, FrozenDict)
    return Reject(code=code, details=details)


def _positive_int(value: Any, default: int, field: str) -> int | Reject:
    candidate = default if value is None else value
    if not isinstance(candidate, int) or isinstance(candidate, bool) or candidate <= 0:
        return _reject("INVALID_RECIPE", field=field, reason="must be a positive integer")
    return candidate


def _string_tuple(value: Any, field: str) -> tuple[str, ...] | Reject:
    if value is None:
        return ()
    if not isinstance(value, (list, tuple)) or isinstance(value, (str, bytes)):
        return _reject("INVALID_RECIPE", field=field, reason="must be an array of strings")
    out: list[str] = []
    for item in value:
        if not isinstance(item, str):
            return _reject("INVALID_RECIPE", field=field, reason="must contain only strings")
        out.append(item)
    return tuple(out)


def normalize_relative_path(value: Any, field: str) -> str | Reject:
    if not isinstance(value, str) or not value.strip():
        return _reject("INVALID_RECIPE", field=field, reason="must be a non-empty relative path")
    normalized = value.strip().replace("\\", "/")
    if normalized.startswith("/") or ".." in normalized.split("/"):
        return _reject("INVALID_RECIPE", field=field, reason="must not be absolute or contain '..'")
    return normalized


def _input_spec(value: Any, field: str) -> InputSpec | Reject:
    if not isinstance(value, Mapping):
        return _reject("INVALID_RECIPE", field=field, reason="must be an object")
    present = tuple(key for key in ("ref", "text", "binding") if key in value)
    if len(present) != 1:
        return _reject("INVALID_RECIPE", field=field, reason="must contain exactly one of ref, text, binding")
    key = present[0]
    raw = value.get(key)
    if not isinstance(raw, str):
        return _reject("INVALID_RECIPE", field=f"{field}.{key}", reason="must be a string")
    return InputSpec(kind=key, value=raw)


def _expectations(value: Any) -> Expectations | Reject:
    if value is None:
        value = {}
    if not isinstance(value, Mapping):
        return _reject("INVALID_RECIPE", field="expect", reason="must be an object")
    exit_code = value.get("exit_code", 0)
    if not isinstance(exit_code, int) or isinstance(exit_code, bool):
        return _reject("INVALID_RECIPE", field="expect.exit_code", reason="must be an integer")

    strings: dict[str, str | None] = {}
    for key in (
        "stdout_contains",
        "stderr_contains",
        "stdout_not_contains",
        "stderr_not_contains",
        "stdout_regex",
        "stderr_regex",
    ):
        raw = value.get(key)
        if raw is not None and not isinstance(raw, str):
            return _reject("INVALID_RECIPE", field=f"expect.{key}", reason="must be a string")
        if key.endswith("_regex") and raw is not None:
            try:
                re.compile(raw)
            except (re.error, OverflowError, RecursionError) as exc:
                return _reject("INVALID_RECIPE", field=f"expect.{key}", reason=f"invalid regex: {exc}")
        strings[key] = raw

    files_exist = _string_tuple(value.get("files_exist"), "expect.files_exist")
    if isinstance(files_exist, Reject):
        return files_exist
    files_not_exist = _string_tuple(value.get("files_not_exist"), "expect.files_not_exist")
    if isinstance(files_not_exist, Reject):
        return files_not_exist
    normalized_exist: list[str] = []
    normalized_not_exist: list[str] = []
    for index, path in enumerate(files_exist):
        normalized = normalize_relative_path(path, f"expect.files_exist[{index}]")
        if isinstance(normalized, Reject):
            return normalized
        normalized_exist.append(normalized)
    for index, path in enumerate(files_not_exist):
        normalized = normalize_relative_path(path, f"expect.files_not_exist[{index}]")
        if isinstance(normalized, Reject):
            return normalized
        normalized_not_exist.append(normalized)

    return Expectations(
        exit_code=exit_code,
        files_exist=tuple(normalized_exist),
        files_not_exist=tuple(normalized_not_exist),
        **strings,
    )


def plan_recipe(recipe: Mapping[str, Any]) -> RecipePlan | Reject:
    """Parse untrusted recipe data once into an owned immutable execution plan."""

    if not isinstance(recipe, Mapping):
        return _reject("INVALID_RECIPE", field="recipe", reason="must be an object")
    argv = _string_tuple(recipe.get("argv"), "argv")
    if isinstance(argv, Reject):
        return argv
    if not argv:
        return _reject("INVALID_RECIPE", field="argv", reason="must be non-empty")

    timeout_ms = _positive_int(recipe.get("timeout_ms"), 30_000, "timeout_ms")
    if isinstance(timeout_ms, Reject):
        return timeout_ms
    max_output_bytes = _positive_int(recipe.get("max_output_bytes"), 65_536, "max_output_bytes")
    if isinstance(max_output_bytes, Reject):
        return max_output_bytes
    max_capture_bytes = _positive_int(recipe.get("max_capture_bytes"), 1_048_576, "max_capture_bytes")
    if isinstance(max_capture_bytes, Reject):
        return max_capture_bytes

    expectations = _expectations(recipe.get("expect"))
    if isinstance(expectations, Reject):
        return expectations

    raw_capture = _string_tuple(recipe.get("capture_paths"), "capture_paths")
    if isinstance(raw_capture, Reject):
        return raw_capture
    capture_paths: list[str] = []
    for index, path in enumerate(raw_capture):
        normalized = normalize_relative_path(path, f"capture_paths[{index}]")
        if isinstance(normalized, Reject):
            return normalized
        capture_paths.append(normalized)

    raw_files = recipe.get("files", {}) or {}
    if not isinstance(raw_files, Mapping):
        return _reject("INVALID_RECIPE", field="files", reason="must be an object")
    files: list[tuple[str, InputSpec]] = []
    normalized_file_paths: set[str] = set()
    for name, raw_spec in raw_files.items():
        normalized = normalize_relative_path(name, f"files.{name}")
        if isinstance(normalized, Reject):
            return normalized
        if normalized in normalized_file_paths:
            return _reject(
                "INVALID_RECIPE",
                field=f"files.{name}",
                reason="duplicates a normalized file path",
            )
        normalized_file_paths.add(normalized)
        parsed = _input_spec(raw_spec, f"files.{name}")
        if isinstance(parsed, Reject):
            return parsed
        files.append((normalized, parsed))

    raw_stdin = recipe.get("stdin")
    stdin: InputSpec | None = None
    if raw_stdin is not None:
        parsed_stdin = _input_spec(raw_stdin, "stdin")
        if isinstance(parsed_stdin, Reject):
            return parsed_stdin
        stdin = parsed_stdin

    raw_env = recipe.get("env", {}) or {}
    if not isinstance(raw_env, Mapping):
        return _reject("INVALID_RECIPE", field="env", reason="must be an object")
    env: list[tuple[str, str | None]] = []
    for key, value in raw_env.items():
        if not isinstance(key, str) or not key:
            return _reject("INVALID_RECIPE", field="env", reason="keys must be non-empty strings")
        if value is not None and not isinstance(value, str):
            return _reject("INVALID_RECIPE", field=f"env.{key}", reason="must be a string or null")
        env.append((key, value))

    raw_artifacts = recipe.get("artifacts", {}) or {}
    if not isinstance(raw_artifacts, Mapping):
        return _reject("INVALID_RECIPE", field="artifacts", reason="must be an object")
    artifacts: list[tuple[str, ArtifactPlan]] = []
    for artifact_id, raw_spec in raw_artifacts.items():
        if not isinstance(artifact_id, str) or not artifact_id:
            return _reject("INVALID_RECIPE", field="artifacts", reason="keys must be non-empty strings")
        if not isinstance(raw_spec, Mapping):
            return _reject("INVALID_RECIPE", field=f"artifacts.{artifact_id}", reason="must be an object")
        path = normalize_relative_path(raw_spec.get("path"), f"artifacts.{artifact_id}.path")
        if isinstance(path, Reject):
            return path
        max_bytes_raw = raw_spec.get("max_bytes")
        max_bytes: int | None = None
        if max_bytes_raw is not None:
            parsed_max = _positive_int(max_bytes_raw, 0, f"artifacts.{artifact_id}.max_bytes")
            if isinstance(parsed_max, Reject):
                return parsed_max
            max_bytes = parsed_max
        media_type = raw_spec.get("media_type", "application/octet-stream")
        if not isinstance(media_type, str) or not media_type:
            return _reject("INVALID_RECIPE", field=f"artifacts.{artifact_id}.media_type", reason="must be a string")
        artifacts.append((artifact_id, ArtifactPlan(path=path, max_bytes=max_bytes, media_type=media_type)))

    requires = _string_tuple(recipe.get("requires"), "requires")
    if isinstance(requires, Reject):
        return requires
    requires_paths = _string_tuple(recipe.get("requires_paths"), "requires_paths")
    if isinstance(requires_paths, Reject):
        return requires_paths

    return RecipePlan(
        argv=argv,
        timeout_ms=timeout_ms,
        max_output_bytes=max_output_bytes,
        max_capture_bytes=max_capture_bytes,
        expectations=expectations,
        capture_paths=tuple(capture_paths),
        artifacts=FrozenDict(artifacts),
        stdin=stdin,
        env=FrozenDict(env),
        files=FrozenDict(files),
        requires=requires,
        requires_paths=requires_paths,
    )


def evaluate_observation(plan: RecipePlan, observation: ProcessObservation) -> RecipeEvaluation:
    """Purely classify one captured process observation against the plan.

    PASS and FAIL hold whatever followed the part of the output that was kept. Otherwise the answer is ERROR.
    """

    expected = plan.expectations
    if observation.exit_code != expected.exit_code:
        return RecipeEvaluation("FAIL", f"exit_code {observation.exit_code} != {expected.exit_code}")

    undecided = ""
    for ok, reason in _checks(expected, observation):
        if ok is False:
            return RecipeEvaluation("FAIL", reason)
        if ok is None:
            undecided = undecided or reason
    if undecided:
        return RecipeEvaluation("ERROR", f"{undecided} undecided: output was cut after {plan.max_output_bytes} bytes (max_output_bytes)")
    return RecipeEvaluation("PASS", "pass")


def _checks(expected: Expectations, observation: ProcessObservation) -> Iterator[tuple[bool | None, str]]:
    """One check at a time, so nothing after the first failure runs, in particular no slow pattern.

    None means that the part that was cut off decides.
    """

    stdout = (observation.stdout_text, observation.stdout_cut)
    stderr = (observation.stderr_text, observation.stderr_cut)
    yield _contains(stdout, expected.stdout_contains, True, "stdout_contains")
    yield _contains(stderr, expected.stderr_contains, True, "stderr_contains")
    yield _contains(stdout, expected.stdout_not_contains, False, "stdout_not_contains")
    yield _contains(stderr, expected.stderr_not_contains, False, "stderr_not_contains")
    yield _regex(stdout, expected.stdout_regex, "stdout_regex")
    yield _regex(stderr, expected.stderr_regex, "stderr_regex")
    yield _paths(observation.existing_paths, expected.files_exist, True, "files_exist")
    yield _paths(observation.existing_paths, expected.files_not_exist, False, "files_not_exist")


def _contains(
    output: tuple[str, bool], needle: str | None, should_contain: bool, label: str
) -> tuple[bool | None, str]:
    if needle is None:
        return True, ""
    text, cut = output
    present = needle in text
    if cut and not present:
        return None, label
    ok = present if should_contain else not present
    return ok, "" if ok else f"{label} mismatch"


def _regex(output: tuple[str, bool], pattern: str | None, label: str) -> tuple[bool | None, str]:
    if pattern is None:
        return True, ""
    text, cut = output
    if cut:
        # "$", "\b" and lookahead can change their mind when more text follows, so even a match decides nothing.
        return None, label
    ok = re.search(pattern, text) is not None
    return ok, "" if ok else f"{label} mismatch"


def _paths(existing: frozenset[str], expected: tuple[str, ...], should_exist: bool, label: str) -> tuple[bool, str]:
    for path in expected:
        if (path in existing) != should_exist:
            return False, f"{label} mismatch: {path}"
    return True, ""
