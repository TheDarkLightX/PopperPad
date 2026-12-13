from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Callable, Mapping
from pathlib import Path
from typing import Any

from .advice import describe, preview
from .core.codec import canonical_json_bytes, sha256_bytes
from .core.result import Reject
from .discovery.kurate import (
    DISCOVERY_AUTHORITY,
    KURATE_PROVIDER,
    KurateAdapterError,
    build_batch_object,
    build_failure_object,
    fetch_kurate_candidates,
)
from .discovery.literature import (
    MAX_EXPORT_BYTES,
    LiteratureAdapterError,
    normalize_literature_export,
)
from .discovery.literature import (
    build_batch_object as build_literature_batch_object,
)
from .discovery.literature import (
    build_failure_object as build_literature_failure_object,
)
from .gamification import aggregate_score_events
from .pad import PopperPad
from .schemas import SCHEMA_GAMIFICATION_SCORE_EVENT_V1
from .tui import print_dashboard, run_tui
from .validate import validate_object


def _read_json(path: str) -> Any:
    if path == "-":
        return json.loads(sys.stdin.read())
    return json.loads(Path(path).read_text(encoding="utf-8"))


def _read_bytes(path: str) -> bytes:
    if path == "-":
        return sys.stdin.buffer.read()
    return Path(path).read_bytes()


def _write_bytes(path: str, data: bytes) -> None:
    if path == "-":
        sys.stdout.buffer.write(data)
        return
    Path(path).write_bytes(data)


def _print(obj: Any) -> None:
    sys.stdout.write(json.dumps(obj, sort_keys=True, indent=2) + "\n")


class Command:
    """A CLI subcommand: its argument wiring and its handler."""

    def __init__(self, name: str, help_: str, configure: Callable[[argparse.ArgumentParser], None], run: Callable[[PopperPad, argparse.Namespace], int]):
        self.name = name
        self.help = help_
        self.configure = configure
        self.run = run


def _cmd_init(pad: PopperPad, ns: argparse.Namespace) -> int:
    _print({"ok": True, "pad": str(Path(ns.pad).resolve())})
    return 0


def _cmd_add(pad: PopperPad, ns: argparse.Namespace) -> int:
    obj = _read_json(str(ns.json))
    validate_object(obj)
    rep = pad.put_object(obj)
    _print({"ok": True, "obj_ref": rep.obj_ref, "record_hash": rep.record_hash})
    return 0


def _cmd_blob_put(pad: PopperPad, ns: argparse.Namespace) -> int:
    data = _read_bytes(str(ns.path))
    rep = pad.put_blob(data, media_type=str(ns.media_type))
    _print({
        "ok": True,
        "blob_ref": rep.obj_ref,
        "record_hash": rep.record_hash,
        "bytes": len(data),
        "media_type": str(ns.media_type),
    })
    return 0


def _cmd_blob_get(pad: PopperPad, ns: argparse.Namespace) -> int:
    data = pad.get_blob(str(ns.blob_ref))
    _write_bytes(str(ns.out), data)
    if str(ns.out) != "-":
        _print({"ok": True, "blob_ref": str(ns.blob_ref), "bytes": len(data), "out": str(Path(ns.out).resolve())})
    return 0


def _cmd_prove(pad: PopperPad, ns: argparse.Namespace) -> int:
    rep = pad.run_hypothesis(str(ns.hypothesis_ref), context_ref=ns.context, mode="prove")
    _print({"ok": rep.ok, "verdict": rep.verdict, "evidence_refs": rep.evidence_refs, "edge_refs": rep.edge_refs})
    return 0 if rep.ok else 1


def _cmd_refute(pad: PopperPad, ns: argparse.Namespace) -> int:
    rep = pad.run_hypothesis(str(ns.hypothesis_ref), context_ref=ns.context, mode="refute")
    _print({"ok": rep.ok, "verdict": rep.verdict, "evidence_refs": rep.evidence_refs, "edge_refs": rep.edge_refs})
    return 0 if rep.ok else 1


