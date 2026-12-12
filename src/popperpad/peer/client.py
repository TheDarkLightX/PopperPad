"""Outbound signed commands, bounded directory lookups and unprivileged rechecks."""
from __future__ import annotations

import ipaddress
import secrets
import sqlite3
from dataclasses import asdict, dataclass
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from ..core.codec import canonical_json_bytes, sha256_bytes
from ..core.peer_codec import MAX_FRAME, decode, digest, reference, topic, uint
from ..core.peer_exchange import (
    COMMAND,
    MAX_ACTIVE,
    Selection,
    Terms,
    authenticate,
    inspect_order,
)
from ..core.peer_reader import SQUARES_CHECKER
from ..core.peer_receipt import Refused, packet, reply_value, validate_receipt
from ..core.rank import MANIFEST_FORMAT, RANK_CHECKER, _keys
from ..science import principal
from ..worker_service import MeteredExchange
from .content import PARTS, Bundle
from .discovery import ANNOUNCEMENT, MAX_LIFETIME, MAX_ROUTES, inspect
from .endpoint import utc
from .identity import sign
from .requests import Requests
from .transport import Address, Wire


def runtime_id() -> str:
    return sha256_bytes(Path(__file__).with_name("_kernel.py").read_bytes())


def science(key: Ed25519PrivateKey, issuer: str, spec: dict) -> dict:
    checker = SQUARES_CHECKER if spec.get("kind") == "two-squares" else RANK_CHECKER
    record = {"format": MANIFEST_FORMAT, "author": principal(key), "scope": issuer,
              "checker": checker, "spec": {**spec, "runtime": runtime_id()}}
    return sign(key, MANIFEST_FORMAT, record)


@dataclass(frozen=True, slots=True)
class Order:
    terms: Terms
    phase: str
    bundle: str | None


class Unconfirmed(RuntimeError):
    """A saved command is recoverable even if the connection was lost."""

    def __init__(self, request_id: str):
        self.request_id = request_id
        super().__init__("No confirmed reply. Retry the saved request with the same issuer.")


