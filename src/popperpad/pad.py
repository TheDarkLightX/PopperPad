from __future__ import annotations

import json
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterable, Mapping

from .cas import ContentAddressedStore
from .canonical import canonical_json_bytes
from .core.commit import CommitBundle, plan_commit, plan_prevalidated_commit
from .core.result import Reject
from .core.values import thaw_json
from .doctor import Doctor, DoctorReport
from .engine import CheckEngine, RunResult
from .core.experiment_plan import CandidateCheck, ExperimentPlan, ExperimentRequest, plan_experiments
from .core.provenance import ProvenanceResult
from .graph import StatusResult, compute_provenance, compute_status, find_transfer_paths, iter_objects_by_schema
from .index import PadIndex
from .log import AppendOnlyLog, utc_now_iso
from .refs import ValidationError, is_ref, require
from .schemas import SCHEMA_CHECKPOINT_V1, SCHEMA_HYPOTHESIS_V1
from .validate import validate_object


def _contains_legacy_float(value: Any) -> bool:
    if isinstance(value, float):
        return True
    if isinstance(value, Mapping):
        return any(_contains_legacy_float(child) for child in value.values())
    if isinstance(value, (list, tuple)):
        return any(_contains_legacy_float(child) for child in value)
    return False


@dataclass(frozen=True, slots=True)
class AddResult:
    obj_ref: str
    record_hash: str


@dataclass(frozen=True, slots=True)
class CommitResult:
    commit_root: str
    record_hash: str
    object_refs: tuple[str, ...]
    blob_refs: tuple[str, ...]
    effect_ids: tuple[str, ...]


