"""Read a local snapshot, ask the Rust core, and format its proposal."""

from __future__ import annotations

import json
import shlex
import shutil
import subprocess
from collections import Counter
from typing import Any

from .core.recipe import plan_recipe
from .core.result import Reject
from .pad import PopperPad
from .refs import ValidationError, require
from .schemas import (
    SCHEMA_CONTEXT_V1,
    SCHEMA_EDGE_V1,
    SCHEMA_EVIDENCE_V1,
    SCHEMA_HYPOTHESIS_V1,
    SCHEMA_RECIPE_V1,
)


def _snapshot(pad: PopperPad) -> tuple[dict, dict]:
    require(pad.log.path.is_file(), "No log here. Check --pad or initialize a pad first.")
    head = pad.log.head()
    require(pad.doctor(strict=False).ok, "Pad integrity check failed. Run popperpad doctor.")
    request: dict[str, Any] = {
        "schema": "popperpad/next-request/v1",
        "head": head,
        "contexts": [],
        "hypotheses": {},
        "evidence": {},
        "edges": {},
        "recipes": {},
    }
    # Use the log, including repeated publications, even if a long-lived
    # client has cached an old index. Only send decision inputs to Rust.
    objects: dict[str, Any] = {}
    admitted = set()
    schemas = {}
    for record in pad.log.iter_records():
        if record.get("op") != "add_object":
            continue
        ref = record["obj_ref"]
        if record.get("authority_scope") != "import_quarantined":
            admitted.add(ref)
        schema = record["obj_schema"]
        if ref in schemas:
            require(schemas[ref] == schema, "Inconsistent object schema in log.")
            continue
        obj = pad.get_object(ref)
        require(obj["schema"] == schema, "Object schema does not match its log record.")
        schemas[ref] = schema
        if schema not in (
            SCHEMA_CONTEXT_V1,
            SCHEMA_HYPOTHESIS_V1,
            SCHEMA_RECIPE_V1,
            SCHEMA_EDGE_V1,
            SCHEMA_EVIDENCE_V1,
        ):
            continue
        objects[ref] = obj
        context = obj.get("context_ref")
        if schema == SCHEMA_CONTEXT_V1:
            request["contexts"].append(ref)
        elif schema == SCHEMA_HYPOTHESIS_V1:
            request["hypotheses"][ref] = {
                "context_ref": context,
                "check_recipe_refs": obj["check_recipe_refs"],
            }
        elif schema == SCHEMA_RECIPE_V1:
            plan = plan_recipe(obj)
            request["recipes"][ref] = {
                "verdict_on_pass": obj.get("verdict_on_pass", "support"),
                "timeout_ms": None if isinstance(plan, Reject) else plan.timeout_ms,
            }
        elif schema == SCHEMA_EVIDENCE_V1:
            request["evidence"][ref] = {
                "context_ref": context,
                "recipe_ref": obj["recipe_ref"],
                "subject_refs": obj.get("subject_refs", []),
                "status": obj["result"]["status"],
                "evidence_kind": obj["evidence_kind"],
            }
        elif schema == SCHEMA_EDGE_V1:
            request["edges"][ref] = {
                "context_ref": context,
                "to_ref": obj["to_ref"],
                "edge_type": obj["edge_type"],
                "evidence_refs": obj.get("evidence_refs", []),
            }
    request["quarantined"] = sorted(objects.keys() - admitted)
    return request, objects


def _plan(request: dict) -> dict:
    core = shutil.which("popperpad-next-core")
    require(core is not None, "Install the Rust planner with cargo install --path rust/popperpad-core")
    raw = json.dumps(request, separators=(",", ":")).encode()
    require(len(raw) <= 16 * 1024 * 1024, "Next-check projection exceeds 16 MiB.")
    result = subprocess.run([core], input=raw, capture_output=True, timeout=30, check=False)
    require(result.returncode == 0, result.stderr.decode(errors="replace").strip() or "Planner failed.")
    report = json.loads(result.stdout)
    require(
        report["schema"] == "popperpad/next-report/v1" and report["head"] == request["head"],
        "Unexpected Rust planner response. Check the installed version.",
    )
    return report