class Client:
    def __init__(self, address: Address, *, budget: int = 1 << 20, timeout: float = 10, clock=utc):
        self.address = address
        self.timeout = timeout
        self.clock = clock
        self._exchange = MeteredExchange(uint(budget), Wire(address, timeout))

    @property
    def remaining(self) -> int:
        return self._exchange.remaining

    def match(self, selector: Selection) -> Terms | None:
        value = self.call("match", **asdict(selector))
        _keys(value, {"order"}, "match reply")
        if value["order"] is None:
            return None
        cmd = authenticate(canonical_json_bytes(value["order"]), self.address.key)
        terms = inspect_order(cmd)
        if not selector.matches(terms) or not cmd.issued <= self.clock() < cmd.expires:
            raise ValueError("issuer returned an ineligible job")
        return terms

    def call(self, op: str, **args) -> dict:
        peer = self.address.key
        request = packet(peer, secrets.token_hex(32), op, args)
        return reply_value(request, self._exchange(peer, request))

    def prepare(self, key: Ed25519PrivateKey, action: str, body: dict, ttl: int = 120) -> bytes:
        now = self.clock()
        obj = {"domain": COMMAND, "issuer": self.address.key, "actor": principal(key),
               "nonce": secrets.token_hex(32), "action": action, "body": body,
               "issued": now, "expires": now + ttl}
        raw = canonical_json_bytes(sign(key, COMMAND, obj))
        cmd = authenticate(raw, self.address.key)
        if action == "post":
            inspect_order(cmd)
        return raw

    def submit(self, raw: bytes, *, save: Path | None = None, publication: bytes | None = None) -> dict:
        cmd = authenticate(raw, self.address.key)
        saved = Requests(save) if save is not None else None
        if saved is not None:
            saved.stage(cmd, publication)
        request = packet(cmd.issuer, secrets.token_hex(32), "command", {"command": decode(raw)})
        try:
            response = self._exchange(cmd.issuer, request)
            value = reply_value(request, response)
            receipt = validate_receipt(cmd, value, publication)
            if saved is not None:
                saved.confirm(cmd, publication, request["challenge"], response)
            return receipt
        except Refused as error:
            if saved is not None:
                saved.refuse(cmd, str(error))
            raise
        except (OSError, ValueError, KeyError, TypeError, sqlite3.Error) as error:
            if saved is None:
                raise
            raise Unconfirmed(cmd.binding) from error

    def order(self, job: str) -> Order:
        reply = self.call("order", job=reference(job))
        _keys(reply, {"order", "phase", "bundle"}, "order reply")
        cmd = authenticate(canonical_json_bytes(reply["order"]), self.address.key)
        if cmd.binding != job:
            raise ValueError("substituted order")
        phase = reply["phase"]
        if phase not in ("open", "leased", "running", "complete", "cancelled", "expired"):
            raise ValueError("invalid order phase")
        root = reply["bundle"]
        if phase == "complete":
            reference(root)
        elif root is not None:
            raise ValueError("unexpected bundle")
        return Order(inspect_order(cmd), phase, root)

    def catalog(self, name: str) -> tuple[Terms, ...]:
        """Only signed orders at one issuer. Fail if a requested job disappeared."""
        jobs, _ = self.lookup(name)
        offers = []
        for start in range(0, len(jobs), 6):
            batch = jobs[start:start + 6]
            reply = self.call("offers", topic=name, jobs=list(batch))
            _keys(reply, {"orders"}, "orders")
            records = reply["orders"]
            if type(records) is not list or len(records) != len(batch):
                raise ValueError("changed job list")
            for job, record in zip(batch, records):
                cmd = authenticate(canonical_json_bytes(record), self.address.key)
                if cmd.binding != job:
                    raise ValueError("substituted order")
                terms = inspect_order(cmd)
                if terms.topic != name:
                    raise ValueError("substituted topic")
                offers.append(terms)
        return tuple(offers)

    def fallback(self, root: str, alternatives: tuple[Address, ...]) -> tuple[Bundle, Address]:
        """Only an explicit operator pin may supply a replacement. Share one budget."""
        reference(root)
        peers = (self.address, *alternatives)
        if len(peers) > 4 or len(set(peers)) != len(peers):
            raise ValueError("provide one to four distinct links")
        for i, address in enumerate(peers):
            req = packet(address.key, secrets.token_hex(32), "bundle", {"root": root})
            try:
                reply = self._exchange.bounded_call(
                    address.key, req, wire=Wire(address, self.timeout),
                    maximum=min(MAX_FRAME + 512, self.remaining // (len(peers) - i)),
                )
                return Bundle.checked(root, reply_value(req, reply)), address
            except (OSError, ValueError, TypeError, KeyError):
                continue
        raise ValueError("no listed holder supplied the checked bundle within budget")

    def fetch(self, root: str, *, reverse: bool = False) -> Bundle:
        reference(root)
        if not reverse:
            try:
                return Bundle.checked(root, self.call("bundle", root=root))
            except Refused as error:
                if str(error) != "unknown operation":
                    raise
        names = reversed(PARTS) if reverse else PARTS
        parts = {name: self.call("fetch", root=root, part=name) for name in names}
        return Bundle.checked(root, parts)

    def result(self, job: str) -> Bundle:
        order = self.order(job)
        if not order.bundle:
            raise ValueError("order is " + order.phase)
        bundle = self.fetch(order.bundle)
        if (bundle.citation.claim != order.terms.problem.claim
                or decode(bundle.manifest)["bundle_id"] != job[7:]):
            raise ValueError("result not bound to requested order")
        return bundle

    def announce(self, key, name: str, address: Address, sequence: int) -> dict:
        now = self.clock()
        body = {"domain": ANNOUNCEMENT, "entry": self.address.key, "holder": principal(key),
                "link": str(address), "topic": topic(name), "seq": sequence,
                "issued": now, "expires": now + MAX_LIFETIME}
        record = sign(key, ANNOUNCEMENT, body)
        inspect(record, self.address.key, name, now)
        reply = self.call("announce", record=record)
        if reply != {"announced": digest(record)}:
            raise ValueError("announcement mismatch")
        return reply

    def expired(self, limit: int) -> tuple[str, ...]:
        reply = self.call("expired", limit=uint(limit, MAX_ACTIVE, 1))
        _keys(reply, {"jobs"}, "expired reply")
        jobs = reply["jobs"]
        if type(jobs) is not list or len(jobs) > limit:
            raise ValueError("expired list exceeds limit")
        refs = tuple(reference(job) for job in jobs)
        if len(set(refs)) != len(refs):
            raise ValueError("duplicate expired job")
        return refs

    def lookup(self, name: str) -> tuple[tuple[str, ...], list]:
        return self._lookup(self.call("lookup", topic=topic(name)))

    def follow(self, address: Address, name: str, remaining_routes: int) -> tuple[str, ...]:
        # Leave room for subsequent peers even if this connection is interrupted.
        maximum = min(MAX_FRAME + 512, self.remaining // uint(remaining_routes, MAX_ROUTES, 1))
        request = packet(address.key, secrets.token_hex(32), "lookup", {"topic": topic(name)})
        response = self._exchange.bounded_call(address.key, request, wire=Wire(address, self.timeout),
                                               maximum=maximum)
        return self._lookup(reply_value(request, response))[0]

    @staticmethod
    def _lookup(reply: dict) -> tuple[tuple[str, ...], list]:
        _keys(reply, {"jobs", "routes"}, "lookup reply")
        jobs, routes = reply["jobs"], reply["routes"]
        if (type(jobs) is not list or len(jobs) > MAX_ACTIVE or type(routes) is not list
                or len(routes) > MAX_ROUTES):
            raise ValueError("lookup exceeds limits")
        refs = tuple(reference(job) for job in jobs)
        if len(set(refs)) != len(refs):
            raise ValueError("duplicate job")
        return refs, routes


@dataclass(frozen=True, slots=True)
class Search:
    offers: tuple[tuple[Address, str], ...]
    missed: int


def discover(entry: Client, name: str, *, network: str | None = None) -> Search:
    """One hop only. Follow signed introductions solely within a local operator's allowlist."""
    jobs, routes = entry.lookup(name)
    found = [(entry.address, job) for job in jobs]
    allowed = ipaddress.ip_network(network or entry.address.host)
    seen = {entry.address.key}
    missed = 0
    for index, record in enumerate(routes):
        try:
            address = inspect(record, entry.address.key, name, entry.clock())
            if address.key in seen or ipaddress.ip_address(address.host) not in allowed:
                raise ValueError("outside lookup policy")
            seen.add(address.key)
            offers = entry.follow(address, name, len(routes) - index)
            found.extend((address, job) for job in offers)
        except (ValueError, OSError, KeyError, TypeError):
            missed += 1
    return Search(tuple(found), missed)
