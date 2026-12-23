"""Bounties in a pad: what signers post, what other records bring, and what a reader finds.

The steps are those of ``modules.pad``, and the ones that ``Session`` adds here.
"""

from __future__ import annotations

import random
import tempfile
from collections.abc import Iterator
from datetime import datetime
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import popperpad.market_book
from modules import market_events as events
from modules import pad
from modules.market_events import ALICE, BOB, BOUNTY, KEYS, MOVES, PUBLIC_KEYS, SPONSOR, Raw, outcome, raw_event
from modules.pad import BASE, C, E, H, R, file_of, ref_of
from popperpad.canonical import canonical_json_bytes
from popperpad.core.market_events import open_book, parse_bounty
from popperpad.core.values import MAX_TIME_S
from popperpad.keys import SigningKey
from popperpad.market_book import Market, _epoch_seconds
from popperpad.schemas import LOG_SCHEMA_V1, SCHEMA_MARKET_BOUNTY_V1, SCHEMA_MARKET_EVENT_V1


class Session(pad.Session):
    def __init__(self, root: Path) -> None:
        super().__init__(root)
        popperpad.market_book.time = SimpleNamespace(time=lambda: _epoch_seconds(self.now()))

    def open_bounty(self, terms: Any, signer: int, now: int | None) -> Any:
        return _posted(Market(self.pad).open(terms, SigningKey(KEYS[signer]), now=now))

    def post(self, bounty_ref: str, action: Any, signer: int, now: int | None) -> Any:
        return _posted(Market(self.pad).post(bounty_ref, action, SigningKey(KEYS[signer]), now=now))

    def market(self) -> Any:
        found = Market(self.pad).recorded()
        return {
            "bounties": [[ref, outcome(found.history(ref)), list(found.untried(ref))] for ref in found.bounties],
            "events": {ref: [[it.event_ref, it.recorded_at] for it in found.events[ref]] for ref in sorted(found.events)},
            "bounty_of": dict(sorted(found.bounty_of.items())),
            "unreadable": dict(sorted(found.unreadable.items())),
            "schemas": dict(sorted(found.schemas.items())),
            "do_not_count": [ref for ref in sorted(found.schemas) if not found.counts(ref)],
        }

    def history(self, bounty_ref: str) -> Any:
        return outcome(Market(self.pad).history(bounty_ref))

    def untried(self, bounty_ref: str) -> Any:
        return list(Market(self.pad).recorded().untried(bounty_ref))


def _posted(posted: Any) -> Any:
    return [posted.event_ref, posted.record_hash, posted.failure_code, outcome(posted.history)]


def run(steps: list[list[Any]]) -> list[dict[str, Any]]:
    usual = popperpad.market_book.time
    try:
        return pad.run(steps, Session)
    finally:
        popperpad.market_book.time = usual


CALLS = {"epoch_seconds": _epoch_seconds, "run": run}


def _with(terms: Raw, **changed: Any) -> Raw:
    return {**terms, "terms": {**terms["terms"], **changed}}


TERMS = _with(BOUNTY, claim_ref=H[0], accepted_recipe_refs=sorted(R[:2]), context_ref=C)
OFFER, LOST = ref_of(TERMS), ref_of("lost")
OPEN = ["open_bounty", TERMS, SPONSOR, 1]
START = [["init"], ["commit", {"objects": BASE}]]
RECORDED_AT = "1970-01-01T00:{:02}:{:02}Z".format


def _here(action: Raw) -> Raw:
    """The action with a recipe and evidence that the pad has."""
    known = {"recipe_ref": R[0], "evidence_refs": [E[0]]}
    return {**action, **{name: value for name, value in known.items() if name in action}}


def _post(action: Raw | str, signer: int, now: int | None) -> list[Any]:
    return ["post", OFFER, {"kind": action} if isinstance(action, str) else _here(action), signer, now]


def _moves(*names: str) -> list[list[Any]]:
    return [_post(MOVES[name]["action"], _signer(MOVES[name]), MOVES[name]["occurred_at"]) for name in names]


