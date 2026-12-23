"""Post signed market events to a pad and read every bounty back from its log."""
from __future__ import annotations

import os
import time
from collections.abc import Iterable, Mapping
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import (
    Encoding,
    NoEncryption,
    PrivateFormat,
    PublicFormat,
    load_pem_private_key,
)

from .core.codec import canonical_json_bytes, sha256_bytes
from .core.market_events import (
    Bounty,
    BountyHistory,
    MarketEvent,
    RecordedEvent,
    apply_market_event,
    event_json,
    event_signing_bytes,
    parse_bounty,
    parse_market_event,
    replay_bounty,
    verdict_signing_bytes,
    verdict_statement,
)
from .core.result import CommittedFailure, Reject
from .core.values import FrozenDict, freeze_json, thaw_json
from .core.verifier import ed25519_verifier_ref
from .pad import PopperPad
from .refs import ValidationError, require
from .schemas import (
    SCHEMA_CONTEXT_V1,
    SCHEMA_EVIDENCE_V1,
    SCHEMA_HYPOTHESIS_V1,
    SCHEMA_MARKET_BOUNTY_V1,
    SCHEMA_MARKET_EVENT_V1,
    SCHEMA_RECIPE_V1,
)


@dataclass(frozen=True, slots=True)
class _Recorded:
    """The market objects in the log, in log order, and the schema of everything stored there."""

    bounties: dict[str, Bounty]
    events: tuple[RecordedEvent, ...]
    schemas: dict[str, str]

    def require(self, refs: Iterable[str], schema: str | None = None) -> None:
        """Every ref must be stored in this pad, and be an object of ``schema`` if one is given."""

        for ref in refs:
            require(ref in self.schemas, f"{ref} is not in this pad")
            require(schema is None or self.schemas[ref] == schema, f"{ref} is not a {schema} object")

    def history(self, bounty_ref: str) -> BountyHistory:
        require(bounty_ref in self.bounties, f"no bounty {bounty_ref} in this pad")
        return replay_bounty(bounty_ref, self.bounties[bounty_ref], self.events)


@dataclass(frozen=True, slots=True)
class PostedEvent:
    event_ref: str
    record_hash: str
    history: BountyHistory
    failure_code: str | None


class MarketKey:
    """An Ed25519 key. The account it controls is named by a hash of its public half."""

    def __init__(self, private: Ed25519PrivateKey):
        self._private = private
        self.public_bytes = private.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
        self.ref = ed25519_verifier_ref(self.public_bytes)

    @classmethod
    def create(cls, path: Path) -> MarketKey:
        """Write a new key that only its owner can read. An existing file is never replaced."""

        private = Ed25519PrivateKey.generate()
        pem = private.private_bytes(Encoding.PEM, PrivateFormat.PKCS8, NoEncryption())
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(descriptor, "wb") as handle:
            handle.write(pem)
        return cls(private)

    @classmethod
    def load(cls, path: Path) -> MarketKey:
        private = load_pem_private_key(path.read_bytes(), password=None)
        if not isinstance(private, Ed25519PrivateKey):
            raise ValidationError(f"{path} does not hold an Ed25519 key")
        return cls(private)

    def sign(self, message: bytes) -> bytes:
        return self._private.sign(message)