def _cmd_next(pad: PopperPad, ns: argparse.Namespace) -> int:
    view = preview(
        pad, limit=ns.limit, budget_ms=ns.budget_ms,
        context_ref=ns.context, challenge=ns.challenge, inspect=ns.inspect,
    )
    if ns.json:
        _print(view)
    else:
        print(describe(view))
    return 0 if view["ok"] else 1


def _cmd_status(pad: PopperPad, ns: argparse.Namespace) -> int:
    rep = pad.status(str(ns.hypothesis_ref), context_ref=ns.context)
    _print({"ok": True, "state": rep.state, "supports": rep.supports, "refutes": rep.refutes})
    return 0


def _cmd_provenance(pad: PopperPad, ns: argparse.Namespace) -> int:
    rep = pad.provenance(str(ns.hypothesis_ref), context_ref=ns.context)

    def side(value: Any) -> dict[str, Any]:
        return {
            "derivations": [
                {"edge_ref": d.edge_ref, "evidence_ref": d.evidence_ref, "recipe_ref": d.recipe_ref,
                 "source_ref": d.source_ref}
                for d in value.derivations
            ],
            "cuts": {c.kind: {"size": c.size, "items": list(c.items), "single_point_of_failure": c.size == 1}
                     for c in value.cuts},
        }

    _print({
        "ok": True,
        "state": rep.state,
        "supports": side(rep.supports),
        "refutes": side(rep.refutes),
        "smallest_change": rep.smallest_change,
        "changes": [{"side": c.side, "remove": c.kind, "items": list(c.items), "to_state": c.to_state}
                    for c in rep.changes],
    })
    return 0


def _cmd_plan_checks(pad: PopperPad, ns: argparse.Namespace) -> int:
    costs: dict[str, int] = {}
    for item in ns.cost or ():
        ref, sep, amount = str(item).partition("=")
        if not sep or not amount.isdigit():
            raise SystemExit("--cost expects RECIPE_REF=INTEGER")
        costs[ref] = int(amount)
    pending, plan = pad.plan_checks([str(h) for h in ns.hypothesis_refs], context_ref=ns.context,
                                    pending_cost=int(ns.pending_cost), regret_budget=int(ns.regret_budget),
                                    costs=costs)
    if plan is None:
        _print({"ok": True, "pending": [], "run_now": [], "note": "no hypothesis is pending"})
        return 0
    if isinstance(plan, Reject):
        _print({"ok": False, "pending": list(pending), "reject": plan.code})
        return 1

    def listed(checks: Any) -> list[dict[str, Any]]:
        return [{"hypothesis_ref": c.hypothesis_ref, "recipe_ref": c.recipe_ref,
                 "verdict_on_pass": c.verdict_on_pass, "cost": c.cost} for c in checks]

    _print({
        "ok": True,
        "pending": list(pending),
        "worlds": plan.worlds,
        "first_check": None if plan.first_check is None else listed((plan.first_check,))[0],
        "first_check_regret": plan.first_check_regret,
        "run_now": listed(plan.run_now),
        "tied_prefixes": plan.tied_prefixes,
        "one_plan_optimal_in_every_world": plan.one_plan_optimal_in_every_world,
        "common_plan": None if plan.common_plan is None else listed(plan.common_plan),
        "within_budget": {"regret_budget": int(ns.regret_budget), "checks": listed(plan.within_budget),
                          "regret_per_world": list(plan.within_budget_regret)},
    })
    return 0


def _cmd_doctor(pad: PopperPad, ns: argparse.Namespace) -> int:
    rep = pad.doctor(strict=False)
    _print({"ok": rep.ok, "result": rep.__dict__})
    return 0 if rep.ok or bool(ns.no_strict) else 1


def _cmd_checkpoint(pad: PopperPad, ns: argparse.Namespace) -> int:
    rep = pad.checkpoint()
    _print({"ok": True, "checkpoint_ref": rep.obj_ref, "record_hash": rep.record_hash})
    return 0


def _cmd_query(pad: PopperPad, ns: argparse.Namespace) -> int:
    schema = str(ns.schema).strip()
    limit = int(ns.limit)
    out: list[dict[str, Any]] = []
    for rec in pad.log.iter_records():
        if rec.get("op") != "add_object":
            continue
        if schema and rec.get("obj_schema") != schema:
            continue
        ref = rec.get("obj_ref")
        if not isinstance(ref, str):
            continue
        out.append(_query_item(pad, ref, rec))
        if limit and len(out) >= limit:
            break
    _print({"ok": True, "objects": out})
    return 0


