"""Compile the peer modules from a fresh snapshot and audit the theorem dependencies."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import tempfile
from pathlib import Path

FORMAL = Path(__file__).resolve().parents[1] / "formal"
MODULES = {
    "PeerExchange": {"all_histories_conserve", "one_terminal_effect", "paid_credit",
                     "paid_barter", "over_limit"},
    "PeerSearch": {"ordered_offers", "same_verdict", "maximum_plan", "full_scan", "all_rank_traces"},
    "PeerSquares": {"ok16", "ok9", "ok5", "ok7", "deployed_sound", "all_square_traces",
                    "fewer_or_equal_roots"},
    "PeerMarket": {"unique_decision", "roster_floor", "tight_roster", "independent_updates",
                   "public_without_offer", "independent_verdict", "unknown_no_effect",
                   "unauthorized_no_effect", "storage_window", "rejection_opt_in",
                   "check_price", "service_conservation", "one_settlement"},
    "PeerCells": {"change_preserves", "commit_facts", "ledger_history", "from_genesis",
                  "pinned_provider", "exclusive_deadline", "exact_window", "only_qualified_transfer",
                  "distinct_after", "distinct_through_history"},
    "Peershare": {"due_in_range", "own_turn", "other_turn", "rotation", "exact_slots",
                  "maximum_score", "one_replacement", "repeats", "cumulative_loss"},
    "PeerSettlement": {"append_trace", "flatten", "batch_safety", "retain", "once_across_batches",
                       "snapshot_stale", "rebase", "commute", "scoped_conflict", "fork_example"},
    "PeerInit": {"exact_binding", "open_proof", "exact_review", "independent_authorization",
                 "refused", "missing_replay", "changed_only_with_authority", "paid_valid",
                 "collision", "funded_payment", "projection", "conservation", "no_repeat"},
    "PeerFeedback": {"queue_window", "veto", "limited", "history", "oracle", "project_gap",
                     "exact_range", "bracket", "two_candidates", "optimal", "translated"},
    "PeerPool": {"subset_price", "maximum_points", "repriced", "selected_tight",
                 "split_bound", "allocation_bound", "conserved", "retain_provider"},
    "PeerGrant": {"exact_commit", "charged", "step_valid", "any_history", "from_empty",
                  "repeated_no_effect", "no_repeat"},
    "PeerBehavior": {"missing_square", "incomplete_rank", "no_authority",
                     "square_accounts", "rank_accounts"},
}
ALLOWED = {"propext", "Classical.choice", "Quot.sound"}


def audit(lean: Path, work: Path) -> dict:
    env = dict(os.environ, LEAN_PATH=str(work), LEAN_NUM_THREADS="1")
    version = subprocess.check_output([lean, "--version"], cwd=work, env=env, text=True).strip()
    if not version.startswith("Lean (version 4.30.0,"):
        raise ValueError(f"unexpected compiler {version}")
    sources, names, failed = {}, [], []
    for module, required in MODULES.items():
        name = module + ".lean"
        raw = (FORMAL / name).read_bytes()
        sources[name] = hashlib.sha256(raw).hexdigest()
        text = raw.decode("utf-8")
        if re.search(r"\b(sorry|admit|axiom|native_decide|unsafe|implemented_by)\b", text):
            raise ValueError(f"unchecked declaration in {name}")
        declared = re.findall(r"^theorem (\w+)\b", text, flags=re.MULTILINE)
        if not required.issubset(declared):
            raise ValueError(f"missing behavior theorem in {name}")
        names.extend(f"{module}.{item}" for item in declared)
        (work / name).write_bytes(raw)
        if module == "PeerBehavior" and failed:
            break
        print("checking", name, sources[name], flush=True)
        result = subprocess.run([lean, "-j", "1", "-o", module + ".olean", name],
                                cwd=work, env=env, check=False)
        if result.returncode:
            failed.append(name)
    if failed:
        raise ValueError(f"Lean failed on {failed}")

    lines = [*(f"import {module}" for module in MODULES), *(f"#print axioms {name}" for name in names)]
    (work / "Audit.lean").write_text("\n".join(lines) + "\n", encoding="utf-8")
    result = subprocess.run([lean, "-j", "1", "--json", "Audit.lean"],
                            cwd=work, env=env, text=True, stdout=subprocess.PIPE, check=False)
    if result.returncode:
        raise ValueError(f"dependency audit failed {result.stdout[:1200]}")
    axioms = {}
    for line in result.stdout.splitlines():
        message = json.loads(line)
        text = message["data"].strip()
        match = re.fullmatch(
            r"'([^']+)' (?:depends on axioms: \[([^\]]*)\]|does not depend on any axioms)", text)
        if message["severity"] != "information" or match is None:
            raise ValueError(f"unexpected Lean diagnostic {text[:250]}")
        name, deps = match.groups()
        used = {item.strip() for item in deps.split(",")} if deps else set()
        if name in axioms or not used.issubset(ALLOWED):
            raise ValueError(f"unexpected dependency report {text[:250]}")
        axioms[name] = sorted(used)
    if sorted(axioms) != sorted(names):
        raise ValueError("incomplete theorem audit")
    print("Lean dependency audit", len(names), "theorems", sorted(set().union(*axioms.values())))
    return {"compiler": version, "source_sha256": sources, "axioms": axioms}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lean", type=Path)
    parser.add_argument("receipt", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        record = audit(args.lean.resolve(strict=True), Path(tmp))
    with args.receipt.open("x", encoding="utf-8") as output:
        json.dump(record, output, indent=2, sort_keys=True)
        output.write("\n")
