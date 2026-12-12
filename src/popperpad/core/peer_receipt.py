"""Verify issuer acknowledgements. A stored acknowledgement grants no current authority."""
from __future__ import annotations

from .codec import canonical_json_bytes
from .peer_codec import decode, digest, principal_id, reference, signed, uint
from .peer_exchange import MODES, Command, authenticate, inspect_order
from .peer_reader import check_answer
from .rank import _keys

REQUEST = "popperpad/peer-request/1"
REPLY = "popperpad/peer-reply/1"
ACK = "popperpad/peer-acknowledgement/1"


class Refused(ValueError):
    """An attributable negative response to an exact request."""


def packet(peer: str, challenge: str, op: str, args: dict) -> dict:
    return {"domain": REQUEST, "endpoint": peer, "challenge": principal_id(challenge),
            "op": op, "args": args}


def reply_value(request: dict, response: dict) -> dict:
    signed(response, REPLY, {"request", "value", "error"}, "endpoint", request["endpoint"])
    if response["request"] != digest(request):
        raise ValueError("unrelated reply")
    error = response["error"]
    if error is not None:
        if type(error) is not str or response["value"] is not None or len(error) > 120:
            raise ValueError("invalid refusal")
        raise Refused(error)
    if type(response["value"]) is not dict:
        raise ValueError("missing reply")
    return response["value"]


def validate_receipt(cmd: Command, value: dict, publication: bytes | None = None) -> dict:
    """Check the exact subject and response shape before displaying or saving a receipt."""
    _keys(value, {"head", "receipt"}, "command reply")
    reference(value["head"])
    record = value["receipt"]
    action, body = cmd.action, cmd.body()
    if action == "account":
        _keys(record, {"credit", "owe", "owed", "role"}, "balance")
        for name in ("credit", "owe", "owed"):
            uint(record[name])
        if (record["owe"] and record["owed"]) or record["role"] not in ("none", "worker", "requester", "both"):
            raise ValueError("invalid account reply")
        return record
    if action in ("role", "allocate"):
        expected = body
    elif action in ("post", "release", "expire", "cancel"):
        phase = {"expire": "expired", "cancel": "cancelled"}.get(action, "open")
        expected = {"job": cmd.job, "phase": phase}
    else:
        if type(record) is not dict:
            raise ValueError("missing command receipt")
        attempt = reference(record.get("attempt")) if action == "claim" else reference(body["attempt"])
        expected = {"job": cmd.job, "worker": cmd.actor, "attempt": attempt}
        if action == "claim":
            expected.update(phase="leased", epoch=uint(record.get("epoch"), minimum=1),
                            consent=cmd.binding, expires=uint(record.get("expires"), minimum=1))
        elif action == "start":
            expected.update(phase="running", consent=reference(record.get("consent")),
                            expires=uint(record.get("expires"), minimum=1))
        elif action == "finish":
            amount, mode = uint(record.get("amount")), record.get("mode")
            if mode not in MODES or (mode == "gift") != (amount == 0):
                raise ValueError("unexpected exchange mode")
            if publication is not None:
                terms = inspect_order(authenticate(publication, cmd.issuer))
                if (terms.order.binding != cmd.job or terms.order.actor == cmd.actor
                        or terms.worker not in (None, cmd.actor) or terms.mode != mode or terms.amount != amount):
                    raise ValueError("settlement differs from signed terms")
                check_answer(terms.problem, terms.order.body()["record"], body["answer"])
            expected.update(phase="complete", answer=digest(body["answer"]), mode=mode, amount=amount)
        else:
            raise ValueError("unexpected action")
    if canonical_json_bytes(expected) != canonical_json_bytes(record):
        raise ValueError("receipt does not match signed request")
    return record


def check_ack(raw: bytes, issuer: str, request_id: str) -> dict:
    """Reconstruct the exact challenge and check both signatures without opening a key."""
    doc = decode(raw)
    _keys(doc, {"format", "command", "publication", "challenge", "reply"}, "acknowledgement")
    cmd = authenticate(canonical_json_bytes(doc["command"]), issuer)
    if doc["format"] != ACK or cmd.binding != reference(request_id) or cmd.action == "account":
        raise ValueError("unrequested acknowledgement")
    request = packet(issuer, doc["challenge"], "command", {"command": doc["command"]})
    value = reply_value(request, doc["reply"])
    if (doc["publication"] is not None) != (cmd.action == "finish"):
        raise ValueError("a completion needs exactly one signed order")
    publication = canonical_json_bytes(doc["publication"]) if cmd.action == "finish" else None
    receipt = validate_receipt(cmd, value, publication)
    return {"issuer": issuer, "actor": cmd.actor, "action": cmd.action, "request": cmd.binding,
            "head": value["head"], "receipt": receipt}