def _query_item(pad: PopperPad, ref: str, rec: Mapping[str, Any]) -> dict[str, Any]:
    item: dict[str, Any] = {"ref": ref, "schema": rec.get("obj_schema", "")}
    try:
        obj = pad.get_object(ref)
    except Exception:
        return item
    if isinstance(obj, dict):
        for key in ("title", "hypothesis_id", "domain_id", "context_key", "recipe_id", "edge_type"):
            if key in obj:
                item[key] = obj.get(key)
    return item


def _cmd_transfer_paths(pad: PopperPad, ns: argparse.Namespace) -> int:
    paths = pad.transfer_paths(
        from_ref=str(ns.from_ref),
        to_ref=str(ns.to_ref),
        max_depth=int(ns.max_depth),
        require_validated=bool(ns.require_validated),
    )
    _print({"ok": True, "paths": paths})
    return 0


def _cmd_gamification_leaderboard(pad: PopperPad, ns: argparse.Namespace) -> int:
    events = [obj for _ref, obj in pad._iter_objects_by_schema(SCHEMA_GAMIFICATION_SCORE_EVENT_V1)]
    event_kinds = set(ns.event_kind) if ns.event_kind else None
    rows = aggregate_score_events(
        events,
        point_kind=ns.point_kind,
        domain_ref=ns.domain,
        event_kinds=event_kinds,
        strict=False,
    )
    limit = int(ns.limit)
    if limit > 0:
        rows = rows[:limit]
    _print({"ok": True, "leaderboard": rows})
    return 0


def _cmd_kurate_discover(pad: PopperPad, ns: argparse.Namespace) -> int:
    request = {
        "search": str(ns.search),
        "categories": list(ns.category or ()),
        "date_range": str(ns.date_range),
        "sort_key": str(ns.sort_key),
        "sort_dir": str(ns.sort_dir),
        "limit": int(ns.limit),
        "offset": int(ns.offset),
    }
    try:
        batch = fetch_kurate_candidates(
            search=request["search"],
            categories=request["categories"],
            date_range=request["date_range"],
            sort_key=request["sort_key"],
            sort_dir=request["sort_dir"],
            limit=request["limit"],
            offset=request["offset"],
            timeout_seconds=int(ns.timeout_seconds),
        )
    except KurateAdapterError as exc:
        failure = build_failure_object(request=request, code=exc.code, detail=exc.detail)
        committed = pad.commit_values(
            objects=(failure,),
            policy_version="popperpad-discovery-import-policy/v1",
        )
        _print(
            {
                "ok": False,
                "provider": KURATE_PROVIDER,
                "authority": DISCOVERY_AUTHORITY,
                "status": "UNKNOWN",
                "failure_ref": committed.object_refs[0],
                "commit_root": committed.commit_root,
                "error": {"code": exc.code, "detail": exc.detail},
            }
        )
        return 2

    candidate_refs = tuple(
        sha256_bytes(canonical_json_bytes(candidate)) for candidate in batch.candidates
    )
    batch_object = build_batch_object(batch, candidate_refs=candidate_refs)
    committed = pad.commit_values(
        objects=tuple(batch.candidates) + (batch_object,),
        blobs=((batch.raw_response, "application/json"),),
        policy_version="popperpad-discovery-import-policy/v1",
    )
    if committed.object_refs[:-1] != candidate_refs:
        raise RuntimeError("committed discovery candidate refs differ from the validated plan")
    if committed.blob_refs != (batch.raw_response_ref,):
        raise RuntimeError("committed Kurate response ref differs from the validated snapshot")
    _print(
        {
            "ok": True,
            "provider": KURATE_PROVIDER,
            "authority": DISCOVERY_AUTHORITY,
            "candidate_refs": list(candidate_refs),
            "batch_ref": committed.object_refs[-1],
            "raw_response_ref": committed.blob_refs[0],
            "commit_root": committed.commit_root,
        }
    )
    return 0


