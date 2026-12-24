"""The pure planners answer hostile input with a Reject instead of raising."""
import sys

import pytest

from popperpad.core.commit import CommitBundle, plan_commit, plan_prevalidated_commit
from popperpad.core.recipe import plan_recipe
from popperpad.core.result import Reject

LONE_SURROGATE = "\ud800"


def _nested(depth):
    value = 0
    for _ in range(depth):
        value = [value]
    return value


def _plan(**fields):
    return plan_commit(**{"expected_head": "", "created_at": "2026-01-01T00:00:00Z", **fields})


@pytest.mark.parametrize("value", [LONE_SURROGATE, {LONE_SURROGATE: 1}, _nested(3000)], ids=["string", "key", "deep"])
@pytest.mark.parametrize("place", ["object", "effect"])
def test_values_that_cannot_be_encoded_are_rejected(value, place):
    body = {"schema": "s", "x": value}
    planned = _plan(objects=(body,)) if place == "object" else _plan(outbox=(("notify", body),))
    assert isinstance(planned, Reject)
    assert planned.code == "INVALID_OBJECT"
    assert planned.details["reason"]


@pytest.mark.skipif(not hasattr(sys, "set_int_max_str_digits"), reason="this Python has no digit limit")
def test_an_integer_too_long_to_write_out_is_rejected():
    planned = _plan(objects=({"schema": "s", "x": 10**5000},))
    assert isinstance(planned, Reject) and planned.code == "INVALID_OBJECT"


@pytest.mark.parametrize("fields, code", [
    ({"created_at": LONE_SURROGATE}, "INVALID_CREATED_AT"),
    ({"blobs": ((b"x", LONE_SURROGATE),)}, "INVALID_MEDIA_TYPE"),
    ({"outbox": ((LONE_SURROGATE, {}),)}, "INVALID_EFFECT"),
    ({"policy_version": LONE_SURROGATE}, "INVALID_POLICY_VERSION"),
    ({"policy_version": ""}, "INVALID_POLICY_VERSION"),
    ({"core_version": LONE_SURROGATE}, "INVALID_CORE_VERSION"),
    ({"core_version": ""}, "INVALID_CORE_VERSION"),
    ({"expected_head": None}, "INVALID_PRE_STATE_ROOT"),
    ({"evidence_root": 7}, "INVALID_EVIDENCE_ROOT"),
])
def test_commit_fields_that_are_not_text_are_rejected(fields, code):
    planned = _plan(**fields)
    assert isinstance(planned, Reject)
    assert planned.code == code


def test_a_prevalidated_schema_that_cannot_be_encoded_is_rejected():
    planned = plan_prevalidated_commit(expected_head="", created_at="t", objects=((b"{}", LONE_SURROGATE),))
    assert isinstance(planned, Reject) and planned.code == "INVALID_OBJECT_SCHEMA"


def test_ordinary_non_ascii_text_is_still_planned():
    planned = _plan(objects=({"schema": "s", "x": "≅ 😀"},), blobs=((b"x", "text/é"),))
    assert isinstance(planned, CommitBundle)


@pytest.mark.parametrize("pattern", ["a{99999999999999999999}", "(" * 5000 + ")" * 5000], ids=["repeat", "deep"])
@pytest.mark.parametrize("field", ["stdout_regex", "stderr_regex"])
def test_patterns_the_regex_engine_cannot_build_are_rejected(field, pattern):
    planned = plan_recipe({"argv": ["tool"], "expect": {field: pattern}})
    assert isinstance(planned, Reject)
    assert planned.code == "INVALID_RECIPE"
    assert planned.details["field"] == f"expect.{field}"
    assert planned.details["reason"].startswith("invalid regex: ")


@pytest.mark.parametrize("recipe", [None, [], "argv"])
def test_a_recipe_that_is_not_an_object_is_rejected(recipe):
    planned = plan_recipe(recipe)
    assert isinstance(planned, Reject) and planned.details["field"] == "recipe"