class PopperPad:
    """Standalone PopperPad imperative shell.

    Pure modules construct immutable values, decisions, and commit plans. This
    facade owns filesystem/CAS/log authority and interprets only those plans.
    """

    def __init__(self, *, root: Path):
        self.root = Path(root).resolve()
        self.cas = ContentAddressedStore(root=self.root / "cas")
        self.log = AppendOnlyLog(path=self.root / "log.jsonl")
        self._engine = CheckEngine(self)
        self._doctor = Doctor(cas=self.cas, log=self.log)
        self._index = PadIndex()
        self._index_built = False
        self._edge_bytes: dict[str, bytes] = {}

    def init(self) -> None:
        self.root.mkdir(parents=True, exist_ok=True)
        self.log.init()

    def _ensure_index(self) -> None:
        if not self._index_built:
            self._index.rebuild_from_log(self.log.iter_records())
            self._index_built = True

    def commit_values(
        self,
        *,
        objects: tuple[Mapping[str, Any], ...] = (),
        blobs: tuple[tuple[bytes, str], ...] = (),
        outbox: tuple[tuple[str, Mapping[str, Any]], ...] = (),
        evidence_root: str = "",
        created_at: str | None = None,
        policy_version: str = "popperpad-policy/v1",
        core_version: str = "popperpad-core/v1",
        expected_head: str | None = None,
    ) -> CommitResult:
        """Validate, plan, and atomically authorize one immutable commit bundle.

        Content-addressed bytes are written before the compare-and-swap record.
        A crash or conflict can therefore leave unreferenced CAS bytes, but it
        cannot expose a partial authoritative state: the v2 log record is the
        single publication point.

        A caller whose objects depend on what it read from the log passes the
        head it read as ``expected_head``. The commit then fails if the log moved.
        """

        owned_objects = tuple(dict(obj) for obj in objects)
        for obj in owned_objects:
            validate_object(obj)

        if expected_head is None:
            expected_head = self.log.head()
        planned = plan_commit(
            expected_head=expected_head,
            created_at=created_at or utc_now_iso(),
            objects=owned_objects,
            blobs=tuple((bytes(payload), str(media_type)) for payload, media_type in blobs),
            outbox=tuple((str(kind), dict(payload)) for kind, payload in outbox),
            evidence_root=evidence_root,
            policy_version=policy_version,
            core_version=core_version,
        )
        if isinstance(planned, Reject):
            details = thaw_json(planned.details)
            raise ValidationError(f"{planned.code}: {details}")

        return self._publish_commit(planned, expected_head=expected_head)

    def commit_prevalidated_values(
        self,
        *,
        objects: tuple[tuple[bytes, str], ...] = (),
        blobs: tuple[tuple[bytes, str], ...] = (),
        evidence_root: str = "",
        created_at: str | None = None,
        policy_version: str = "popperpad-import-policy/v1",
        core_version: str = "popperpad-core/v1",
    ) -> CommitResult:
        """Atomically publish exact legacy bytes after full shell validation."""

        owned_objects: list[tuple[bytes, str]] = []
        for raw_payload, raw_schema in objects:
            require(isinstance(raw_payload, bytes), "prevalidated object payload must be bytes")
            require(isinstance(raw_schema, str) and raw_schema, "object schema must be non-empty")
            payload = bytes(raw_payload)
            parsed = json.loads(payload.decode("utf-8"))
            require(isinstance(parsed, Mapping), "prevalidated object must decode to a mapping")
            validate_object(parsed)
            require(parsed.get("schema") == raw_schema, "object schema differs from validated payload")
            require(canonical_json_bytes(parsed) == payload, "object payload is not legacy canonical JSON")
            owned_objects.append((payload, raw_schema))

        expected_head = self.log.head()
        planned = plan_prevalidated_commit(
            expected_head=expected_head,
            created_at=created_at or utc_now_iso(),
            objects=tuple(owned_objects),
            blobs=tuple((bytes(payload), str(media_type)) for payload, media_type in blobs),
            evidence_root=evidence_root,
            policy_version=policy_version,
            core_version=core_version,
        )
        if isinstance(planned, Reject):
            details = thaw_json(planned.details)
            raise ValidationError(f"{planned.code}: {details}")
        return self._publish_commit(planned, expected_head=expected_head)

    def _publish_commit(self, planned: CommitBundle, *, expected_head: str) -> CommitResult:
        """Stage exact bytes, then make one prepared record authoritative."""

        self._stage_commit_payloads(planned)
        append = self.log.append_prepared(planned, expected_head=expected_head)

        if self._index_built:
            for logical_record in planned.logical_records():
                plain = thaw_json(logical_record)
                if isinstance(plain, Mapping):
                    self._index.on_record(plain)

        return CommitResult(
            commit_root=planned.commit_root,
            record_hash=append.record_hash,
            object_refs=tuple(item.ref for item in planned.objects),
            blob_refs=tuple(item.ref for item in planned.blobs),
            effect_ids=tuple(effect.effect_id for effect in planned.outbox),
        )

    def _stage_commit_payloads(self, planned: CommitBundle) -> None:
        # The payloads must be durable before the log names them, so the batch closes here.
        with self.cas.batch() as put:
            for item in planned.objects:
                stored = put(item.payload)
                require(stored.ref == item.ref, "planned object ref differs from staged CAS ref")
            for item in planned.blobs:
                stored = put(item.payload)
                require(stored.ref == item.ref, "planned blob ref differs from staged CAS ref")

    def put_object(self, obj: Mapping[str, Any]) -> AddResult:
        if _contains_legacy_float(obj):
            return self._put_legacy_float_object(obj)
        committed = self.commit_values(objects=(obj,))
        return AddResult(obj_ref=committed.object_refs[0], record_hash=committed.record_hash)

    def _put_legacy_float_object(self, obj: Mapping[str, Any]) -> AddResult:
        """Preserve the v1 finite-float format without weakening v2 commits."""

        validate_object(obj)
        put = self.cas.put_json(dict(obj))
        record = {
            "schema": "popperpad/log_record/v1",
            "op": "add_object",
            "created_at": utc_now_iso(),
            "obj_ref": put.ref,
            "obj_schema": str(obj.get("schema")),
        }
        record_hash = self.log.append(record).record_hash
        if self._index_built:
            self._index.on_record(record)
        return AddResult(obj_ref=put.ref, record_hash=record_hash)

    def put_blob(self, data: bytes, *, media_type: str = "application/octet-stream") -> AddResult:
        committed = self.commit_values(blobs=((bytes(data), str(media_type)),))
        return AddResult(obj_ref=committed.blob_refs[0], record_hash=committed.record_hash)

    def get_object(self, ref: str) -> Any:
        require(is_ref(ref), "invalid ref")
        return self.cas.get_json(ref)

    def get_blob(self, ref: str) -> bytes:
        require(is_ref(ref), "invalid ref")
        return self.cas.get_bytes(ref)

    def _edge_object(self, ref: str) -> Any:
        """``get_object`` for an edge, without verifying the same bytes twice.

        The index asks for every edge again after each new one. The file is still read every time, so a missing or
        damaged edge fails the same query with the same error. Only the hash and the canonical check are skipped, and
        only when the bytes are those that already passed both.
        """
        data = self._edge_bytes.get(ref)
        if data is not None and self.cas.holds(ref, data):
            return json.loads(data.decode("utf-8"))
        data = self.get_blob(ref)
        edge = self.cas.parse_json(data)
        self._edge_bytes[ref] = data
        return edge

    def _iter_objects_by_schema(self, schema: str) -> Iterable[tuple[str, Mapping[str, Any]]]:
        return iter_objects_by_schema(self.log.iter_records(), self.get_object, schema)

    def run_hypothesis(self, hyp_ref: str, *, context_ref: str | None, mode: str) -> RunResult:
        return self._engine.run_hypothesis(hyp_ref, context_ref=context_ref, mode=mode)

    def status(self, hyp_ref: str, *, context_ref: str | None) -> StatusResult:
        return compute_status(**self._status_inputs(hyp_ref, context_ref))

    def provenance(
        self, hyp_ref: str, *, context_ref: str | None, coalesce_receipt_reads: bool = False,
    ) -> ProvenanceResult:
        """Every derivation of the hypothesis's status, its cuts, and the removals that change it."""
        return compute_provenance(
            **self._status_inputs(hyp_ref, context_ref, coalesce_receipt_reads=coalesce_receipt_reads)
        )

    def plan_checks(
        self,
        hyp_refs: Iterable[str],
        *,
        context_ref: str | None,
        pending_cost: int = 3,
        regret_budget: int = 1,
        costs: Mapping[str, int] | None = None,
    ) -> tuple[tuple[str, ...], ExperimentPlan | Reject | None]:
        """Plan the next checks for the hypotheses whose status is still unknown.

        A check is one accepted recipe of one pending hypothesis. Its cost is ``costs[recipe]``
        when given, else the recipe's time budget in whole seconds, at least 1. Returns the
        pending hypotheses and the plan, or ``None`` when none is pending. Nothing is run.
        """
        pending, checks = [], []
        for hyp_ref in hyp_refs:
            inputs = self._status_inputs(hyp_ref, context_ref)
            if compute_status(**inputs).state != "unknown":
                continue
            pending.append(hyp_ref)
            for recipe_ref in sorted(inputs["accepted_recipe_refs"]):
                recipe = self.get_object(recipe_ref)
                if not isinstance(recipe, Mapping):
                    continue
                if recipe.get("verdict_on_pass", "support") == "neutral":
                    continue
                timeout_ms = recipe.get("timeout_ms", 30_000)
                budget_s = -(-timeout_ms // 1000) if type(timeout_ms) is int and timeout_ms > 0 else 30
                cost = (costs or {}).get(recipe_ref, max(1, budget_s))
                checks.append(CandidateCheck(hypothesis_ref=hyp_ref, recipe_ref=recipe_ref,
                                             verdict_on_pass=str(recipe.get("verdict_on_pass", "support")),
                                             cost=cost))
        if not pending:
            return (), None
        request = ExperimentRequest(hypotheses=tuple(pending), checks=tuple(checks),
                                    pending_cost=pending_cost, regret_budget=regret_budget)
        return tuple(pending), plan_experiments(request)

    def _status_inputs(
        self, hyp_ref: str, context_ref: str | None, *, coalesce_receipt_reads: bool = False,
    ) -> dict[str, Any]:
        hypothesis = self.get_object(hyp_ref)
        require(
            isinstance(hypothesis, Mapping) and hypothesis.get("schema") == SCHEMA_HYPOTHESIS_V1,
            "ref is not a hypothesis",
        )
        accepted_recipe_refs = frozenset(
            str(ref) for ref in hypothesis.get("check_recipe_refs", []) if is_ref(ref)
        )
        self._ensure_index()
        edge_refs = self._index.edges_by_target(hyp_ref, object_lookup=self._edge_object)
        edges = [(ref, self._edge_object(ref)) for ref in sorted(edge_refs)]
        return {"edges": edges, "hyp_ref": hyp_ref, "context_ref": context_ref,
                "objects": self._load_status_objects(edges, coalesce_receipt_reads=coalesce_receipt_reads),
                "accepted_recipe_refs": accepted_recipe_refs}

    def _load_status_objects(
        self, edges: Iterable[tuple[str, Mapping[str, Any]]], *, coalesce_receipt_reads: bool = False,
    ) -> dict[str, Mapping[str, Any]]:
        """Load the immutable evidence/recipe view consumed by the pure status core."""

        objects: dict[str, Mapping[str, Any]] = {}
        resolved: set[str] | None = set() if coalesce_receipt_reads else None
        for _edge_ref, edge in edges:
            evidence_refs = edge.get("evidence_refs", [])
            if not isinstance(evidence_refs, (list, tuple)) or isinstance(evidence_refs, (str, bytes)):
                continue
            for raw_evidence_ref in evidence_refs:
                if not is_ref(raw_evidence_ref):
                    continue
                evidence_ref = str(raw_evidence_ref)
                if resolved is not None and evidence_ref in resolved:
                    continue
                try:
                    evidence = self.get_object(evidence_ref)
                except Exception:
                    continue
                if not isinstance(evidence, Mapping):
                    continue
                objects[evidence_ref] = evidence

                recipe_ref = evidence.get("recipe_ref")
                if not is_ref(recipe_ref):
                    continue
                recipe_key = str(recipe_ref)
                if recipe_key not in objects:
                    try:
                        recipe = self.get_object(recipe_key)
                    except Exception:
                        continue
                    if not isinstance(recipe, Mapping):
                        continue
                    objects[recipe_key] = recipe
                if resolved is not None:
                    # This receipt and its recipe are available to this query.
                    # Keep retrying unresolved objects on subsequent references.
                    resolved.add(evidence_ref)
        return objects

    def transfer_paths(
        self,
        *,
        from_ref: str,
        to_ref: str,
        max_depth: int = 4,
        require_validated: bool = False,
    ) -> list[dict[str, Any]]:
        self._ensure_index()
        adjacency = self._index.semantic_adjacency(object_lookup=self._edge_object)
        edge_refs: set[str] = set()
        for refs in adjacency.values():
            edge_refs.update(ref for ref, _target in refs)
        edges = [(ref, self._edge_object(ref)) for ref in sorted(edge_refs)]
        return find_transfer_paths(
            edges,
            from_ref=from_ref,
            to_ref=to_ref,
            max_depth=int(max_depth),
            require_validated=require_validated,
            evidence_lookup=self.get_object,
        )

    def checkpoint(self) -> AddResult:
        stats = self.log.stats()
        obj = {
            "schema": SCHEMA_CHECKPOINT_V1,
            "created_at": utc_now_iso(),
            "log_head": stats.get("head", ""),
            "event_count": int(stats.get("event_count", 0)),
        }
        return self.put_object(obj)

    def doctor(self, *, strict: bool = True) -> DoctorReport:
        return self._doctor.check(strict=strict)