def _cmd_literature_import(pad: PopperPad, ns: argparse.Namespace) -> int:
    source = str(ns.input)
    source_name = "stdin.json" if source == "-" else Path(source).name
    try:
        if source == "-":
            raw = sys.stdin.buffer.read(MAX_EXPORT_BYTES + 1)
        else:
            source_path = Path(source)
            try:
                if source_path.stat().st_size > MAX_EXPORT_BYTES:
                    raise LiteratureAdapterError("EXPORT_TOO_LARGE", "export exceeds 32 MiB")
                raw = source_path.read_bytes()
            except OSError as exc:
                raise LiteratureAdapterError(
                    "READ_FAILED",
                    f"{type(exc).__name__}: unable to read input export",
                ) from exc
        batch = normalize_literature_export(
            raw,
            provider=str(ns.provider),
            source_path=source_name,
        )
    except LiteratureAdapterError as exc:
        failure = build_literature_failure_object(
            provider=str(ns.provider),
            source_name=source_name,
            code=exc.code,
            detail=exc.detail,
        )
        committed = pad.commit_values(
            objects=(failure,),
            policy_version="popperpad-literature-import-policy/v1",
        )
        _print(
            {
                "ok": False,
                "provider": str(ns.provider),
                "authority": "triage_only",
                "status": "UNKNOWN",
                "failure_ref": committed.object_refs[0],
                "commit_root": committed.commit_root,
                "error": {"code": exc.code, "detail": exc.detail},
            }
        )
        return 2

    candidate_refs = tuple(
        sha256_bytes(canonical_json_bytes(candidate)) for candidate in batch.candidates
    )
    relation_refs = tuple(
        sha256_bytes(canonical_json_bytes(relation)) for relation in batch.relations
    )
    batch_object = build_literature_batch_object(
        batch,
        candidate_refs=candidate_refs,
        relation_refs=relation_refs,
    )
    committed = pad.commit_values(
        objects=tuple(batch.candidates) + tuple(batch.relations) + (batch_object,),
        blobs=((batch.raw_export, "application/json"),),
        policy_version="popperpad-literature-import-policy/v1",
    )
    candidate_end = len(candidate_refs)
    relation_end = candidate_end + len(relation_refs)
    if committed.object_refs[:candidate_end] != candidate_refs:
        raise RuntimeError("committed literature candidate refs differ from the validated plan")
    if committed.object_refs[candidate_end:relation_end] != relation_refs:
        raise RuntimeError("committed literature relation refs differ from the validated plan")
    if committed.blob_refs != (batch.raw_export_ref,):
        raise RuntimeError("committed literature export ref differs from the validated snapshot")
    _print(
        {
            "ok": True,
            "provider": batch.provider,
            "authority": "triage_only",
            "candidate_refs": list(candidate_refs),
            "relation_refs": list(relation_refs),
            "batch_ref": committed.object_refs[-1],
            "raw_export_ref": committed.blob_refs[0],
            "warnings": list(batch.warnings),
            "commit_root": committed.commit_root,
        }
    )
    return 0


def _configure_init(p: argparse.ArgumentParser) -> None:
    pass


def _configure_add(p: argparse.ArgumentParser) -> None:
    p.add_argument("--json", required=True, help="Path to object JSON (or '-' for stdin)")


def _configure_blob_put(p: argparse.ArgumentParser) -> None:
    p.add_argument("--path", required=True, help="Path to bytes (or '-' for stdin)")
    p.add_argument("--media-type", default="application/octet-stream")


def _configure_blob_get(p: argparse.ArgumentParser) -> None:
    p.add_argument("blob_ref", help="Blob ref (sha256:<64hex>)")
    p.add_argument("--out", required=True, help="Output path (or '-' for stdout)")


def _configure_prove(p: argparse.ArgumentParser) -> None:
    p.add_argument("hypothesis_ref", help="Hypothesis ref (sha256:<64hex>)")
    p.add_argument("--context", default=None, help="Optional context ref (sha256:<64hex>)")


def _configure_refute(p: argparse.ArgumentParser) -> None:
    p.add_argument("hypothesis_ref", help="Hypothesis ref (sha256:<64hex>)")
    p.add_argument("--context", default=None, help="Optional context ref (sha256:<64hex>)")