def _signer(move: Raw) -> int:
    return PUBLIC_KEYS.index(bytes.fromhex(move["signer_key_hex"]))


def _event(book: Any, move: Raw) -> Raw:
    return raw_event(book, {**move, "action": _here(move["action"])})


def _record(value: Raw, created_at: str, **other: Any) -> list[list[Any]]:
    """An object that no check stands in front of, and a log record that names it."""
    record = {"schema": LOG_SCHEMA_V1, "op": "add_object", "created_at": created_at, "obj_schema": value["schema"] if value else None}
    return [["store", value], ["append", {**record, "obj_ref": ref_of(value), **other}]]


def _stories() -> Iterator[list[list[Any]]]:
    submit, look = MOVES["submit s1"]["action"], [["market"], ["records"]]
    opened, dispute = [*START, OPEN], MOVES["dispute s1"]["action"]
    yield [*opened, *_moves("submit s1", "submit s2", "accept s1", "accept s2", "dispute s1", "uphold c1", "advance"),
           *_moves("settle"), ["pending"], ["open"], *look]  # fmt: skip
    yield [*opened, *_moves("submit s1", "refuse s1", "advance"), ["pending"], *look]
    yield [*opened, *_moves("cancel", "cancel", "submit s1"), ["market"], OPEN]
    # The time is that of the pad, unless the signer names one that has passed.
    late = 1_767_225_600
    # Someone else writes to the pad between reading it and recording the event.
    yield [*START, ["visitor", "00"], OPEN, OPEN, ["visitor", "01"], *_moves("submit s1", "submit s1"), ["market"], ["records"]]
    yield [*START, OPEN[:3] + [None], _post("cancel", SPONSOR, None), ["market"], ["records"]]
    this_year = _with(TERMS, deadline_epoch_s=late + 3_600)
    here = ref_of(this_year)
    yield [*START, ["open_bounty", this_year, SPONSOR, None], ["post", here, _here(submit), ALICE, None],
           ["post", here, MOVES["accept s1"]["action"], _signer(MOVES["accept s1"]), None], ["market"], ["records"]]  # fmt: skip
    yield [*opened, *(_post("advance", BOB, late + seconds) for seconds in (5, 4, 6, 6)), ["market"]]
    yield [*opened, _post("advance", BOB, MAX_TIME_S), *_moves("submit s1"), _post(MOVES["submit s2"]["action"], BOB, 4)]
    # What a post names must be in the pad, and be what it is said to be.
    yield [
        ["market"], OPEN, ["init"], ["market"], OPEN, *START, ["history", OFFER], _post("open", SPONSOR, 1),
        *(["open_bounty", terms, SPONSOR, 1] for terms in (
            _with(TERMS, claim_ref=LOST), _with(TERMS, claim_ref=R[0]), _with(TERMS, context_ref=LOST),
            _with(TERMS, context_ref=H[0]), _with(TERMS, accepted_recipe_refs=sorted([R[0], LOST])),
            _with(TERMS, accepted_recipe_refs=[H[0]]), _with(TERMS, claim_ref=LOST, context_ref=LOST),
            _with(TERMS, accepted_recipe_refs=[LOST], context_ref=LOST), _with(TERMS, claim_ref="x"), [], None,
            {**TERMS, "asset": 1.5}, {**TERMS, "asset": "é" * 257}, _with(TERMS, context_ref=None),
        )),
        ["open_bounty", TERMS, ALICE, 1], OPEN, OPEN,
        *(["post", OFFER, {**_here(submit), **changed}, ALICE, 5] for changed in (
            {"evidence_refs": [LOST]}, {"evidence_refs": [H[0]]}, {"evidence_refs": [E[0], LOST]}, {"evidence_refs": []},
            {"artifact_refs": [LOST]}, {"evidence_refs": [LOST], "artifact_refs": [H[0], LOST]}, {"recipe_ref": R[2]},
            {"evidence_refs": sorted(E[:2], reverse=True)}, {"evidence_refs": [E[0], E[0]]}, {"recipe_ref": "x"},
            {"submission_id": ""}, {"submission_id": "x" * 257}, {"submission_id": "a b"}, {"bond_atoms": 49},
            {"verifier_ref": events.ACCOUNTS[BOB]}, {"evidence_refs": sorted(E), "artifact_refs": sorted([H[0], R[0]])},
        )),
        ["post", LOST, {"kind": "advance"}, ALICE, 5], ["post", H[0], {"kind": "advance"}, ALICE, 5], ["market"],
    ]  # fmt: skip
    yield [
        *opened, *_moves("submit s1", "accept s2", "uphold c1", "accept s1 by alice", "accept s1"),
        *(["post", OFFER, {**_here(dispute), **changed}, BOB, 7] for changed in (
            {"evidence_refs": [LOST]}, {"finding_kind": "x"}, {"deposit_atoms": 0}, {"submission_id": "s2"}, {},
        )),
        *_moves("dismiss c1 by bob", "dismiss c1", "advance at the end", "advance"), ["market"],
    ]  # fmt: skip
    # Records of events that this pad did not post.
    book = open_book(OFFER, parse_bounty(TERMS))
    first = _event(book, MOVES["open"])
    ref = events.ref_of(first)
    book = events.events.apply_market_event(book, ref, events.events.parse_market_event(first)).next_state
    alice, bob = _event(book, MOVES["submit s1"]), _event(book, MOVES["submit s2"])
    cheap, foreign = _event(book, MOVES["submit s1 cheap"]), _event(book, MOVES["of another bounty"])
    waits = _event(book, {**MOVES["submit s1"], "previous_ref": LOST})
    times = [RECORDED_AT(0, second) for second in (4, 5, 6)]
    yield [*opened, *(["commit", {"objects": [event], "created_at": time}] for event, time in (
        (alice, times[0]), (alice, times[2]), (bob, times[2]), (alice, times[0]), (cheap, times[2]), (waits, times[2]),
        (foreign, times[1]), (waits, times[1]), (bob, times[0]),
    )), *look, ["untried", OFFER], ["untried", LOST], _post(submit | {"submission_id": "s3"}, BOB, 6), ["market"]]  # fmt: skip
    for time in (times[0], times[1], "yesterday", "0001-01-01T00:00:00Z", "1970-01-01T00:00:05", "2026-1-1T0:0:5z"):
        yield [*opened, ["commit", {"objects": [alice], "created_at": time}], ["market"]]
    yield [*START, ["commit", {"objects": [first, alice]}], ["market"], ["put_object", TERMS], ["market"], OPEN]
    yield [*START, ["put_object", TERMS], ["market"], ["history", OFFER], OPEN, OPEN, ["market"], ["records"]]
    # The same bytes as a blob and as an object, in both orders.
    blobs = [["put_blob", canonical_json_bytes(value).hex(), "application/json"] for value in (TERMS, alice, pad.EVIDENCE[0])]
    yield [*START, *blobs[:1], ["market"], OPEN, *blobs[1:], ["market"], ["put_object", alice], *blobs, ["market"],
           _post(submit | {"submission_id": "s2"}, BOB, 6)]  # fmt: skip
    # Market objects that this version does not accept, and records that say something else about an object.
    long = {**TERMS, "asset": "x" * 257}
    odd = {**alice, "signature_hex": bob["signature_hex"]}
    yield [
        *opened, *_record(long, "t"), *_record(odd, times[2]), ["market"], ["history", ref_of(long)],
        ["untried", ref_of(long)], ["open_bounty", long, SPONSOR, 1], *_moves("cancel"), ["market"],
    ]  # fmt: skip
    for records in (
        [*_record(alice, times[2], obj_schema=SCHEMA_MARKET_BOUNTY_V1), *_record(alice, times[2])],
        _record(TERMS, "t", obj_schema=SCHEMA_MARKET_EVENT_V1), _record(alice, times[2], obj_schema=""),
        [*_record(alice, times[2], obj_schema=None), *_record(alice, times[2])], _record(alice, times[2], obj_schema=[1]),
        _record(alice, times[2], obj_ref=None, blob_ref=ref_of(alice)), _record(alice, times[2], obj_ref=1, blob_ref=ref_of(alice)),
        _record(alice, times[2], obj_ref="", blob_ref=LOST, obj_schema=None), _record(alice, times[2], obj_ref="x"),
        _record(alice, 5), _record(alice, None), _record({"schema": SCHEMA_MARKET_BOUNTY_V1}, "t"),
        _record({"schema": SCHEMA_MARKET_EVENT_V1}, "t"), _record([], "t", obj_schema=SCHEMA_MARKET_EVENT_V1),
    ):  # fmt: skip
        yield [*opened, *records, ["market"], ["history", OFFER], ["untried", OFFER], *_moves("submit s2"), OPEN]
    # Damage. A bounty that nobody can check is not shown as if it were whole.
    for damage in (
        ["remove", file_of(ref)], ["write", file_of(ref), "7b7d"], ["write", file_of(OFFER), "ff"], ["write", file_of(OFFER), ""],
        ["remove", file_of(E[0])], ["replace", "pad/log.jsonl", "1970", "1971"], ["replace", "pad/log.jsonl", "2026", "2027"],
        ["add_bytes", "pad/log.jsonl", "7b"], ["add_bytes", "pad/log.jsonl", "ff"], ["add_bytes", "pad/log.jsonl", "0a"],
    ):  # fmt: skip
        yield [*opened, damage, ["market"], ["history", OFFER], *_moves("submit s1"), OPEN]


