"""One ordered, majority-durable authority for a fixed team and voter roster."""

from __future__ import annotations

import json
import sqlite3
from collections.abc import Set as AbstractSet
from dataclasses import dataclass, field
from threading import Lock
from typing import Any
from uuid import uuid4

from ._authority_sites import Ballot, Site, Unavailable
from .core.codec import canonical_hash, canonical_json_bytes
from .science import (
    PROOF_KINDS,
    RANK_KINDS,
    Science,
    _keys,
    check_opening,
    natural,
    verify_commitment,
)

__all__ = ["Authority", "Receipt", "Site", "Unavailable", "Writer"]

GENESIS = "popperpad/authority-genesis/1"
ENTRY = "popperpad/authority-entry/1"
INTENT = "popperpad/authority-request/1"
OUTBOX = "popperpad/authority-outbox/1"
WRITER = "popperpad/authority-writer/1"
# A failed first prepare can learn the indicated higher promise. Further contention returns to the caller.
PREPARE_ROUNDS = 2
EFFECTS = frozenset({
    "admit", "grant", "checkpoint", "complete", "provider", "delivered", "fund", "commit", "reveal", "expire",
    "lease_work", "lease_result",
})


@dataclass(frozen=True)
class Writer:
    epoch: int
    name: str
    secret: str = field(repr=False)

    @property
    def binding(self) -> str:
        return canonical_hash(WRITER, {"name": self.name, "secret": self.secret})


@dataclass(frozen=True)
class Receipt:
    head: str
    value: Any


@dataclass
class _Prefix:
    head: str
    credits: dict[str, int]
    epoch: int = 0
    writer: str | None = None
    time: int = 0
    jobs: dict[str, dict[str, Any]] = field(default_factory=dict)
    outbox: dict[str, dict[str, Any]] = field(default_factory=dict)
    intents: dict[str, tuple[str, Receipt]] = field(default_factory=dict)
    ancestors: set[str] = field(default_factory=set)
    work_bindings: dict[str, str] = field(default_factory=dict)
    contributions: dict[str, int] = field(default_factory=dict)
    oldest_due_turns: set[str] = field(default_factory=set)

    def public(self) -> dict[str, Any]:
        return {
            "head": self.head, "epoch": self.epoch, "time": self.time,
            "credits": self.credits, "jobs": self.jobs, "outbox": self.outbox,
        }


@dataclass(frozen=True)
class _Round:
    slot: int
    ballot: Ballot
    voters: tuple[Site, ...]
    accepted: bytes | None


