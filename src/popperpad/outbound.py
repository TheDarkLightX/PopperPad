"""Versioned, signed pull and receipt handlers for enrolled outbound workers."""
from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Callable

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from .authority import Authority, Receipt, Writer
from .core.codec import canonical_hash
from .science import _authenticated, _keys, _reference, _signed, natural, principal

WORK_PROTOCOL = "popperpad/outbound-work/1"
WORK_REPLY = "popperpad/outbound-receipt/1"
WORK_INTENT = "popperpad/outbound-intent/1"
WORK_CAPABILITY = "popperpad/outbound-capability/1"


@dataclass(frozen=True)
class Capability:
    worker: str
    manifests: frozenset[str]
    runtime: str
    expires: int
    lease_ticks: int

    def __post_init__(self):
        object.__setattr__(self, "manifests", frozenset(self.manifests))
        if (not self.worker or not _reference(self.runtime) or not all(map(_reference, self.manifests))
                or not natural(self.expires) or not natural(self.lease_ticks) or not self.lease_ticks):
            raise ValueError("invalid worker capability")

    def binding(self, scope: str, enrollment: str) -> str:
        return canonical_hash(WORK_CAPABILITY, {
            "scope": scope, "enrollment": enrollment, "worker": self.worker,
            "manifests": sorted(self.manifests), "runtime": self.runtime,
            "expires": self.expires, "lease_ticks": self.lease_ticks,
        })


class WorkEndpoint:
    """Handle authenticated work requests. The transport must pin the remote before sending."""

    def __init__(self, authority: Authority, writer: Writer, key: Ed25519PrivateKey,
                 enrollments: dict[str, Capability], clock: Callable[[], int]):
        self._authority, self._writer, self._key = authority, writer, key
        self._scope = authority.science.scope
        self._enrollments, self._clock = dict(enrollments), clock

    def handle(self, expected_peer: str, request: dict[str, Any]) -> dict[str, Any]:
        peer = principal(self._key)
        if expected_peer != peer:
            raise PermissionError("unpinned work endpoint")
        _keys(request, {"version", "endpoint", "scope", "enrollment", "worker", "id",
                        "action", "body", "signature"}, "work request")
        if (request["version"] != WORK_PROTOCOL or request["scope"] != self._scope
                or request["endpoint"] != peer):
            raise PermissionError("unsupported work endpoint version or scope")
        enrollment = request["enrollment"]
        capability = self._enrollments.get(enrollment) if isinstance(enrollment, str) else None
        if capability is None or request["worker"] != capability.worker:
            raise PermissionError("worker capability refused")
        try:
            _authenticated(WORK_PROTOCOL, request, "worker")
        except ValueError as error:
            raise PermissionError("worker capability requires a matching signature") from error
        action, body = request["action"], request["body"]
        if not isinstance(body, dict):
            raise ValueError("invalid work request body")
        now = self._clock()
        if not natural(now) or now >= capability.expires:
            raise PermissionError("expired or unavailable worker capability")
        cap = capability.binding(self._scope, enrollment)
        request_id = request["id"]
        if not isinstance(request_id, str) or not request_id:
            raise ValueError("work request id required")
        fingerprint = canonical_hash(WORK_PROTOCOL, request)
        if action == "receipt":
            _keys(body, {"for_id"}, "receipt query")
            if not isinstance(body["for_id"], str) or not body["for_id"]:
                raise ValueError("original work request id required")
            request_id = body["for_id"]
        elif action == "pull":
            _keys(body, {"manifest"} if "manifest" in body else set(), "work pull")
        elif action in ("checkpoint", "complete"):
            _keys(body, {"manifest", "attempt", "offer"}, "work result")
        else:
            raise ValueError("unknown outbound work operation")
        if "manifest" in body and (not isinstance(body["manifest"], str)
                                   or body["manifest"] not in capability.manifests):
            raise PermissionError("job outside worker capability")
        intent = canonical_hash(WORK_INTENT, {"capability": cap, "id": request_id})
        head, committed_time, previous = self._authority.work_request(intent)
        if now < committed_time:
            raise PermissionError("worker capability clock is behind authority time")
        if action == "receipt":
            return self._reply(peer, fingerprint, previous[1] if previous else None)
        if previous is not None:
            if previous[0] != fingerprint:
                raise ValueError("work request id reused with different input")
            return self._reply(peer, fingerprint, previous[1])
        common = {"now": now, "binding": fingerprint, "capability": cap, "worker": capability.worker}
        if action == "pull":
            explicit = "manifest" in body
            refs = [body["manifest"]] if explicit else sorted(capability.manifests)
            receipt = self._authority.change(self._writer, head, intent, "lease_work", **common,
                                             candidates=refs, queue=not explicit, runtime=capability.runtime,
                                             until=min(now + capability.lease_ticks, capability.expires))
        else:
            receipt = self._authority.change(self._writer, head, intent, "lease_result", **common,
                                             result_kind=action, **body)
        return self._reply(peer, fingerprint, receipt)

    def _reply(self, peer: str, fingerprint: str, receipt: Receipt | None) -> dict[str, Any]:
        reply = {"endpoint": peer, "request": fingerprint,
                 "receipt": None if receipt is None else {"head": receipt.head, "value": receipt.value}}
        return {**reply, "signature": self._key.sign(_signed(WORK_REPLY, reply)).hex()}


class WorkClient:
    """An outbound-only worker. The exchange port authenticates the pin before transmittal."""

    def __init__(self, scope: str, key: Ed25519PrivateKey, enrollment: str, endpoint: str,
                 exchange: Callable[[str, dict[str, Any]], dict[str, Any]]):
        self._scope, self._key, self._enrollment = scope, key, enrollment
        self._endpoint, self._exchange = endpoint, exchange

    def ask(self, action: str, request_id: str, **body: Any) -> Receipt | None:
        request = {"version": WORK_PROTOCOL, "endpoint": self._endpoint, "scope": self._scope,
                   "enrollment": self._enrollment, "worker": principal(self._key), "id": request_id,
                   "action": action, "body": body}
        request["signature"] = self._key.sign(_signed(WORK_PROTOCOL, request)).hex()
        reply = self._exchange(self._endpoint, request)
        _keys(reply, {"endpoint", "request", "receipt", "signature"}, "work receipt")
        if reply["endpoint"] != self._endpoint or reply["request"] != canonical_hash(WORK_PROTOCOL, request):
            raise PermissionError("receipt does not match the pinned endpoint or request")
        try:
            _authenticated(WORK_REPLY, reply, "endpoint")
        except ValueError as error:
            raise PermissionError("invalid endpoint receipt signature") from error
        record = reply["receipt"]
        if record is None:
            return None
        _keys(record, {"head", "value"}, "work receipt payload")
        if not _reference(record["head"]):
            raise ValueError("invalid work receipt head")
        return Receipt(record["head"], record["value"])
