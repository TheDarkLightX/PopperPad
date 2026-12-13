from __future__ import annotations

import asyncio
import json
import shutil

import pytest
from textual.widgets import Static

from popperpad.advice import describe, next_checks, preview
from popperpad.cli import main
from popperpad.pad import PopperPad
from popperpad.schemas import (
    SCHEMA_CONTEXT_V1,
    SCHEMA_EVIDENCE_V1,
    SCHEMA_HYPOTHESIS_V1,
    SCHEMA_RECIPE_V1,
)
from popperpad.tui import NextScreen, PopperPadTUI


@pytest.fixture
def pad(tmp_path):
    if not shutil.which("popperpad-next-core"):
        pytest.skip("build popperpad-next-core and add it to PATH for integration tests")
    pad = PopperPad(root=tmp_path / "local pad")
    pad.init()
    return pad


def recipe(pad, name, verdict="support", **extra):
    return pad.put_object(
        {
            "schema": SCHEMA_RECIPE_V1,
            "recipe_id": name,
            "verdict_on_pass": verdict,
            "argv": ["${PYTHON}", "-c", "print(42)"],
            **extra,
        }
    ).obj_ref


def hypothesis(pad, title, refs, **extra):
    return pad.put_object(
        {
            "schema": SCHEMA_HYPOTHESIS_V1,
            "hypothesis_id": "id",
            "title": title,
            "statement": {"lang": "text", "body": "P"},
            "check_recipe_refs": refs,
            **extra,
        }
    ).obj_ref


def snapshot(pad):
    return {f: (f.stat().st_mtime_ns, f.read_bytes()) for f in pad.root.rglob("*") if f.is_file()}


def test_command_prices_are_exact_and_preview_is_read_only(pad, capsys, monkeypatch):
    a = recipe(pad, "first", timeout_ms=2500)
    b = recipe(pad, "", timeout_ms=1000)
    c = recipe(pad, "neutral", "neutral")
    r = recipe(pad, "challenger", "refute", timeout_ms=4500)
    h = hypothesis(pad, "Paired checks", [a, c, a, r, b])
    before = snapshot(pad)
    with monkeypatch.context() as m:
        m.setattr("popperpad.engine.run_recipe", lambda **kw: pytest.fail("executor called"))
        assert main(["next", "--pad", str(pad.root), "--budget-ms", "3500", "--json"]) == 0
        view = json.loads(capsys.readouterr().out)
        assert view["head"] == pad.log.head()
        assert view["timeout_ms"] == 3500
        (check,) = view["suggestions"]
        assert "recipes" not in check
        details = next_checks(pad, budget_ms=3500, inspect=True)["suggestions"][0]
        assert details["recipes"] == {ref: pad.get_object(ref) for ref in (a, b)}
        assert check["recipe_refs"] == [a, b]
        assert check["argv"] == ["popperpad", "prove", "--pad", str(pad.root), h]
        assert not next_checks(pad, budget_ms=3499)["suggestions"]
        assert not next_checks(pad, budget_ms=0)["suggestions"]
        assert next_checks(pad)["suggestions"][0]["mode"] == "refute"
        assert snapshot(pad) == before

    # User explicitly runs the previewed command in this fixture. The engine
    # supplies the observed group independently of the projection.
    assert main(check["argv"][1:]) == 0
    evidence = json.loads(capsys.readouterr().out)["evidence_refs"]
    assert [pad.get_object(e)["recipe_ref"] for e in evidence] == [a, b]
    assert not next_checks(pad)["suggestions"]
    assert pad.status(h, context_ref=None).state == "supported"
    (challenge,) = next_checks(pad, challenge=True)["suggestions"]
    assert challenge["recipe_refs"] == [r]
    assert main(challenge["argv"][1:]) == 0
    disputed = next_checks(pad, challenge=True)
    assert not disputed["suggestions"]
    assert "Review dispute" in describe(disputed)
    assert disputed["claims"][0]["supports"] and disputed["claims"][0]["refutes"]


@pytest.mark.parametrize("kind", ["fail", "skip"])
def test_failed_or_skipped_check_suppresses_only_its_own_group(pad, kind):
    options = (
        {"requires": ["popperpad-absent-tool-843771"]} if kind == "skip" else {"expect": {"exit_code": 1}}
    )
    r = recipe(pad, "try", "refute", **options)
    p = recipe(pad, "support")
    h = hypothesis(pad, "H", [p, r])
    assert next_checks(pad)["suggestions"][0]["mode"] == "refute"
    result = pad.run_hypothesis(h, context_ref=None, mode="refute")
    view = next_checks(pad)
    assert view["claims"][0]["state"] == "unknown"
    group = view["claims"][0]["groups"][0]
    assert group["disposition"] == "inspect"
    assert group["previous"] == [{"status": kind, "ref": result.evidence_refs[0]}]
    assert view["suggestions"][0]["recipe_refs"] == [p]
    assert kind in describe(view)