class Authority:
    """Fixed-membership, per-slot Paxos with full values on every accepting site.

    Sites are synchronous SQLite adapters here. Their identity and original
    persistent promises must survive recovery. The caller may replace a lost
    connection with None and reconnect the original authenticated site later.
    A reconstructed client can pass the pinned membership while sites are down.
    Restored replicas named by the operator are excluded even if their old
    incarnation still matches. Resolve their voting rights outside this roster.
    """

    def __init__(self, sites: dict[str, Site | None], *, f: int, scope: str, science: Science,
                 credits: dict[str, int], membership: dict[str, str] | None = None,
                 restored_sites: AbstractSet[str] = frozenset()):
        if not natural(f) or len(sites) != 2 * f + 1:
            raise ValueError("authority requires 2f+1 distinct full sites")
        if not scope or science.scope != scope:
            raise ValueError("authority scope mismatch")
        if any(not isinstance(who, str) or not who or not natural(value) for who, value in credits.items()):
            raise ValueError("invalid genesis credits")
        if membership is None:
            if any(site is None for site in sites.values()):
                raise ValueError("pinned membership required when starting with unavailable sites")
            membership = {name: site.incarnation for name, site in sites.items()}
        if sites.keys() != membership.keys() or len(set(membership.values())) != len(sites):
            raise ValueError("authority requires a distinct disk incarnation per site")
        self._restored_sites = frozenset(restored_sites)
        if not self._restored_sites <= membership.keys():
            raise ValueError("restored site is outside the pinned roster")
        self.sites, self.science = dict(sites), science
        self._members, self._credits, self._scope = dict(membership), dict(credits), scope
        self._quorum = f + 1
        self._chosen: list[bytes] = []
        self._cache_lock = Lock()
        self._config = canonical_hash(GENESIS, {
            "scope": scope, "f": f, "sites": self._members, "credits": self._credits,
            "manifest_authors": sorted(science.authors),
        })

    @property
    def membership(self) -> dict[str, str]:
        return dict(self._members)

    def state(self) -> dict[str, Any]:
        prefix, _ = self._read()
        return prefix.public()

    def work_request(self, intent: str) -> tuple[str, int, tuple[str, Receipt] | None]:
        """Resolve a scoped outbound request against the durable journal."""
        prefix, _ = self._read()
        binding = prefix.work_bindings.get(intent)
        previous = None if binding is None else (binding, prefix.intents[intent][1])
        return prefix.head, prefix.time, previous

    def materialize(self, manifest: str) -> dict[str, Any]:
        """Restore the admitted manifest and verified provenance in the local CAS."""
        prefix, _ = self._read()
        if manifest not in prefix.jobs:
            raise ValueError("unknown manifest in this scope")
        job = prefix.jobs[manifest]
        cas = self.science.cas
        stored = cas.put_json(job["record"])
        pieces = [
            cas.put_json({"manifest": manifest, "offer": offer}).ref
            for offer in job["coverage"]
        ]
        proofs = {
            slot: cas.put_json({"manifest": manifest, "slot": slot, "accepted": accepted}).ref
            for slot, accepted in job.get("bounty", {}).get("accepted", {}).items()
        }
        return {"manifest": stored.ref, "pieces": pieces, "proofs": proofs}

    def takeover(self, name: str, *, expected_tail: str | None = None) -> Writer:
        if not isinstance(name, str) or not name:
            raise ValueError("writer name required")
        prefix, ballot = self._read(recover=True)
        if expected_tail is not None and expected_tail not in prefix.ancestors:
            raise ValueError("incomplete acknowledged tail")
        writer = Writer(prefix.epoch + 1, name, uuid4().hex)
        entry = self._entry(prefix, "fence", {"binding": writer.binding})
        self._store(ballot, entry)
        self._remember(ballot.slot, canonical_json_bytes(entry))
        return writer

    def change(self, writer: Writer, expected_head: str, intent: str, kind: str, **data: Any) -> Receipt:
        """Compare epoch and head, then append one complete authority transition."""
        prefix, ballot = self._read()
        if writer.epoch != prefix.epoch or writer.binding != prefix.writer:
            raise ValueError("stale writer")
        if expected_head != prefix.head:
            raise ValueError("stale head")
        if not isinstance(intent, str) or not intent or kind not in EFFECTS:
            raise ValueError("invalid intent or effect")
        request = canonical_hash(INTENT, {"kind": kind, "data": data})
        previous = prefix.intents.get(intent)
        if previous is not None:
            if previous[0] != request:
                raise ValueError("intent reused for a different command")
            return previous[1]
        payload = json.loads(canonical_json_bytes(data))
        if kind == "admit":
            payload["record"] = self.science.load(payload.get("manifest"))
        if kind == "reveal":
            # The projection checks the opening, phase, funds and dependencies before any Lean call.
            payload["axioms"] = None
        self._effect(prefix, kind, payload, new=True)
        entry = self._entry(prefix, kind, payload, intent=intent, request=request)
        self._store(ballot, entry)
        self._remember(ballot.slot, canonical_json_bytes(entry))
        return Receipt(canonical_hash(ENTRY, entry), self._receipt_value(prefix, kind, payload))

    def _entry(self, prefix: _Prefix, kind: str, payload: dict[str, Any], *,
               intent: str | None = None, request: str | None = None) -> dict[str, Any]:
        return {"previous": prefix.head, "epoch": prefix.epoch, "scope": self._scope,
                "kind": kind, "payload": payload, "intent": intent, "request": request}

    def _sites(self):
        for name, incarnation in self._members.items():
            site = self.sites.get(name)
            if (name not in self._restored_sites and site is not None and site.scope == self._scope and site.name == name
                    and site.incarnation == incarnation):
                yield site

    def _prepare(self, slot: int, proposer: str) -> _Round:
        counter = 1  # First positive ballot; null in SQLite denotes no promise or acceptance.
        for _ in range(PREPARE_ROUNDS):
            ballot = (counter, proposer)
            voters, values = [], []
            highest = counter
            for site in self._sites():
                try:
                    promise = site.promise(self._config, slot, ballot)
                except (sqlite3.Error, OSError):
                    continue
                if promise is None:
                    continue
                highest = max(highest, promise.promised[0])
                if promise.promised != ballot:
                    continue
                voters.append(site)
                if promise.accepted is not None:
                    values.append((promise.accepted, promise.value))
            if len(voters) >= self._quorum:
                accepted = max(values, key=lambda item: item[0])[1] if values else None
                return _Round(slot, ballot, tuple(voters), accepted)
            counter = highest + 1
        raise Unavailable("cannot prepare a full-copy quorum")

    def _store(self, ballot: _Round, entry: dict[str, Any]) -> None:
        encoded = canonical_json_bytes(entry)
        acknowledgements = 0
        for site in ballot.voters:
            try:
                if site.accept(self._config, ballot.slot, ballot.ballot, encoded):
                    acknowledgements += 1
            except (sqlite3.Error, OSError):
                continue
        if acknowledgements < self._quorum:
            raise Unavailable("cannot acknowledge without a full-copy quorum")

    def _remember(self, slot: int, encoded: bytes) -> None:
        with self._cache_lock:
            if len(self._chosen) == slot:
                self._chosen.append(encoded)
            elif slot < len(self._chosen) and self._chosen[slot] != encoded:
                raise ValueError("durable journal disagrees with an acknowledged entry")

    def _origin(self) -> _Prefix:
        return _Prefix(self._config, dict(self._credits), ancestors={self._config})

    def _read(self, *, recover: bool = False,
              resume: tuple[int, _Prefix] | None = None) -> tuple[_Prefix, _Round]:
        # A projection is exclusively owned by its caller and valid only up to
        # its acknowledged slot. Recovery always reads original voting records.
        proposer = uuid4().hex
        slot, prefix = (0, self._origin()) if recover or resume is None else resume
        with self._cache_lock:
            if not 0 <= slot <= len(self._chosen):
                raise ValueError("unacknowledged journal projection")
            recorded = tuple(self._chosen[slot:])
        if not recover:
            for encoded in recorded:
                self._replay(prefix, self._checked_entry(prefix, encoded))
            slot += len(recorded)
        expected = recorded if recover else ()
        while True:
            ballot = self._prepare(slot, proposer)
            if ballot.accepted is None:
                if slot < len(expected):
                    raise ValueError("incomplete acknowledged tail")
                return prefix, ballot
            entry = self._checked_entry(prefix, ballot.accepted)
            if slot < len(expected) and expected[slot] != ballot.accepted:
                raise ValueError("incomplete or diverging acknowledged tail")
            self._replay(prefix, entry)
            # Learn an incompletely acknowledged prior decision using its original complete value.
            self._store(ballot, entry)
            self._remember(slot, ballot.accepted)
            slot += 1

    def _checked_entry(self, prefix: _Prefix, encoded: bytes) -> dict[str, Any]:
        entry = json.loads(encoded)
        _keys(entry, {"previous", "epoch", "scope", "kind", "payload", "intent", "request"}, "journal entry")
        if (canonical_json_bytes(entry) != encoded or entry["previous"] != prefix.head
                or entry["scope"] != self._scope or entry["epoch"] != prefix.epoch):
            raise ValueError("invalid scoped journal prefix")
        return entry

    def _replay(self, prefix: _Prefix, entry: dict[str, Any]) -> None:
        kind, payload = entry["kind"], entry["payload"]
        if kind == "fence":
            prefix.epoch += 1
            prefix.writer = payload["binding"]
        elif kind in EFFECTS and entry["intent"] not in prefix.intents:
            self._effect(prefix, kind, payload, new=False)
        else:
            raise ValueError("invalid journal effect or repeated intent")
        prefix.head = canonical_hash(ENTRY, entry)
        prefix.ancestors.add(prefix.head)
        if kind != "fence":
            value = self._receipt_value(prefix, kind, payload)
            prefix.intents[entry["intent"]] = (entry["request"], Receipt(prefix.head, value))
            if kind in {"lease_work", "lease_result"}:
                prefix.work_bindings[entry["intent"]] = payload["binding"]

    def _effect(self, prefix: _Prefix, kind: str, data: dict[str, Any], *, new: bool) -> None:
        if kind == "admit":
            self._admit(prefix, data)
            return
        if kind == "delivered":
            _keys(data, {"outbox"}, "delivery")
            if data["outbox"] not in prefix.outbox:
                raise ValueError("unknown outbox intent")
            prefix.outbox[data["outbox"]]["delivered"] = True
            return
        if kind == "lease_work":
            self._lease_work(prefix, data, new=new)
            return
        if kind == "lease_result":
            self._lease_result(prefix, data)
            return
        ref = data.get("manifest")
        if not isinstance(ref, str) or ref not in prefix.jobs:
            raise ValueError("unknown manifest in this scope")
        job = prefix.jobs[ref]
        if kind == "provider":
            _keys(data, {"manifest", "request"}, "provider intent")
            if not isinstance(data["request"], str) or not data["request"]:
                raise ValueError("invalid provider request")
            self._emit(prefix, "provider", data, stable=data)
        elif kind in {"grant", "checkpoint", "complete"}:
            if kind != "grant" and job["attempt"] and "until" in job["attempt"]:
                raise ValueError("managed attempts require an outbound result")
            self._rank(prefix, kind, ref, job, data)
        else:
            self._bounty(prefix, kind, ref, job, data, new=new)

    @staticmethod
    def _lease_is_current(prefix: _Prefix, attempt: dict[str, Any] | None) -> bool:
        return bool(attempt and attempt["epoch"] == prefix.epoch
                    and ("until" not in attempt or prefix.time < attempt["until"]))

    @staticmethod
    def _lease_time(prefix: _Prefix, now: int) -> None:
        if not natural(now) or now < prefix.time:
            raise ValueError("authority time regressed")
        prefix.time = now

    def _lease_work(self, prefix: _Prefix, data: dict[str, Any], *, new: bool) -> None:
        fields = {"candidates", "queue", "runtime", "until", "now", "binding", "capability", "worker"}
        _keys(data, fields if new else fields | {"selected"}, "outbound lease")
        self._lease_time(prefix, data["now"])
        if not natural(data["until"]) or data["until"] <= prefix.time:
            raise ValueError("invalid lease expiry")
        if type(data["queue"]) is not bool or not isinstance(data["candidates"], list) or (
            not data["queue"] and len(data["candidates"]) != 1
        ):
            raise ValueError("invalid lease candidates")
        allowed = set(data["candidates"])
        eligible = []
        for ref, job in prefix.jobs.items():
            if ref not in allowed:
                continue
            spec = job["record"]["spec"]
            bounty = job.get("bounty", {})
            if (spec["kind"] in RANK_KINDS and spec["runtime"] == data["runtime"]
                    and bounty.get("status") == "funded" and prefix.time < bounty["expires"]
                    and "result" not in job and not self._lease_is_current(prefix, job["attempt"])):
                eligible.append((ref, job))
        if not eligible:
            raise ValueError("no funded work with an available lease for this runtime")
        capability = data["capability"]
        oldest_due = capability in prefix.oldest_due_turns
        if not data["queue"] or oldest_due:
            ref, job = min(eligible, key=lambda pair: pair[1]["due"])
        else:
            ref, job = min(eligible, key=lambda pair: (
                -prefix.contributions.get(pair[1]["bounty"]["sponsor"], 0), pair[1]["due"],
            ))
        if new:
            data["selected"] = ref
        elif data["selected"] != ref:
            raise ValueError("invalid selected lease manifest")
        if data["queue"]:
            # Replaying the journal preserves each enrollment's turn.
            prefix.oldest_due_turns.symmetric_difference_update({capability})
        self._rank(prefix, "grant", ref, job, {"manifest": ref, "worker": data["worker"]})
        job["attempt"].update(until=min(data["until"], job["bounty"]["expires"]), capability=data["capability"])

    def _lease_result(self, prefix: _Prefix, data: dict[str, Any]) -> None:
        _keys(data, {"manifest", "attempt", "offer", "result_kind", "binding", "capability",
                     "worker", "now"}, "outbound result")
        self._lease_time(prefix, data["now"])
        ref = data["manifest"]
        job = prefix.jobs.get(ref)
        attempt = job["attempt"] if job else None
        if (attempt is None or attempt != data["attempt"] or attempt["epoch"] != prefix.epoch
                or attempt.get("capability") != data["capability"] or attempt.get("worker") != data["worker"]):
            raise ValueError("stale attempt")
        if prefix.time >= attempt["until"]:
            raise ValueError("expired lease")
        if data["result_kind"] not in {"checkpoint", "complete"}:
            raise ValueError("invalid result kind")
        self._rank(prefix, data["result_kind"], ref, job,
                   {key: data[key] for key in ("manifest", "attempt", "offer")})

    def _admit(self, prefix: _Prefix, data: dict[str, Any]) -> None:
        ref, record = data.get("manifest"), data["record"]
        self.science.check_manifest(ref, record)
        if ref in prefix.jobs or not natural(data.get("due")):
            raise ValueError("job already admitted or invalid original due")
        spec = record["spec"]
        job: dict[str, Any] = {"record": record, "due": data["due"], "attempt": None, "coverage": []}
        fields = {"manifest", "record", "due"}
        if spec["kind"] in RANK_KINDS:
            lo, hi = spec["domain"]
            job["cursor"] = lo
            if lo == hi:
                job["result"] = {"witness": None}
            rank_terms = {"sponsor", "credit_per_rank", "review_until", "expires"}
            if spec["kind"] == "counterexample" or rank_terms.intersection(data):
                fields |= rank_terms
                self._rank_terms(job, data, prefix.time)
        if spec["kind"] in PROOF_KINDS:
            fields |= {"sponsor", "rewards", "review_until", "reveal_at", "expires"}
            self._bounty_terms(job, data, spec, prefix.time)
        _keys(data, fields, "admission")
        prefix.jobs[ref] = job

    @staticmethod
    def _rank_terms(job: dict[str, Any], data: dict[str, Any], now: int) -> None:
        review_until, expires = data.get("review_until"), data.get("expires")
        if not natural(review_until) or not natural(expires) or not now < review_until < expires:
            raise ValueError("invalid rank bounty review and expiry window")
        sponsor, price = data.get("sponsor"), data.get("credit_per_rank")
        if not isinstance(sponsor, str) or not sponsor or not natural(price) or price == 0:
            raise ValueError("rank bounty requires a sponsor and a positive per-rank credit")
        lo, hi = job["record"]["spec"]["domain"]
        job["bounty"] = {"sponsor": sponsor, "review_until": review_until, "expires": expires,
                         "price": price, "reserve": (hi - lo) * price, "status": "review", "escrow": 0}

    @staticmethod
    def _bounty_terms(job: dict[str, Any], data: dict[str, Any], spec: dict[str, Any], now: int) -> None:
        deadline_fields = ("review_until", "reveal_at", "expires")
        review_until, reveal_at, expires = (data.get(key) for key in deadline_fields)
        if (not all(map(natural, (review_until, reveal_at, expires)))
                or not now < review_until < reveal_at < expires):
            raise ValueError("invalid review, commit or reveal window")
        rewards = data.get("rewards")
        slots = {"proof"} if spec["kind"] == "lean-proof" else spec["lemmas"].keys()
        if not isinstance(rewards, dict) or rewards.keys() != slots:
            raise ValueError("bounty rewards must cover exactly its proof slots")
        if any(not natural(value) or value == 0 for value in rewards.values()):
            raise ValueError("bounty rewards must be positive integer credits")
        sponsor = data.get("sponsor")
        if not isinstance(sponsor, str) or not sponsor:
            raise ValueError("invalid sponsor")
        job["bounty"] = {
            **{key: data[key] for key in deadline_fields}, "sponsor": sponsor, "rewards": rewards,
            "status": "review", "escrow": 0, "commitments": {}, "accepted": {},
        }

    def _rank(self, prefix: _Prefix, kind: str, ref: str, job: dict[str, Any], data: dict[str, Any]) -> None:
        spec = job["record"]["spec"]
        if spec["kind"] not in RANK_KINDS:
            raise ValueError("job requires an exact rank profile")
        if "result" in job:
            raise ValueError("manifest already covered")
        _, end = spec["domain"]
        bounty = job.get("bounty")
        if bounty is not None and (bounty["status"] != "funded" or prefix.time >= bounty["expires"]):
            raise ValueError("rank bounty must be funded and unexpired")
        if kind == "grant":
            prior = job["attempt"]
            if prior and "until" in prior and self._lease_is_current(prefix, prior):
                raise ValueError("managed lease remains live")
            optional = {"stop"}
            if bounty is not None:
                optional.add("worker")
            _keys(data, {"manifest"} | (data.keys() & optional), "grant")
            stop = data.get("stop", end)
            if not natural(stop) or not job["cursor"] < stop <= end:
                raise ValueError("invalid granted stop")
            job["attempt"] = {
                "id": canonical_hash(INTENT, {"head": prefix.head, "job": ref}),
                "epoch": prefix.epoch, "due": job["due"], "start": job["cursor"], "stop": stop,
            }
            if bounty is not None:
                worker = data.get("worker")
                if not isinstance(worker, str) or not worker:
                    raise ValueError("funded rank grant requires a worker")
                job["attempt"]["worker"] = worker
            return
        _keys(data, {"manifest", "attempt", "offer"}, "rank effect")
        attempt = job["attempt"]
        if attempt is None or attempt != data["attempt"] or attempt["epoch"] != prefix.epoch:
            raise ValueError("stale attempt")
        offer = self.science.verify_rank(ref, data["offer"], record=job["record"])
        if offer["start"] != job["cursor"] or offer["stop"] != attempt["stop"]:
            raise ValueError("gap, overlap or wrong granted interval")
        if (offer["checked_stop"] == attempt["stop"]) != (kind == "complete"):
            raise ValueError("checkpoint must be proper or completion must cover the granted suffix")
        job["coverage"].append(offer)
        job["cursor"] = offer["checked_stop"]
        job["attempt"] = None
        publication = {"manifest": ref, "piece": offer}
        if bounty is not None:
            amount = (offer["checked_stop"] - offer["start"]) * bounty["price"]
            if bounty["escrow"] < amount:
                raise ValueError("insufficient rank bounty escrow")
            bounty["escrow"] -= amount
            worker = attempt["worker"]
            prefix.credits[worker] = prefix.credits.get(worker, 0) + amount
            prefix.contributions[worker] = prefix.contributions.get(worker, 0) + amount
            publication["settlement"] = {"principal": worker, "amount": amount}
        if offer["checked_stop"] == end:
            witness = next((p["output"]["witness"] for p in job["coverage"] if p["output"]["witness"] is not None), None)
            job["result"] = {"witness": witness}
            publication["result"] = job["result"]
        self._emit(prefix, "science", publication, stable={"manifest": ref, "start": offer["start"]})

    def _bounty(self, prefix: _Prefix, kind: str, ref: str, job: dict[str, Any],
                data: dict[str, Any], *, new: bool) -> None:
        bounty = job.get("bounty")
        if bounty is None:
            raise ValueError("job has no proof bounty")
        now = data.get("now")
        if not natural(now) or now < prefix.time:
            raise ValueError("authority time regressed")
        prefix.time = now
        fields = {"manifest", "now"}
        if kind == "fund":
            _keys(data, fields, "funding")
            cutoff = bounty.get("reveal_at", bounty["expires"])
            if bounty["status"] != "review" or not bounty["review_until"] <= now < cutoff:
                raise ValueError("statement review must close before funding during the funding window")
            sponsor = bounty["sponsor"]
            total = bounty["reserve"] if "reserve" in bounty else sum(bounty["rewards"].values())
            if prefix.credits.get(sponsor, 0) < total:
                raise ValueError("insufficient sponsor credits")
            prefix.credits[sponsor] -= total
            bounty.update(status="funded", escrow=total)
        elif kind == "expire":
            _keys(data, fields, "expiry")
            if now < bounty["expires"] or bounty["status"] == "expired":
                raise ValueError("bounty cannot expire yet or was already closed")
            sponsor = bounty["sponsor"]
            prefix.credits[sponsor] = prefix.credits.get(sponsor, 0) + bounty["escrow"]
            bounty.update(escrow=0, status="expired")
        else:
            if "rewards" not in bounty:
                raise ValueError("job has no proof submission slots")
            fields.add("submission")
            if kind == "reveal":
                fields |= {"proof", "salt", "axioms"}
            _keys(data, fields, "proof submission")
            self._submission(prefix, kind, ref, job, bounty, data, new=new)

    def _submission(self, prefix: _Prefix, kind: str, ref: str, job: dict[str, Any],
                    bounty: dict[str, Any], data: dict[str, Any], *, new: bool) -> None:
        submission = data["submission"]
        verify_commitment(submission, ref)
        lemma = submission["lemma"]
        spec = job["record"]["spec"]
        if spec["kind"] == "lean-proof":
            if lemma is not None:
                raise ValueError("proof bounty has no lemma slot")
            slot, requires = "proof", []
        else:
            if not isinstance(lemma, str) or lemma not in spec["lemmas"]:
                raise ValueError("unknown lemma slot")
            slot, requires = lemma, spec["lemmas"][lemma]["requires"]
        who, digest, now = submission["principal"], submission["commitment"], data["now"]
        commitments = bounty["commitments"]
        if bounty["status"] != "funded":
            raise ValueError("proof bounty is not funded")
        if kind == "commit":
            if now >= bounty["reveal_at"]:
                raise ValueError("commit phase has closed")
            commitments[digest] = submission
            return
        if not bounty["reveal_at"] <= now < bounty["expires"] or commitments.get(digest) != submission:
            raise ValueError("reveal requires a prior authorized commitment")
        if slot in bounty["accepted"]:
            raise ValueError("proof slot already settled")
        if any(dependency not in bounty["accepted"] for dependency in requires):
            raise ValueError("missing accepted lemma prerequisite")
        check_opening(submission, data["proof"], data["salt"])
        if new:
            accepted = {name: item["proof"] for name, item in bounty["accepted"].items()}
            data["axioms"] = list(self.science.verify_proof(ref, data["proof"], lemma=lemma,
                                                           record=job["record"], accepted=accepted))
        statement = spec["statement"] if lemma is None else spec["lemmas"][lemma]["statement"]
        if not isinstance(data["axioms"], list) or not set(data["axioms"]) <= set(statement["axioms"]):
            raise ValueError("invalid journal axiom census")
        amount = bounty["rewards"][slot]
        if bounty["escrow"] < amount:
            raise ValueError("insufficient bounty escrow")
        bounty["escrow"] -= amount
        prefix.credits[who] = prefix.credits.get(who, 0) + amount
        prefix.contributions[who] = prefix.contributions.get(who, 0) + amount
        bounty["accepted"][slot] = {"principal": who, "proof": data["proof"], "axioms": data["axioms"]}
        self._emit(prefix, "award", {"manifest": ref, "slot": slot, "principal": who, "amount": amount},
                   stable={"manifest": ref, "slot": slot})

    def _emit(self, prefix: _Prefix, channel: str, data: dict[str, Any], *, stable: Any) -> str:
        key = canonical_hash(OUTBOX, {"scope": self._scope, "channel": channel, "key": stable})
        prefix.outbox.setdefault(key, {"channel": channel, "data": data, "delivered": False})
        return key

    def _receipt_value(self, prefix: _Prefix, kind: str, payload: dict[str, Any]) -> Any:
        if kind == "grant":
            return prefix.jobs[payload["manifest"]]["attempt"]
        if kind == "provider":
            return canonical_hash(OUTBOX, {"scope": self._scope, "channel": "provider", "key": payload})
        if kind == "lease_work":
            manifest = payload["selected"]
            job = prefix.jobs[manifest]
            return {"manifest": manifest, "attempt": job["attempt"], "record": job["record"]}
        if kind in {"checkpoint", "complete", "lease_result"}:
            job = prefix.jobs[payload["manifest"]]
            return job.get("result", payload["offer"]["output"])
        return None