def _configure_next(p: argparse.ArgumentParser) -> None:
    def nonnegative(value: str) -> int:
        number = int(value)
        if number < 0:
            raise argparse.ArgumentTypeError("expected a nonnegative integer")
        return number

    def positive(value: str) -> int:
        number = nonnegative(value)
        if not 1 <= number <= 32:
            raise argparse.ArgumentTypeError("expected a limit from 1 to 32")
        return number

    p.add_argument("--limit", type=positive, default=1, help="Maximum proposed commands from 1 to 32 (default 1)")
    p.add_argument("--budget-ms", type=nonnegative, help="Cap the sum of recipe timeouts in ms")
    p.add_argument("--context", help="Use one recorded context (default is each claim's own context)")
    p.add_argument("--challenge", action="store_true", help="Also consider refuting supported hypotheses")
    p.add_argument("--inspect", action="store_true", help="Show full selected recipes, including inline data")
    p.add_argument("--json", action="store_true", help="Include every group, reason and evidence ref")


def _configure_status(p: argparse.ArgumentParser) -> None:
    p.add_argument("hypothesis_ref", help="Hypothesis ref (sha256:<64hex>)")
    p.add_argument("--context", default=None, help="Optional context ref (sha256:<64hex>)")


def _configure_provenance(p: argparse.ArgumentParser) -> None:
    p.add_argument("hypothesis_ref", help="Hypothesis ref (sha256:<64hex>)")
    p.add_argument("--context", default=None, help="Optional context ref (sha256:<64hex>)")


def _configure_plan_checks(p: argparse.ArgumentParser) -> None:
    p.add_argument("hypothesis_refs", nargs="+", help="Hypothesis refs (sha256:<64hex>); unknown ones are planned")
    p.add_argument("--context", default=None, help="Optional context ref (sha256:<64hex>)")
    p.add_argument("--pending-cost", type=int, default=3, help="Cost of each hypothesis left unsettled")
    p.add_argument("--regret-budget", type=int, default=1, help="Extra cost allowed in each world")
    p.add_argument("--cost", action="append", help="RECIPE_REF=INTEGER, overriding the recipe's time budget")


def _configure_doctor(p: argparse.ArgumentParser) -> None:
    p.add_argument("--no-strict", action="store_true", help="Exit 0 even if issues are found")


def _configure_checkpoint(p: argparse.ArgumentParser) -> None:
    pass


def _configure_query(p: argparse.ArgumentParser) -> None:
    p.add_argument("--schema", default="", help="Object schema to list (e.g. popperpad/hypothesis/v1)")
    p.add_argument("--limit", type=int, default=50)


def _configure_transfer_paths(p: argparse.ArgumentParser) -> None:
    p.add_argument("--from", dest="from_ref", required=True, help="Start ref (sha256:<64hex>)")
    p.add_argument("--to", dest="to_ref", required=True, help="End ref (sha256:<64hex>)")
    p.add_argument("--max-depth", type=int, default=4)
    p.add_argument("--require-validated", action="store_true", help="Only traverse validated semantic edges")


def _configure_gamification_leaderboard(p: argparse.ArgumentParser) -> None:
    p.add_argument("--point-kind", default=None, help="Optional point kind filter, e.g. xp")
    p.add_argument("--domain", default=None, help="Optional domain ref filter")
    p.add_argument("--event-kind", action="append", default=None, help="Optional event kind filter; repeatable")
    p.add_argument("--limit", type=int, default=20)


def _configure_kurate_discover(p: argparse.ArgumentParser) -> None:
    p.add_argument("--search", default="", help="Optional bounded paper search")
    p.add_argument("--category", action="append", default=None, help="Kurate category; repeatable")
    p.add_argument("--date-range", default="all", help="Kurate date-range identifier")
    p.add_argument("--sort-key", default="score", help="Kurate metric or published")
    p.add_argument("--sort-dir", choices=("asc", "desc"), default="desc")
    p.add_argument("--limit", type=int, default=10, help="Rows to request, from 1 through 40")
    p.add_argument("--offset", type=int, default=0)
    p.add_argument("--timeout-seconds", type=int, default=20)