class Market:
    """The bounties recorded in one pad."""

    def __init__(self, pad: PopperPad):
        self.pad = pad

    def histories(self) -> dict[str, BountyHistory]:
        """Every bounty's history, in the order the bounties were recorded."""

        recorded = self._recorded()
        return {ref: recorded.history(ref) for ref in recorded.bounties}

    def history(self, bounty_ref: str) -> BountyHistory:
        return self._recorded().history(bounty_ref)

    def open(self, terms: Mapping[str, Any], key: MarketKey, *, now: int | None = None) -> PostedEvent:
        """Record a bounty and its first event together, so an unsigned offer is never published."""

        head = self.pad.log.head()
        bounty = parse_bounty(terms)
        if isinstance(bounty, Reject):
            raise _refusal(bounty)
        recorded = self._recorded()
        recorded.require((bounty.terms.claim_ref,), SCHEMA_HYPOTHESIS_V1)
        recorded.require(sorted(bounty.terms.accepted_recipe_refs), SCHEMA_RECIPE_V1)
        if bounty.terms.context_ref is not None:
            recorded.require((bounty.terms.context_ref,), SCHEMA_CONTEXT_V1)
        bounty_ref = _ref_of(terms)
        require(bounty_ref not in recorded.bounties, f"bounty {bounty_ref} is already in this pad")
        history = replay_bounty(bounty_ref, bounty, ())
        return self._post(history, {"kind": "open"}, key, now, head, new_bounty=terms)

    def post(
        self, bounty_ref: str, action: Mapping[str, Any], key: MarketKey, *, now: int | None = None
    ) -> PostedEvent:
        """Sign ``action`` as the bounty's next event and record it if the rules accept it."""

        head = self.pad.log.head()
        recorded = self._recorded()
        recorded.require(action.get("evidence_refs", ()), SCHEMA_EVIDENCE_V1)
        recorded.require(action.get("artifact_refs", ()))
        return self._post(recorded.history(bounty_ref), action, key, now, head)

    def _post(
        self,
        history: BountyHistory,
        action: Mapping[str, Any],
        key: MarketKey,
        now: int | None,
        expected_head: str,
        new_bounty: Mapping[str, Any] | None = None,
    ) -> PostedEvent:
        book = history.book
        if action["kind"] in ("verify", "resolve"):
            statement = verdict_statement(book, action)
            require(statement is not None, "the bounty has no such entry")
            assert statement is not None
            action = {**action, "receipt_signature_hex": key.sign(verdict_signing_bytes(statement)).hex()}
        frozen = freeze_json(action)
        assert isinstance(frozen, FrozenDict)
        unsigned = MarketEvent(
            bounty_ref=book.bounty_ref,
            previous_ref=book.head_ref,
            occurred_at=int(time.time()) if now is None else now,
            action=frozen,
            signer_key=key.public_bytes,
        )
        raw = thaw_json(event_json(unsigned, key.sign(event_signing_bytes(unsigned))))
        event = parse_market_event(raw)
        if isinstance(event, Reject):
            raise _refusal(event)
        event_ref = _ref_of(raw)
        decision = apply_market_event(book, event_ref, event)
        if isinstance(decision, Reject):
            raise _refusal(decision)
        committed = self.pad.commit_values(
            objects=(raw,) if new_bounty is None else (new_bounty, raw),
            outbox=tuple(
                (
                    "market_effect",
                    {
                        "asset": book.bounty.asset,
                        "bounty_ref": book.bounty_ref,
                        "event_ref": event_ref,
                        **thaw_json(effect.as_json()),
                    },
                )
                for effect in decision.effects
            ),
            policy_version="popperpad-market-policy/v1",
            expected_head=expected_head,
        )
        return PostedEvent(
            event_ref=event_ref,
            record_hash=committed.record_hash,
            history=BountyHistory(decision.next_state, (*history.applied, event_ref), history.refused),
            failure_code=decision.code if isinstance(decision, CommittedFailure) else None,
        )

    def _recorded(self) -> _Recorded:
        bounties: dict[str, Bounty] = {}
        events: list[RecordedEvent] = []
        schemas: dict[str, str] = {}
        for record in self.pad.log.iter_records():
            ref, schema = record.get("obj_ref") or record.get("blob_ref"), str(record.get("obj_schema", ""))
            if not isinstance(ref, str) or ref in schemas:
                continue
            schemas[ref] = schema
            if schema not in (SCHEMA_MARKET_BOUNTY_V1, SCHEMA_MARKET_EVENT_V1):
                continue
            raw = self.pad.get_object(ref)
            parsed = parse_bounty(raw) if schema == SCHEMA_MARKET_BOUNTY_V1 else parse_market_event(raw)
            if isinstance(parsed, Bounty):
                bounties[ref] = parsed
            elif isinstance(parsed, MarketEvent):
                events.append(RecordedEvent(ref, parsed, _epoch_seconds(str(record["created_at"]))))
            else:
                raise ValidationError(f"{ref}: {parsed.code}: {thaw_json(parsed.details)['reason']}")
        return _Recorded(bounties, tuple(events), schemas)


def _epoch_seconds(created_at: str) -> int:
    """A log record's time. One that cannot be read is before every event, so none of them count."""

    try:
        return int(datetime.strptime(created_at, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc).timestamp())
    except ValueError:
        return -1


def _ref_of(raw: Mapping[str, Any]) -> str:
    return sha256_bytes(canonical_json_bytes(raw))


def _refusal(reject: Reject) -> ValidationError:
    details = thaw_json(reject.details)
    return ValidationError(f"{reject.code}: {', '.join(str(details[name]) for name in sorted(details))}")