TIMES = [
    "1970-01-01T00:00:00Z", "1970-01-01T00:00:01Z", "1969-12-31T23:59:59Z", "2026-01-31T12:00:00Z", "9999-12-31T23:59:59Z",
    "0001-01-01T00:00:00Z", "0000-01-01T00:00:00Z", "2000-02-29T00:00:00Z", "1900-02-29T00:00:00Z", "2026-02-30T00:00:00Z",
    "2026-13-01T00:00:00Z", "2026-00-01T00:00:00Z", "2026-01-00T00:00:00Z", "2026-01-32T00:00:00Z", "2026-01-01T24:00:00Z",
    "2026-01-01T00:60:00Z", "2026-01-01T00:00:60Z", "2026-01-01T00:00:61Z", "2026-1-1T0:0:0Z", "2026-1- 1T0:0:0Z",
    "2026-1- 11T0:0:0Z", "2026-1- 0T0:0:0Z", "2026-1-  1T0:0:0Z", "2026- 1-1T0:0:0Z", "2026-1-1T 1:0:0Z", "2026-01-01t00:00:00z",
    "2026-001-01T00:00:00Z", "2026-01-001T00:00:00Z", "2026-01-01T000:00:00Z", "2026-01-01T00:00:000Z", "02026-01-01T00:00:00Z",
    "226-01-01T00:00:00Z", "2026-01-01T00:00:00", "2026-01-01T00:00:00ZZ", "2026-01-01T00:00:00Z\n", " 2026-01-01T00:00:00Z",
    "2026-01-01 00:00:00Z", "2026-01-01T00:00Z", "2026-01-01T00:00:00:00Z", "2026-01-01-01T00:00:00Z", "2026-01T00:00:00Z",
    "+026-01-01T00:00:00Z", "2026-+1-01T00:00:00Z", "2026-01-01T+1:00:00Z", "2026-01-01T00:00:0xZ", "2026--01T00:00:00Z", "", "T", "Z",
    "2026-01-01TT00:00:00Z", "2026-01-01T00:00:00.5Z", "2026-01-01T00:00:00+00:00", "é", "yesterday",
]  # fmt: skip