def next_checks(
    pad: PopperPad,
    *,
    limit: int = 1,
    budget_ms: int | None = None,
    context_ref: str | None = None,
    challenge: bool = False,
    inspect: bool = False,
) -> dict[str, Any]:
    request, objects = _snapshot(pad)
    request.update(limit=limit, budget_ms=budget_ms, context_ref=context_ref, challenge=challenge)
    report = _plan(request)
    report["schema"] = "popperpad/next/v1"
    selection = report.pop("selection")
    for claim in report["claims"]:
        claim["title"] = objects[claim["hypothesis_ref"]]["title"]
        for group in claim["groups"]:
            group["recipe_ids"] = [objects[r].get("recipe_id") or r[:19] for r in group["recipe_refs"]]
    suggestions = []
    for index, mode in selection.pop("picks"):
        claim = report["claims"][index]
        group = next(g for g in claim["groups"] if g["mode"] == mode)
        require(
            mode in ("prove", "refute") and group["disposition"] == "candidate", "Invalid planner selection."
        )
        argv = ["popperpad", mode, "--pad", str(pad.root), claim["hypothesis_ref"]]
        if claim["context_ref"] is not None:
            argv.extend(["--context", claim["context_ref"]])
        suggestion = {k: claim[k] for k in ("hypothesis_ref", "title", "context_ref", "state")}
        suggestion.update(
            argv=argv,
            mode=mode,
            timeout_ms=group["timeout_ms"],
            recipe_refs=group["recipe_refs"],
            recipe_ids=group["recipe_ids"],
        )
        if inspect:
            suggestion["recipes"] = {r: objects[r] for r in group["recipe_refs"]}
        suggestions.append(suggestion)
    require(pad.log.head() == report["head"], "Pad changed during inspection. Refresh the plan.")
    return {
        **report,
        **selection,
        "ok": True,
        "limit": limit,
        "budget_ms": budget_ms,
        "context_ref": context_ref,
        "challenge": challenge,
        "suggestions": suggestions,
    }


def preview(pad: PopperPad, **options: Any) -> dict[str, Any]:
    try:
        return next_checks(pad, **options)
    except ValidationError as exc:
        return {"ok": False, "error": str(exc)}
    except subprocess.TimeoutExpired:
        return {"ok": False, "error": "Rust planner timed out. Try a smaller command limit."}
    except (OSError, ValueError, TypeError, LookupError, AttributeError, RecursionError, StopIteration):
        return {"ok": False, "error": "Could not read this pad. Check --pad and run popperpad doctor."}


def _label(value: str) -> str:
    return "".join(c if c.isprintable() else " " for c in value).strip()[:180]


def describe(view: dict[str, Any], *, inspect_hint: str = "--inspect") -> str:
    if not view["ok"]:
        return "Planning paused. " + _label(view["error"])
    claims, selected = view["claims"], view["suggestions"]
    counts = Counter(c["state"] for c in claims)
    lines = [
        "Next checks · preview only",
        "  ·  ".join(f"{counts[s]} {s}" for s in ("unknown", "supported", "falsified", "disputed")),
    ]
    if view["context_ref"]:
        lines.append(f"Context · {view['context_ref']}")
    if view["outside_context"]:
        lines.append(f"{view['outside_context']} outside the requested context")
    if view["quarantined_count"]:
        lines.append(f"{view['quarantined_count']} quarantined objects excluded")
    if not claims:
        lines.append("No v1 hypotheses in scope. Check the context or add a hypothesis.")
    for c in claims:
        if c["state"] == "disputed":
            lines.append(f"Review dispute · {_label(c['title'])} · {c['hypothesis_ref']}")
    if selected:
        lines.append(f"{len(selected)} proposed · {view['timeout_ms']} ms combined timeout")
        if view["tied_plans"] != "1":
            lines.append(f"{view['tied_plans']} equally ranked plans · showing the first by reference")
        if "recipes" not in selected[0]:
            lines.append(f"Review the recipes with {inspect_hint} before running a command.")
        for s in selected:
            names = ", ".join(_label(name) for name in s["recipe_ids"])
            lines.extend(
                [
                    "",
                    f"{s['mode'].upper()} · {_label(s['title'])} ({s['state']})",
                    f"  {s['timeout_ms']} ms · {names}",
                ]
            )
            if all(arg.isprintable() for arg in s["argv"]):
                lines.append("  " + shlex.join(s["argv"]))
            else:
                lines.append("  Pad path contains control characters. Use --json to inspect the arguments.")
            for ref, recipe in s.get("recipes", {}).items():
                lines.extend([ref, json.dumps(recipe, indent=2, sort_keys=True)])
    elif claims:
        lines.append("No new checks fit this request.")
    if upgrade := view["next_budget"]:
        lines.extend(
            [
                "",
                (
                    f"Next budget · --budget-ms {upgrade['budget_ms']} · "
                    f"hypotheses {upgrade['commands']} · refutations {upgrade['refutations']}"
                ),
            ]
        )
    held = []
    for c in claims:
        title = _label(c["title"])
        if all(g["disposition"] == "absent" for g in c["groups"]):
            held.append(f"Add a support or refute recipe to a new revision · {title}")
        for group in c["groups"]:
            if group["disposition"] == "inspect":
                statuses = ", ".join(sorted({_label(p["status"]) for p in group["previous"]}))
                held.append(f"Inspect previous {group['mode']} ({statuses}) · {title}")
            elif group["disposition"] == "invalid":
                held.append(f"Review invalid or quarantined {group['mode']} recipe · {title}")
    if held:
        lines.extend(["", "On hold", *held[: view["limit"]]])
        if len(held) > view["limit"]:
            lines.append(f"{len(held) - view['limit']} more on hold · use --json for all reasons and refs.")
    if counts["supported"] and not view["challenge"]:
        lines.append("Use --challenge to consider untried refutations of supported hypotheses.")
    return "\n".join(lines)