def _configure_literature_import(p: argparse.ArgumentParser) -> None:
    p.add_argument("--provider", choices=("citracer", "mosaic"), required=True)
    p.add_argument("--input", required=True, help="Provider JSON export path, or '-' for stdin")


def _cmd_dashboard(pad: PopperPad, ns: argparse.Namespace) -> int:
    print_dashboard(str(ns.pad))
    return 0


def _cmd_tui(pad: PopperPad, ns: argparse.Namespace) -> int:
    run_tui(str(ns.pad))
    return 0


def _configure_dashboard(p: argparse.ArgumentParser) -> None:
    pass


def _configure_tui(p: argparse.ArgumentParser) -> None:
    pass


COMMANDS: list[Command] = [
    Command("init", "Initialize a pad directory", _configure_init, _cmd_init),
    Command("add", "Add a JSON object to CAS + log", _configure_add, _cmd_add),
    Command("blob-put", "Add a blob (bytes) to CAS + log", _configure_blob_put, _cmd_blob_put),
    Command("blob-get", "Fetch a blob from CAS", _configure_blob_get, _cmd_blob_get),
    Command("prove", "Run support recipes for a hypothesis (emit evidence + supports edges)", _configure_prove, _cmd_prove),
    Command("refute", "Run refuter recipes for a hypothesis (emit evidence + refutes edges)", _configure_refute, _cmd_refute),
    Command("status", "Compute derived status for a hypothesis", _configure_status, _cmd_status),
    Command(
        "provenance",
        "Count a status's derivations and show its single points of failure",
        _configure_provenance,
        _cmd_provenance,
    ),
    Command(
        "plan-checks",
        "Choose the checks to run next so the plan stays good in every world",
        _configure_plan_checks,
        _cmd_plan_checks,
    ),
    Command("next", "Preview the next checks without running recipes", _configure_next, _cmd_next),
    Command("doctor", "Consistency checks (hash chain + object validation)", _configure_doctor, _cmd_doctor),
    Command("checkpoint", "Write a checkpoint object (log head + event count)", _configure_checkpoint, _cmd_checkpoint),
    Command("query", "List objects by schema (best-effort, scans log)", _configure_query, _cmd_query),
    Command("transfer-paths", "Find semantic-edge paths between two refs", _configure_transfer_paths, _cmd_transfer_paths),
    Command("gamification-leaderboard", "Derive a leaderboard from score events", _configure_gamification_leaderboard, _cmd_gamification_leaderboard),
    Command(
        "kurate-discover",
        "Import bounded Kurate paper assessments as triage-only candidates",
        _configure_kurate_discover,
        _cmd_kurate_discover,
    ),
    Command(
        "literature-import",
        "Import citracer or MOSAIC JSON as triage-only literature data",
        _configure_literature_import,
        _cmd_literature_import,
    ),
    Command("dashboard", "Print a rich dashboard summary", _configure_dashboard, _cmd_dashboard),
    Command("tui", "Launch the interactive textual TUI", _configure_tui, _cmd_tui),
]


def _build_parser() -> tuple[argparse.ArgumentParser, dict[str, Command]]:
    parser = argparse.ArgumentParser(prog="popperpad")
    parser.add_argument("--pad", default="popperpad_data", help="Pad directory (default: popperpad_data)")
    sub = parser.add_subparsers(dest="cmd", required=True)
    registry: dict[str, Command] = {}
    for command in COMMANDS:
        registry[command.name] = command
        sub_parser = sub.add_parser(command.name, help=command.help, description=command.help)
        sub_parser.add_argument(
            "--pad",
            default=argparse.SUPPRESS,
            help="Pad directory (default: popperpad_data)",
        )
        command.configure(sub_parser)
    return parser, registry


def main(argv: list[str] | None = None) -> int:
    parser, registry = _build_parser()
    ns = parser.parse_args(argv)
    command = registry[ns.cmd]
    pad = PopperPad(root=Path(ns.pad))
    if ns.cmd != "next":
        pad.init()
    return command.run(pad, ns)


if __name__ == "__main__":
    raise SystemExit(main())