def test_partial_observations_do_not_settle_or_trigger_repeat(pad):
    r, s = recipe(pad, "one"), recipe(pad, "two")
    h = hypothesis(pad, "Two", [r, s])
    pad.put_object(
        {
            "schema": SCHEMA_EVIDENCE_V1,
            "evidence_kind": "check",
            "recipe_ref": r,
            "subject_refs": [h],
            "result": {"status": "pass"},
        }
    )
    view = next_checks(pad)
    assert view["claims"][0]["state"] == "unknown"
    assert not view["suggestions"]
    assert "Inspect previous" in describe(view)


def test_context_scoping_and_refresh_after_a_separate_writer(pad):
    contexts = [
        pad.put_object({"schema": SCHEMA_CONTEXT_V1, "context_key": c}).obj_ref for c in ("test", "lab")
    ]
    a, b = contexts
    p = recipe(pad, "ok")
    h = hypothesis(pad, "Unscoped", [p])
    bound = hypothesis(pad, "Bound", [p], context_ref=a)
    assert pad.status(h, context_ref=a).state == "unknown"  # populate the old index
    writer = PopperPad(root=pad.root)
    writer.run_hypothesis(h, context_ref=a, mode="prove")
    default = next_checks(pad, limit=2)
    assert {s["hypothesis_ref"]: s["context_ref"] for s in default["suggestions"]} == {h: None, bound: a}
    (check,) = next_checks(pad, context_ref=a)["suggestions"]
    assert check["argv"][-3:] == [bound, "--context", a]
    elsewhere = next_checks(pad, context_ref=b)
    assert elsewhere["outside_context"] == 1
    assert elsewhere["suggestions"][0]["argv"][-3:] == [h, "--context", b]
    assert not preview(pad, context_ref=h)["ok"]


def test_neutral_only_and_duplicate_log_events(pad):
    neutral = recipe(pad, "record", "neutral")
    h = hypothesis(pad, "No signal", [neutral])
    assert hypothesis(pad, "No signal", [neutral]) == h
    view = next_checks(pad)
    assert len(view["claims"]) == 1
    assert not view["suggestions"]
    assert "support or refute" in describe(view)


def test_no_creation_or_execution_on_missing_damaged_or_changing_pad(pad, monkeypatch, capsys):
    missing = pad.root / "other"
    assert main(["--pad", str(missing), "next", "--json"]) == 1
    assert not missing.exists()
    assert json.loads(capsys.readouterr().out)["ok"] is False
    assert "No v1 hypotheses" in describe(next_checks(pad))
    r = recipe(pad, "r")
    hypothesis(pad, "H", [r])
    heads = iter([pad.log.head(), "changed"])
    with monkeypatch.context() as m:
        m.setattr(pad.log, "head", lambda: next(heads))
        assert "Refresh" in preview(pad)["error"]
    pad.cas._path_for_ref(r).write_bytes(b"broken fixture")
    assert "doctor" in preview(pad)["error"]
    pad.log.path.write_text("{")
    assert main(["next", "--pad", str(pad.root)]) == 1
    assert "paused" in capsys.readouterr().out


def test_terminal_preview_and_escape(pad):
    hypothesis(pad, "[red]Example[/red]", [recipe(pad, "ok")])
    app = PopperPadTUI(pad.root)

    async def interact():
        async with app.run_test(size=(100, 32)) as pilot:
            before = snapshot(pad)
            await pilot.press("n")
            assert isinstance(app.screen, NextScreen)
            assert app.screen.query_one("#next-checks", Static)
            assert "PROVE · [red]Example[/red]" in str(app.screen.query_one("#next-checks", Static).render())
            await pilot.press("i")
            assert "print(42)" in str(app.screen.query_one("#next-checks", Static).render())
            await pilot.press("i", "r")
            assert "print(42)" not in str(app.screen.query_one("#next-checks", Static).render())
            await pilot.press("escape")
            assert not isinstance(app.screen, NextScreen)
            assert snapshot(pad) == before

    asyncio.run(interact())


def test_quarantine_and_later_local_publication(pad):
    r = recipe(pad, "one")
    h = hypothesis(pad, "Local claim", [r])
    observation = {
        "schema": SCHEMA_EVIDENCE_V1,
        "evidence_kind": "check",
        "recipe_ref": r,
        "subject_refs": [h],
        "result": {"status": "pass"},
    }
    evidence = pad.commit_values(objects=(observation,), policy_version="popperpad-import-policy/v1")
    e = evidence.object_refs[0]
    edge = {
        "schema": "popperpad/edge/v1",
        "from_ref": e,
        "to_ref": h,
        "edge_type": "supports",
        "evidence_refs": [e],
    }
    pad.commit_values(objects=(edge,), policy_version="popperpad-import-policy/v1")
    view = next_checks(pad)
    assert view["quarantined_count"] == 2
    assert view["claims"][0]["state"] == "unknown"
    assert view["suggestions"][0]["recipe_refs"] == [r]
    pad.put_object(observation)
    assert next_checks(pad)["claims"][0]["state"] == "unknown"
    assert not next_checks(pad)["suggestions"]
    pad.put_object(edge)
    local = next_checks(pad)
    assert local["quarantined_count"] == 0
    assert local["claims"][0]["state"] == "supported"