def cases() -> Iterator[list[Any]]:
    for text in TIMES:
        yield ["market_book.epoch_seconds", text]
    for story in _stories():
        yield ["market_book.run", story]


def _random_time(rng: random.Random) -> str:
    text = rng.choice((TIMES[3], TIMES[5], TIMES[7], RECORDED_AT(rng.randrange(60), rng.randrange(60))))
    for _ in range(rng.choice((0, 1, 1, 2, 3))):
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice(("", *"0123456789 -:TZtz", text[at] * 2)) + text[at + 1 :]
    return text


def _random_terms(rng: random.Random) -> Raw:
    recipes = sorted(rng.sample(R[:3], rng.choice((1, 2))))
    names = [*H, H[0], H[0], LOST] if rng.random() < 0.1 else H
    return _with(events._random_rules(rng), claim_ref=rng.choice(names), accepted_recipe_refs=recipes, context_ref=rng.choice((None, C)))


def _random_story(rng: random.Random, session: Session) -> Iterator[list[Any]]:
    """Steps that fit what the session holds after the steps before."""
    yield from START
    offers = [_random_terms(rng) for _ in range(rng.choice((1, 1, 2)))]
    for terms in offers:
        yield ["open_bounty", terms, events.ACCOUNTS.index(terms["terms"]["sponsor_ref"]), rng.choice((0, 0, 1))]
    raws: list[Raw] = []
    for _ in range(rng.choice((4, 8, 14))):
        terms = rng.choice(offers)
        try:
            book = Market(session.pad).history(ref_of(terms)).book
        except (OSError, ValueError):
            book = open_book(ref_of(terms), parse_bounty(terms))
        move = _random_move(rng, book)
        kind = rng.random()
        if kind < 0.6:
            yield ["post", ref_of(terms), move["action"], _signer(move), None if rng.random() < 0.03 else move["occurred_at"]]
        elif kind < 0.8:
            raws.append(rng.choice(raws) if raws and rng.random() < 0.4 else raw_event(book, move))
            at = raws[-1]["occurred_at"] + rng.choice((-1, 0, 0, 0, 0, 1, 9))
            created_at = RECORDED_AT(at // 60 % 60, at % 60) if rng.random() < 0.97 else _random_time(rng) or "t"
            yield ["commit", {"objects": [raws[-1]], "created_at": created_at}]
        elif kind < 0.84:
            yield ["put_blob", canonical_json_bytes(rng.choice((terms, *raws))).hex(), "application/json"]
        elif kind < 0.88:
            value = rng.choice((terms, *raws))
            schema = rng.choice((SCHEMA_MARKET_BOUNTY_V1, SCHEMA_MARKET_EVENT_V1, value["schema"], "", "x", None))
            yield from _record(value, _random_time(rng) or "t", obj_schema=schema)
        elif kind < 0.9:
            yield from _record({**terms, "asset": rng.choice(("", 1, "x" * 257, "y"))}, "t")
        elif kind < 0.905:
            yield [*rng.choice((["remove"], ["write"])), file_of(rng.choice((ref_of(terms), H[0], E[0])))]
        else:
            yield rng.choice((["open"], ["market"], ["pending"], ["untried", ref_of(terms)], ["visitor", rng.randbytes(1).hex()]))
    yield ["market"]
    yield ["pending"]


def _random_move(rng: random.Random, book: Any) -> Raw:
    move = events._random_move(rng, book)
    action = _here(move["action"])
    if "recipe_ref" in action and rng.random() < 0.95:
        action["recipe_ref"] = rng.choice(sorted(book.bounty.terms.accepted_recipe_refs))
    if "evidence_refs" in action:
        action["evidence_refs"] = sorted(rng.sample(E if rng.random() < 0.95 else [*E, LOST, H[0]], rng.choice((1, 1, 2))))
    if "artifact_refs" in action and rng.random() < 0.2:
        action["artifact_refs"] = sorted(rng.sample((*R, *H, E[0], LOST), 2))
    return {**move, "action": action}


def random_call(rng: random.Random) -> list[Any]:
    if rng.random() < 0.5:
        return ["market_book.epoch_seconds", _random_time(rng)]
    steps: list[list[Any]] = []
    usual = popperpad.market_book.time
    with tempfile.TemporaryDirectory(prefix="popperpad-parity-") as folder:
        session = Session(Path(folder).resolve())
        try:
            for step in _random_story(rng, session):
                step = [*step, "7b7d"] if step[0] == "write" else step
                steps.append(step)
                session.step(*step)
        finally:
            popperpad.market_book.time = usual
    return ["market_book.run", steps]
