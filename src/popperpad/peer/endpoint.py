"""The only network-facing operations. No request can name a path or program."""
from __future__ import annotations

import sqlite3
import time
from pathlib import Path

from ..authority import Unavailable
from ..core.codec import canonical_json_bytes
from ..core.peer_codec import decode, digest, principal_id, reference
from ..core.peer_exchange import Selection
from ..core.peer_receipt import REPLY, REQUEST
from ..core.rank import _keys
from ..science import principal
from .content import PARTS, Bundle, cached
from .discovery import Directory
from .identity import journal, service_key, sign


def utc() -> int:
    return int(time.time())


class Endpoint:
    def __init__(self, home: Path, routes=(), clock=utc, *, expected_head: str | None = None):
        self.home, self.clock = home, clock
        self._key = service_key(home)
        self.key_id = principal(self._key)
        self.book = journal(home, clock)
        self.directory = Directory(home, self.key_id, routes)
        self._writer = self.book.takeover("peer", expected_tail=expected_head)

    def handle(self, packet: dict) -> dict:
        _keys(packet, {"domain", "endpoint", "challenge", "op", "args"}, "packet")
        principal_id(packet["challenge"])
        if packet["domain"] != REQUEST or packet["endpoint"] != self.key_id:
            raise ValueError("wrong endpoint")
        try:
            result = self._dispatch(packet["op"], packet["args"])
            error = None
        except (KeyError, TypeError, OverflowError):
            result, error = None, "invalid request"
        except ValueError as exc:
            result, error = None, str(exc)[:120]
        except FileNotFoundError:
            result, error = None, "content unavailable"
        except (Unavailable, OSError, sqlite3.Error):
            result, error = None, "storage unavailable"
        return sign(self._key, REPLY, {"domain": REPLY, "endpoint": self.key_id,
                    "request": digest(packet), "error": error, "value": result})

    def _dispatch(self, op: str, args: dict) -> dict:
        if op == "command":
            _keys(args, {"command"}, "command")
            receipt = self.book.submit(self._writer, canonical_json_bytes(args["command"]))
            return {"head": receipt.head, "receipt": receipt.value}
        if op == "current":
            _keys(args, {"job", "attempt"}, "live check")
            return {"current": self.book.current(args["job"], args["attempt"])}
        if op == "match":
            match = self.book.select(Selection.parse(args))
            return {"order": decode(match.raw) if match else None}
        if op == "expired":
            _keys(args, {"limit"}, "expired request")
            return {"jobs": list(self.book.expired(args["limit"]))}
        if op == "lookup":
            _keys(args, {"topic"}, "lookup")
            name = args["topic"]
            return {"jobs": list(self.book.lookup(name)), "routes": self.directory.find(name, self.clock())}
        if op == "announce":
            _keys(args, {"record"}, "announce")
            self.directory.publish(args["record"], self.clock())
            return {"announced": digest(args["record"])}
        if op == "order":
            _keys(args, {"job"}, "order")
            deal = self.book.read_order(reference(args["job"]))
            root = None
            if deal.phase == "complete":
                bundle = Bundle.from_order(deal)
                root = bundle.citation.bundle
                try:
                    cached(self.home, root)
                except (FileNotFoundError, ValueError):
                    bundle.mirror(self.home)
            return {"order": decode(deal.terms.order.raw), "phase": deal.phase, "bundle": root}
        if op == "offers":
            _keys(args, {"topic", "jobs"}, "offers")
            return {"orders": self.book.offers(args["topic"], args["jobs"])}
        if op == "bundle":
            _keys(args, {"root"}, "bundle")
            return cached(self.home, args["root"]).parts()
        if op == "fetch":
            _keys(args, {"root", "part"}, "fetch")
            if args["part"] not in PARTS:
                raise ValueError("unknown part")
            return cached(self.home, args["root"]).parts()[args["part"]]
        raise ValueError("unknown operation")