def test_budget_threshold_and_invalid_group(pad):
    small = recipe(pad, "small", timeout_ms=1)
    big = recipe(pad, "big", "refute", timeout_ms=3)
    bad = recipe(pad, "bad", "refute", capture_paths=["../invalid"])
    hypothesis(pad, "One", [small, bad])
    hypothesis(pad, "Two", [small, big])
    view = next_checks(pad, limit=2, budget_ms=3)
    assert view["next_budget"] == {"budget_ms": 4, "commands": 2, "refutations": 1}
    assert "--budget-ms 4" in describe(view)
    assert [s["mode"] for s in view["suggestions"]] == ["prove", "prove"]
    assert "invalid" in describe(view)
    assert next_checks(pad, limit=2, budget_ms=4)["next_budget"] is None
    assert not preview(pad, limit=33)["ok"]
    assert next_checks(pad, budget_ms=2**80)["timeout_ms"] == 3


def test_missing_planner_gives_install_command_without_writing(tmp_path, monkeypatch, capsys):
    pad = PopperPad(root=tmp_path)
    pad.init()
    before = snapshot(pad)
    monkeypatch.setattr("popperpad.advice.shutil.which", lambda _: None)
    assert main(["next", "--pad", str(tmp_path)]) == 1
    assert "cargo install" in capsys.readouterr().out
    assert snapshot(pad) == before


def test_zenofcis_check_vectors_agree_with_the_python_reference():
    from itertools import product
    from pathlib import Path

    from popperpad.core.check import CheckSummary, RunIntent, decide_check_summary

    policy = Path(__file__).resolve().parents[1] / "rust/popperpad-core/policy/check"
    cases = json.loads((policy / "vectors.json").read_text())["cases"]
    assert len(cases) == 16
    assert {tuple(c["input"]) for c in cases} == set(product(range(2), repeat=4))
    for case in cases:
        prove, *flags = case["input"]
        categories = ("pass", "fail", "inconclusive")
        observations = tuple(name for name, present in zip(categories, flags) if present)
        intent = RunIntent.PROVE if prove else RunIntent.REFUTE
        expected = decide_check_summary(CheckSummary(intent, observations))
        assert ["INCONCLUSIVE", "PASS", "FAIL"][case["output"][0]] == expected.value


@pytest.mark.parametrize("name", ["check", "next"])
def test_zenofcis_artifact_bytes_match_the_checked_in_manifest(name):
    import hashlib
    from pathlib import Path

    policy = Path(__file__).resolve().parents[1] / "rust/popperpad-core/policy" / name
    problem = json.loads(policy.with_suffix(".json").read_bytes())
    assert problem == json.loads((policy / "problem.json").read_bytes())
    manifest = json.loads((policy / "manifest.json").read_bytes())
    assert {f["path"] for f in manifest["files"]} == {
        "problem.json",
        "program.zcve",
        "transition.rs",
        "vectors.json",
    }
    for artifact in manifest["files"]:
        data = (policy / artifact["path"]).read_bytes()
        assert len(data) == artifact["bytes"]
        assert hashlib.sha256(data).hexdigest() == artifact["sha256"]


def test_six_claim_replay_against_unpruned_oracle(pad):
    """Replay the 256 synthetic cases held out during policy selection."""
    from itertools import product
    from random import Random

    from popperpad.advice import _plan, _snapshot

    recipes = {
        (d, cost): recipe(pad, f"{sign}-{cost}", sign, timeout_ms=cost)
        for d, sign in enumerate(("refute", "support"))
        for cost in range(1, 9)
    }
    neutral = recipe(pad, "neutral", "neutral")
    for i in range(6):
        hypothesis(pad, f"Claim {i}", [neutral])
    request, _ = _snapshot(pad)
    request.update(limit=3, context_ref=None, challenge=False)
    ids = sorted(request["hypotheses"])
    rng = Random(20261213)
    ties = 0
    for _ in range(256):
        rows = [(rng.randrange(9), rng.randrange(9)) for _ in ids]
        cap = request["budget_ms"] = rng.randrange(25)
        for ref, row in zip(ids, rows):
            # Modify only the synthetic projection, never the original objects.
            request["hypotheses"][ref]["check_recipe_refs"] = [
                recipes[d, cost] for d, cost in enumerate(row) if cost
            ] or [neutral]
        feasible = []
        for word in product(range(3), repeat=len(ids)):
            costs = [row[d] for d, row in zip(word, rows) if d != 2]
            if len(costs) <= 3 and 0 not in costs and sum(costs) <= cap:
                feasible.append((len(costs), word.count(0), -sum(costs), word))
        best = max(feasible)[:3]
        winners = [item[3] for item in feasible if item[:3] == best]
        ties += len(winners) > 1
        report = _plan(request)
        assert [c["hypothesis_ref"] for c in report["claims"]] == ids
        selected = report["selection"]
        assert selected["timeout_ms"] == -best[2]
        assert selected["tied_plans"] == str(len(winners))
        assert selected["picks"] == [
            [i, ("refute", "prove")[d]] for i, d in enumerate(min(winners)) if d != 2
        ]
    assert ties == 76
