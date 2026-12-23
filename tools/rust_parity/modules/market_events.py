"""Signed market events: what a bounty and an event may hold, every step of a bounty, and the replay of whole logs."""

from __future__ import annotations

import random
from collections.abc import Iterator
from functools import cache
from typing import Any

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

from curve import SMALL, encodings
from damage import KINDS, Damager, changed, neighbours, problems, single_damages
from modules.market import show_decision, shown
from popperpad.core import market_events as events
from popperpad.core.codec import canonical_json_bytes, domain_frame, sha256_bytes
from popperpad.core.result import Reject
from popperpad.core.values import MAX_ATOMS, MAX_NESTING, MAX_TIME_S, freeze_json, thaw_json
from popperpad.core.verifier import ed25519_verifier_ref

Raw = dict[str, Any]
KEYS = [Ed25519PrivateKey.from_private_bytes(bytes([seed] * 32)) for seed in (1, 2, 3, 4)]
PUBLIC_KEYS = [key.public_key().public_bytes_raw() for key in KEYS]
ACCOUNTS = [ed25519_verifier_ref(key) for key in PUBLIC_KEYS]
SPONSOR, ALICE, BOB, JUDGE = range(4)
LAST_SECOND = events.LAST_RECORDABLE_SECOND


def _show_book(book: Any) -> Any:
    net_positions = thaw_json(events.net_positions(book.effects))
    return {**shown(book), "net_positions": net_positions, "locked_atoms": events.locked_atoms(book.state)}


def _show_decision(decision: Any) -> Any:
    if isinstance(decision, Reject):
        return show_decision(decision)
    return {**show_decision(decision), "next_state": _show_book(decision.next_state)}


def _show_history(history: Any) -> Any:
    return {
        "book": _show_book(history.book),
        "applied": list(history.applied),
        "refused": [[refused.event_ref, show_decision(refused.reason)] for refused in history.refused],
    }


def ref_of(raw: Any) -> str:
    """The ref under which a pad stores an object."""
    return sha256_bytes(canonical_json_bytes(raw))


def _bounty(raw: Any) -> Any:
    bounty = events.parse_bounty(raw)
    return show_decision(bounty) if isinstance(bounty, Reject) else shown(bounty)


def _event(raw: Any) -> Any:
    event = events.parse_market_event(raw)
    if isinstance(event, Reject):
        return show_decision(event)
    return {
        **shown(event),
        "signer_ref": event.signer_ref,
        "signing_bytes_hash": sha256_bytes(events.event_signing_bytes(event)),
        "json_ref": ref_of(events.event_json(event, bytes.fromhex(raw["signature_hex"]))),
    }


def _check(parsed: Any) -> None:
    if isinstance(parsed, Reject):
        raise ValueError(f"{parsed.code}: {parsed.details['reason']}")


def _check_bounty(raw: Any) -> None:
    _check(events.parse_bounty(raw))


def _check_event(raw: Any) -> None:
    _check(events.parse_market_event(raw))


def _read_book(raw: Any) -> Any:
    return events.open_book(ref_of(raw), events.parse_bounty(raw))


def _read_events(raws: Any) -> list[tuple[str, Any]]:
    return [(ref_of(raw), events.parse_market_event(raw)) for raw in raws]


def _decide(bounty: Any, before: Any, candidates: Any) -> Any:
    """The decision on each candidate after the events before it."""
    book = _read_book(bounty)
    for event_ref, event in _read_events(before):
        book = events.apply_market_event(book, event_ref, event).next_state
    return [_show_decision(events.apply_market_event(book, *signed)) for signed in _read_events(candidates)]


def _replay(bounty: Any, signed: Any, log: Any) -> Any:
    """A log has entries ``[number of the event, recorded_at]``. A third item is a ref that the event gets instead of
    its own."""
    recorded = tuple(
        events.RecordedEvent(other[0] if other else signed[number][0], signed[number][1], recorded_at)
        for number, recorded_at, *other in log
    )
    return events.replay_bounty(ref_of(bounty), events.parse_bounty(bounty), recorded)


def _replays(bounty: Any, raws: Any, logs: Any) -> Any:
    """How many events of each log count, the codes of the refusals, and a hash of the complete history."""
    signed = _read_events(raws)
    histories = [_replay(bounty, signed, log) for log in logs]
    return [
        [len(history.applied), [refused.reason.code for refused in history.refused], ref_of(_show_history(history))]
        for history in histories
    ]


def _made(book: Any, move: Raw, signature: str | None) -> Any:
    """The next event of a book: a move, with the receipt's signature if it is a verdict. What the move says about its
    place comes before the truth."""
    action = move["action"] if signature is None else {**move["action"], "receipt_signature_hex": signature}
    return events.MarketEvent(
        bounty_ref=move.get("bounty_ref", book.bounty_ref),
        previous_ref=move.get("previous_ref", book.head_ref),
        occurred_at=move["occurred_at"],
        action=freeze_json(action),
        signer_key=bytes.fromhex(move["signer_key_hex"]),
    )


def _decided(book: Any, move: Raw, signature: str | None) -> Any:
    event = _made(book, move, signature)
    return events.apply_market_event(book, sha256_bytes(events.event_signing_bytes(event)), event)


def _tour(bounty: Any, moves: Any, steps: Any) -> Any:
    """Try every move in every book of a tour.

    The tour starts with a new bounty. Each step is about its next book: the numbers of the moves that lead from there
    to later books of the tour, and the signatures of the receipts, by the number of the move. The answer has what
    became of each move, and a hash over the complete decisions.
    """
    books, answers = [_read_book(bounty)], []
    for book, (onward, signatures) in zip(books, steps):
        decisions = [_decided(book, move, signatures.get(str(number))) for number, move in enumerate(moves)]
        outcomes = [it.code if isinstance(it, Reject) else it.receipt.event_kind for it in decisions]
        answers.append([outcomes, ref_of([_show_decision(decision) for decision in decisions])])
        books.extend(decisions[number].next_state for number in onward)
    return answers


CALLS = {
    "bounty": _bounty,
    "event": _event,
    "bounty_problems": lambda raw, damages: problems(raw, damages, _check_bounty),
    "event_problems": lambda raw, damages: problems(raw, damages, _check_event),
    "decide": _decide,
    "history": lambda bounty, raws, log: _show_history(_replay(bounty, _read_events(raws), log)),
    "replays": _replays,
    "tour": _tour,
}


def _ref(digit: str) -> str:
    return "sha256:" + digit * 64


BOUNTY: Raw = {
    "schema": events.BOUNTY_SCHEMA, "bounty_id": "b1", "asset": "USD-cents", "payout_rule": "first_valid",
    "terms": {
        "sponsor_ref": ACCOUNTS[SPONSOR], "claim_ref": _ref("a"), "context_ref": None, "reward_atoms": 1000,
        "minimum_submission_bond_atoms": 50, "deadline_epoch_s": 100, "challenge_window_seconds": 50,
        "accepted_recipe_refs": [_ref("b")], "accepted_verifier_refs": [ACCOUNTS[JUDGE]],
    },
    "policy": {
        "minimum_bounty_atoms": 1, "minimum_submission_bond_atoms": 10, "minimum_challenge_deposit_atoms": 20,
        "slashable_findings": ["fake"], "treasury_ref": "treasury", "challenge_resolution_seconds": 30,
    },
}  # fmt: skip


def _submit(name: str, bond: int = 50) -> Raw:
    return {
        "kind": "submit", "submission_id": name, "recipe_ref": _ref("b"), "verifier_ref": ACCOUNTS[JUDGE],
        "evidence_refs": [_ref("c")], "artifact_refs": [], "bond_atoms": bond,
    }  # fmt: skip


def _verify(name: str, accepted: bool) -> Raw:
    return {"kind": "verify", "submission_id": name, "accepted": accepted, "receipt_signature_hex": "00" * 64}


def _challenge(name: str, submission: str, deposit: int = 20) -> Raw:
    return {
        "kind": "challenge", "challenge_id": name, "submission_id": submission, "finding_kind": "fake",
        "evidence_refs": [_ref("c")], "deposit_atoms": deposit,
    }  # fmt: skip


def _resolve(name: str, upheld: bool) -> Raw:
    return {"kind": "resolve", "challenge_id": name, "upheld": upheld, "receipt_signature_hex": "00" * 64}


def _move(action: Raw | str, signer: int, now: int, **place: str) -> Raw:
    action = {"kind": action} if isinstance(action, str) else action
    return {"action": action, "signer_key_hex": PUBLIC_KEYS[signer].hex(), "occurred_at": now, **place}


MOVES: dict[str, Raw] = {
    "open": _move("open", SPONSOR, 1),
    "open by alice": _move("open", ALICE, 1),
    "cancel": _move("cancel", SPONSOR, 5),
    "cancel by bob": _move("cancel", BOB, 5),
    "cancel late": _move("cancel", SPONSOR, 100),
    "submit s1": _move(_submit("s1"), ALICE, 5),
    "submit s1 cheap": _move(_submit("s1", 49), ALICE, 5),
    "submit s2": _move(_submit("s2", 60), BOB, 5),
    "submit s1 late": _move(_submit("s1"), ALICE, 101),
    "accept s1": _move(_verify("s1", True), JUDGE, 6),
    "accept s1 by alice": _move(_verify("s1", True), ALICE, 6),
    "refuse s1": _move(_verify("s1", False), JUDGE, 6),
    "accept s2": _move(_verify("s2", True), JUDGE, 6),
    "refuse s2 at the end": _move(_verify("s2", False), JUDGE, 150),
    "accept s2 late": _move(_verify("s2", True), JUDGE, 151),
    "dispute s1": _move(_challenge("c1", "s1"), BOB, 7),
    "dispute s1 again": _move(_challenge("c2", "s1", 21), BOB, 150),
    "dispute s2": _move(_challenge("c1", "s2"), ALICE, 7),
    "dispute s2 late": _move(_challenge("c2", "s2"), ALICE, 151),
    "uphold c1": _move(_resolve("c1", True), JUDGE, 8),
    "dismiss c1": _move(_resolve("c1", False), JUDGE, 8),
    "dismiss c1 by bob": _move(_resolve("c1", False), BOB, 8),
    "uphold c2": _move(_resolve("c2", True), JUDGE, 180),
    "dismiss c2 late": _move(_resolve("c2", False), JUDGE, 181),
    "advance at the end": _move("advance", BOB, 150),
    "advance": _move("advance", BOB, 151),
    "advance after all": _move("advance", BOB, 181),
    "settle": _move("settle", BOB, 181),
    "of another bounty": _move("advance", BOB, 0, bounty_ref=_ref("9"), previous_ref=_ref("9")),
    "after another event": _move("advance", BOB, 0, previous_ref=_ref("9")),
}


def _signature(book: Any, move: Raw) -> str | None:
    """The signature of the verifier's receipt, if the move is a verdict on something that the book holds."""
    if move["action"]["kind"] not in ("verify", "resolve"):
        return None
    statement = events.verdict_statement(book, move["action"])
    if statement is None:
        return None
    signer = PUBLIC_KEYS.index(bytes.fromhex(move["signer_key_hex"]))
    return KEYS[signer].sign(events.verdict_signing_bytes(statement)).hex()


def signed(raw: Raw, signer: int) -> Raw:
    """The event with the right signature for whatever it says."""
    statement = {name: value for name, value in raw.items() if name != "signature_hex"}
    message = domain_frame("market-event/v1", canonical_json_bytes(statement))
    return {**statement, "signature_hex": KEYS[signer].sign(message).hex()}


def raw_event(book: Any, move: Raw) -> Raw:
    return _raw_event(book, move, _signature(book, move))


def _raw_event(book: Any, move: Raw, receipt: str | None) -> Raw:
    """The signed event with this signature of a receipt, right or wrong."""
    event = _made(book, move, receipt)
    signer = PUBLIC_KEYS.index(event.signer_key)
    return thaw_json(events.event_json(event, KEYS[signer].sign(events.event_signing_bytes(event))))


OPENED = raw_event(_read_book(BOUNTY), MOVES["open"])
# From each book of the tour, the moves that lead on to a book unlike all before it: in what it shows of the money (net
# positions, locked atoms, payable submissions), or in what some later moves lead to. Every book that the moves reach is
# like one of these.
ONWARD = """
0 257pq - 79bpq 5cdpq - - 9bcdpq fgpq - - - 9c hpq - - - cdfgpq cd hpq - - - jkpq mq r - cfgpq hpq jkpq r - fghpq gpq
djkpq mq r - hpq - jkpq r - pq g r - - r - fghpq kpq q - - kpq - - pq - r - - jkpq mq gjkpq r - - - - - d dg - - - - -
jk - - - - - - - - - mq - - kpq q gkpq r - g - - - - - - - - - pq g r - - r mq gpq g r - - - g mq - - q r g r - r q g
r - - q r - mq - - q r mq r - m - - - - - - q - - r - - - - q r r - q r - - r - r - - - - - -
"""
# Of the logs with at most four of these entries, the shortest one for every different history.
ENTRIES = [
    ("open", 200), ("submit s1", 200), ("submit s2", 200), ("cheap", 200), ("foreign", 200), ("accept s1", 200),
    ("too old", 200), ("open", 0), ("submit s1", 4), ("cheap", 4),
]  # fmt: skip
LOGS = """
- 0 7 01 02 03 04 08 09 70 77 015 016 031 032 033 034 038 039 041 042 043 044 048 049 081 082 083 084 088 089 091 092
093 094 098 099 170 270 370 470 708 709 770 777 0165 0166 0315 0316 0331 0332 0333 0334 0338 0339 0341 0342 0343 0344
0348 0349 0381 0382 0383 0384 0388 0389 0391 0392 0393 0394 0398 0399 0415 0416 0431 0432 0433 0434 0438 0439 0441
0442 0443 0444 0448 0449 0481 0482 0483 0484 0488 0489 0491 0492 0493 0494 0498 0499 0581 0591 0681 0691 0831 0832
0833 0834 0838 0839 0841 0842 0843 0844 0848 0849 0881 0882 0883 0884 0888 0889 0891 0892 0893 0894 0898 0899 0931
0932 0933 0934 0938 0939 0941 0942 0943 0944 0948 0949 0981 0982 0983 0984 0988 0989 0991 0992 0993 0994 0998 0999
1570 1670 1770 2770 3170 3270 3370 3470 3708 3709 3770 4170 4270 4370 4470 4708 4709 4770 7081 7082 7083 7084 7088
7089 7091 7092 7093 7094 7098 7099 7708 7709 7770 7777
"""


def _book_after(raw: Raw, *moves: Raw) -> tuple[Any, list[Raw]]:
    """The book after these moves, all of which are accepted, and their events."""
    book, raws = _read_book(raw), []
    for move in moves:
        raws.append(raw_event(book, move))
        [signed_event] = _read_events(raws[-1:])
        book = events.apply_market_event(book, *signed_event).next_state
    return book, raws


def _recorded_tour() -> list[Any]:
    books, moves, steps = [_read_book(BOUNTY)], list(MOVES.values()), []
    for book, word in zip(books, ONWARD.split()):
        onward = [int(digit, 36) for digit in word if digit != "-"]
        signatures = {str(number): _signature(book, move) for number, move in enumerate(moves)}
        signatures = {number: signature for number, signature in signatures.items() if signature}
        steps.append([onward, signatures])
        books.extend(_decided(book, moves[number], signatures.get(str(number))).next_state for number in onward)
    return ["market_events.tour", BOUNTY, moves, steps]


def _events_of_logs() -> dict[str, Raw]:
    book, [opened] = _book_after(BOUNTY, MOVES["open"])
    after_s1, _ = _book_after(BOUNTY, MOVES["open"], MOVES["submit s1"])
    return {
        "open": opened,
        "submit s1": raw_event(book, MOVES["submit s1"]),
        "submit s2": raw_event(book, MOVES["submit s2"]),
        "cheap": raw_event(book, MOVES["submit s1 cheap"]),
        "foreign": raw_event(book, _move("advance", BOB, 5, bounty_ref=_ref("9"))),
        "accept s1": raw_event(after_s1, MOVES["accept s1"]),
        "too old": raw_event(after_s1, MOVES["accept s1"] | {"occurred_at": 4}),
        "cancel": raw_event(book, MOVES["cancel"]),
        "advance": raw_event(book, _move("advance", BOB, MAX_TIME_S)),
    }


def _log(raws: dict[str, Raw], *entries: tuple[Any, ...]) -> list[list[Any]]:
    return [[list(raws).index(name), *others] for name, *others in entries]


def _recorded_logs() -> list[Any]:
    raws = _events_of_logs()
    logs = [_log(raws, *(ENTRIES[int(digit)] for digit in word if digit != "-")) for word in LOGS.split()]
    return ["market_events.replays", BOUNTY, list(raws.values()), logs]


_BOTH_JUDGES = sorted((ACCOUNTS[BOB], ACCOUNTS[JUDGE]))
# Everything that ``BOUNTY`` does without, and every amount and time as large as it may be. Its funding is the policy's
# minimum, because the reward is less.
LARGE: Raw = {
    **BOUNTY,
    "bounty_id": "a.Z_0:/-" * 16, "asset": " 𝔸\n",
    "terms": {
        **BOUNTY["terms"], "context_ref": _ref("d"), "reward_atoms": MAX_ATOMS - 1,
        "minimum_submission_bond_atoms": MAX_ATOMS, "deadline_epoch_s": LAST_SECOND - 6,
        "challenge_window_seconds": 3, "accepted_recipe_refs": [_ref("b"), _ref("e")],
        "accepted_verifier_refs": _BOTH_JUDGES,
    },
    "policy": {
        **BOUNTY["policy"], "minimum_bounty_atoms": MAX_ATOMS, "minimum_submission_bond_atoms": 0,
        "minimum_challenge_deposit_atoms": MAX_ATOMS, "slashable_findings": ["fake", "é", "𝔸"],
        "challenge_resolution_seconds": 2,
    },
}  # fmt: skip
# They end settled, settled after a proven finding, expired, and canceled.
STORIES = [
    [MOVES[name] for name in names]
    for names in (
        ("open", "submit s1", "submit s2", "accept s2", "accept s1", "dispute s1", "dismiss c1", "advance", "settle"),
        ("open", "submit s1", "submit s2", "accept s1", "accept s2", "dispute s1", "uphold c1", "advance", "settle"),
        ("open", "submit s1", "refuse s1", "advance"),
        ("open", "cancel"),
    )
]
LARGE_STORY = [
    _move("open", SPONSOR, 0),
    _move(_submit("s2", MAX_ATOMS), ALICE, LAST_SECOND - 6),
    _move(_submit("s1", MAX_ATOMS) | {"verifier_ref": ACCOUNTS[BOB], "recipe_ref": _ref("e")}, BOB, LAST_SECOND - 6),
    _move(_verify("s1", True), BOB, LAST_SECOND - 5),
    _move(_verify("s2", True), JUDGE, LAST_SECOND - 4),
    _move(_challenge("s2", "s2", MAX_ATOMS) | {"finding_kind": "𝔸"}, SPONSOR, LAST_SECOND - 3),
    _move(_resolve("s2", False), JUDGE, LAST_SECOND - 1),
    _move("advance", ALICE, MAX_TIME_S - 1),
    _move("settle", ALICE, MAX_TIME_S),
]


def _stories() -> Iterator[list[Any]]:
    """What a reader sees of each story, with every decision on its way."""
    for bounty, story in [(BOUNTY, story) for story in STORIES] + [(LARGE, LARGE_STORY)]:
        _, raws = _book_after(bounty, *story)
        yield ["market_events.history", bounty, raws, [[number, MAX_TIME_S] for number in range(len(raws))]]
    for number in range(len(raws)):
        yield ["market_events.decide", LARGE, raws[:number], [raws[number]]]


def _verdicts() -> Iterator[list[Any]]:
    """Receipts and signers that do not fit the verdict."""
    before = [MOVES[name] for name in ("open", "submit s1", "submit s2", "accept s1", "dispute s1")]
    book, raws = _book_after(BOUNTY, *before)
    earlier, _ = _book_after(BOUNTY, *before[:3])
    candidates = []
    for verdict, entry in ((_verify, "s2"), (_resolve, "c1")):
        move, by_bob = (_move(verdict(entry, False), signer, 8) for signer in (JUDGE, BOB))
        receipts = (
            _signature(book, move),
            _signature(book, _move(verdict(entry, True), JUDGE, 8)),
            _signature(book, by_bob),
            _signature(earlier, move),
            None,
        )
        candidates += [_raw_event(book, move, receipt) for receipt in receipts]
        candidates += [_raw_event(book, by_bob, receipt) for receipt in receipts[::2]]
    for action in (_verify("c1", True), _verify("S1", True), _resolve("s1", True), _resolve("c1 ", True)):
        candidates.append(_raw_event(book, _move(action, JUDGE, 8), None))
    yield ["market_events.decide", BOUNTY, raws, candidates]
    # Judged by a verifier that the bounty accepts and the submission does not name.
    book, raws = _book_after(LARGE, *LARGE_STORY[:3])
    wrong = [_move(_verify("s1", True), JUDGE, LAST_SECOND - 5), _move(_verify("s2", True), BOB, LAST_SECOND - 5)]
    yield ["market_events.decide", LARGE, raws, [raw_event(book, move) for move in wrong]]
    # A wrong receipt is reported first, also for an entry that is judged already and after the bounty has closed.
    judged = ("open", "submit s1", "accept s1")
    disputed = (*judged, "dispute s1", "dismiss c1")
    again = {_verify: (judged, (*judged, "advance")), _resolve: (disputed, (*disputed, "advance", "settle"))}
    for verdict, stories in again.items():
        for names in stories:
            book, raws = _book_after(BOUNTY, *(MOVES[name] for name in names))
            move = _move(verdict("s1" if verdict is _verify else "c1", True), JUDGE, book.last_time)
            yield ["market_events.decide", BOUNTY, raws, [_raw_event(book, move, None), raw_event(book, move)]]


def _odd_logs() -> Iterator[list[Any]]:
    raws = _events_of_logs()
    start, own, other = ref_of(BOUNTY), ref_of(raws["open"]), _ref("9")
    # Refs that lead back, a ref that two events share, and times before the first second and around the last one.
    logs = (
        [("open", 1, start), ("open", 1, start), ("submit s1", 5)],
        [("open", 1, other), ("submit s1", 5)],
        [("open", 1), ("open", 1, other), ("submit s1", 5)],
        [("open", 1), ("submit s1", 5, own), ("cancel", 5)],
        [("open", 0), ("open", -1), ("open", -(2**63)), ("open", 1)],
        [("open", 1), ("advance", MAX_TIME_S - 1), ("advance", MAX_TIME_S), ("cancel", 5)],
    )
    yield ["market_events.replays", BOUNTY, list(raws.values()), [_log(raws, *log) for log in logs]]
    # Every reason to refuse an event, alone and together with being recorded too early.
    log = _log(
        raws, ("open", -1), ("open", 1), ("cheap", 5), ("cheap", 4), ("foreign", 5), ("foreign", 4), ("submit s1", 4),
        ("submit s1", 5), ("submit s2", 5), ("too old", 4), ("too old", 3), ("accept s1", 5), ("accept s1", 6),
    )  # fmt: skip
    yield ["market_events.history", BOUNTY, list(raws.values()), log]
    # A finding without a name can be offered, and then no event at all counts.
    nameless = {**BOUNTY, "policy": {**BOUNTY["policy"], "slashable_findings": [""]}}
    yield ["market_events.history", nameless, [raw_event(_read_book(nameless), MOVES["open"])], [[0, 1]]]


def _nested(depth: int) -> Any:
    value: Any = []
    for _ in range(depth - 1):
        value = [value]
    return value


def _names(count: int) -> list[str]:
    return [f"{number:03}" for number in range(count)]


def _many_refs(count: int) -> list[str]:
    return [f"sha256:{number:064x}" for number in range(count)]


def _at(path: list[Any], *values: Any) -> list[list[Any]]:
    """One damage for each value: the place gets that value."""
    return [[[path, value]] for value in values]


_B = _ref("b")
NEAR_REFS = [_B + "\n", " " + _B, _B + " ", _ref("B"), _B[:-1], _B + "b", _B[:-1] + "g", _B[:-1] + "é", _B[7:],
             "SHA256:" + "b" * 64, "sha256:" + "é" * 32]  # fmt: skip
NEAR_NUMBERS = [True, 1.0, 2.0**53, "1", None, -1, [1]]
AROUND_THE_LARGEST_TIME = [MAX_TIME_S, MAX_TIME_S + 1]
DEADLINE, WINDOW = ["terms", "deadline_epoch_s"], ["terms", "challenge_window_seconds"]
RESOLUTION = ["policy", "challenge_resolution_seconds"]
MOST, LONGEST = events.MAX_ENTRIES, events.MAX_TEXT
TOO_MANY = _names(MOST + 1)
AROUND_THE_MOST = [_names(MOST), TOO_MANY, TOO_MANY[::-1], [*_names(MOST), 1], [*_names(MOST - 1), 1]]
# Characters count, not bytes. A list says first that it is not sorted.
AROUND_THE_LONGEST = ["x" * LONGEST, "x" * (LONGEST + 1), "𝔸" * LONGEST, "𝔸" * (LONGEST + 1)]
AROUND_THE_LONGEST_IN_A_LIST = [
    *([text] for text in AROUND_THE_LONGEST), ["a", "x" * (LONGEST + 1)], ["x" * (LONGEST + 1), "a"],
]  # fmt: skip
AMOUNTS = [
    ["terms", "reward_atoms"], ["terms", "minimum_submission_bond_atoms"], ["policy", "minimum_bounty_atoms"],
    ["policy", "minimum_submission_bond_atoms"], ["policy", "minimum_challenge_deposit_atoms"],
]  # fmt: skip
RECIPES, VERIFIERS = ["terms", "accepted_recipe_refs"], ["terms", "accepted_verifier_refs"]
# What the kinds of values do not show.
BOUNTY_DETAILS: list[list[Any]] = [
    *_at(["extra"], 1, 1.5), *_at(["terms", "extra"], 1), *_at(["policy", "extra"], 1),
    *_at(["schema"], BOUNTY["schema"] + " ", BOUNTY["schema"] + "\n", events.EVENT_SCHEMA),
    *_at(["payout_rule"], "first_valid ", "First_valid", "first_valid\n"),
    *_at(["bounty_id"], "x" * 128, "x" * 129, "b1\n", "b 1", "b1é"),
    *_at(["terms", "claim_ref"], *NEAR_REFS), *_at([*RECIPES, 0], *NEAR_REFS), *_at([*VERIFIERS, 0], *NEAR_REFS),
    *_at(["terms", "reward_atoms"], *NEAR_NUMBERS, 0, 1), *_at(DEADLINE, *NEAR_NUMBERS),
    *(damage for path in AMOUNTS for damage in _at(path, MAX_ATOMS, MAX_ATOMS + 1)),
    # The end of the last waiting period, by each of the three times.
    *_at(DEADLINE, LAST_SECOND - 81, LAST_SECOND - 80, *AROUND_THE_LARGEST_TIME),
    *_at(WINDOW, LAST_SECOND - 131, LAST_SECOND - 130, *AROUND_THE_LARGEST_TIME),
    *_at(RESOLUTION, LAST_SECOND - 151, LAST_SECOND - 150, *AROUND_THE_LARGEST_TIME),
    *([[DEADLINE, seconds], [WINDOW, seconds], [RESOLUTION, seconds]] for seconds in (0, MAX_TIME_S)),
    # Lists: their order, a text that comes twice, their size, and then what is in them.
    *_at(["policy", "slashable_findings"],
         [""], ["", "a"], ["z", "é", "𝔸"], ["é", "z"], ["\uffff", "𝔸"], ["𝔸", "\uffff"], ["a", "a"], ["a", "b", "b"],
         ["b", "a"], ["a", "b", 1], ["a", None], ["a", "a "], *AROUND_THE_MOST, *AROUND_THE_LONGEST_IN_A_LIST),
    *_at(RECIPES,
         [_B, _ref("a")], [_ref("a"), _B, _B], [_ref("a"), _B, "x"], ["x", _ref("a")], *AROUND_THE_MOST,
         *AROUND_THE_LONGEST_IN_A_LIST, _many_refs(3)),
    [[VERIFIERS, TOO_MANY], [RECIPES, TOO_MANY]],
    *(damage for name in ("bounty_id", "asset") for damage in _at([name], *AROUND_THE_LONGEST)),
    *_at(["policy", "treasury_ref"], *AROUND_THE_LONGEST),
    *_at(["asset"], *map(_nested, range(MAX_NESTING - 2, MAX_NESTING + 2))),
]  # fmt: skip


def _event_details() -> Iterator[tuple[Raw, list[Any]]]:
    """Events and what the kinds of values do not show about them. Those that keep their form are signed again."""
    book = _read_book(BOUNTY)
    submit, verify = raw_event(book, MOVES["submit s1"]), raw_event(book, MOVES["accept s1"])
    receipt = verify["action"]["receipt_signature_hex"]
    many = _many_refs(MOST + 1)
    valid_or_too_much = [
        *([["action", "artifact_refs"], refs] for refs in (many[:-1], many, many[:2])),
        *([["action", "bond_atoms"], atoms] for atoms in (0, MAX_ATOMS, MAX_ATOMS + 1)),
        *([["action", "submission_id"], text] for text in (" ", "é\n", "", *AROUND_THE_LONGEST)),
        *([["occurred_at"], seconds] for seconds in (0, *AROUND_THE_LARGEST_TIME)),
    ]
    yield submit, [
        *_at(["extra"], 1), *_at(["action", "extra"], 1, 1.5), *_at(["action", "bond_atoms"], *NEAR_NUMBERS),
        *_at(["schema"], events.EVENT_SCHEMA + " ", events.EVENT_SCHEMA + "\n", BOUNTY["schema"]),
        *(damage for name in ("bounty_ref", "previous_ref") for damage in _at([name], *NEAR_REFS)),
        *(damage for name in ("recipe_ref", "verifier_ref") for damage in _at(["action", name], *NEAR_REFS)),
        *_at(["action", "evidence_refs", 0], *NEAR_REFS),
        *_at(["action", "artifact_refs"],
             [_B, _ref("a")], [_ref("a"), _B, _B], ["x", 1], ["x"], *AROUND_THE_MOST, *AROUND_THE_LONGEST_IN_A_LIST),
        *(_signed_again(submit, ALICE, change) for change in valid_or_too_much),
        *_at(["action", "kind"], "submit ", "Submit", "open", "verify", "", 1, ["submit"]),
        *_at(["action"], {"kind": "open"}, {"kind": "open", "x": 1}, {"kind": "x"}, "open"),
        # Signed by someone else, for something else, or not at all.
        _signed_again(submit, BOB), *_at(["signer_key_hex"], PUBLIC_KEYS[BOB].hex()),
        *_at(["bounty_ref"], _ref("9")), *_at(["previous_ref"], _ref("9")), *_at(["occurred_at"], 6),
        *_at(["signature_hex"], verify["signature_hex"], "00" * 64, *_near_hex(submit["signature_hex"])),
        *_at(["signer_key_hex"], *_near_hex(submit["signer_key_hex"])),
        # Keys that belong to nobody, and one that is no point of the curve.
        *_at(["signer_key_hex"], *(key.hex() for point in SMALL for key in encodings(point)), "02" + "00" * 31),
        [[["signer_key_hex"], "00" * 32], [["signature_hex"], "x"]],
        *_at(["action", "submission_id"], *map(_nested, range(MAX_NESTING - 3, MAX_NESTING + 1))),
    ]  # fmt: skip
    yield verify, [
        *_at(["action", "receipt_signature_hex"], *_near_hex(receipt)), *_at(["action", "accepted"], "true", 1.0, 1, 0),
        _signed_again(verify, JUDGE, [["action", "accepted"], False]),
    ]  # fmt: skip


def _near_hex(digits: str) -> list[str]:
    half = len(digits) // 2
    return [
        "", digits[:-1], digits[:-2], digits + "0", digits + "00", digits.upper(), digits[:-1] + "A", " " + digits[1:],
        digits[:half] + "g" + digits[half + 1 :], digits[:-1] + "\n", digits + "\n", "0x" + digits[2:], "é" * half,
        digits[:-1] + "é",
    ]  # fmt: skip


def _signed_again(raw: Raw, signer: int, *changes: list[Any]) -> list[Any]:
    """The changes, and then the signature that belongs to the changed event."""
    return [*changes, [["signature_hex"], signed(changed(raw, changes), signer)["signature_hex"]]]


def cases() -> Iterator[list[Any]]:
    for value in (None, [], "x", 1, 1.5, float("nan"), {}, {"schema": 1}):
        yield ["market_events.bounty", value]
        yield ["market_events.event", value]
    full = {
        **BOUNTY,
        "terms": {**BOUNTY["terms"], "accepted_recipe_refs": _many_refs(MOST), "accepted_verifier_refs": _many_refs(MOST)},
        "policy": {**BOUNTY["policy"], "slashable_findings": _names(MOST)},
    }
    for bounty in (BOUNTY, LARGE, full):
        yield ["market_events.bounty", bounty]
    yield ["market_events.bounty_problems", BOUNTY, single_damages(BOUNTY, KINDS)]
    yield ["market_events.bounty_problems", LARGE, single_damages(LARGE)]
    yield ["market_events.bounty_problems", BOUNTY, neighbours(BOUNTY, _check_bounty)]
    yield ["market_events.bounty_problems", BOUNTY, BOUNTY_DETAILS]
    book = _read_book(BOUNTY)
    for name in ("submit s1", "accept s1", "dispute s1", "uphold c1", "open", "advance", "settle", "cancel"):
        raw = raw_event(book, MOVES[name])
        yield ["market_events.event", raw]
        damages = single_damages(raw, KINDS)
        if name != "submit s1":
            damages = [changes for changes in damages if changes[0][0][0] == "action"]
        yield ["market_events.event_problems", raw, damages]
        if name not in ("advance", "settle", "cancel"):  # they have the form of "open"
            yield ["market_events.event_problems", raw, neighbours(raw, _check_event)]
    for raw, damages in _event_details():
        yield ["market_events.event_problems", raw, damages]
    yield _recorded_tour()
    yield _recorded_logs()
    yield from _stories()
    yield from _verdicts()
    yield from _odd_logs()


def _keeps_form(raw: Any) -> None:
    event = events.parse_market_event(raw)
    if isinstance(event, Reject) and event.code == "INVALID_EVENT":
        raise ValueError


@cache
def _damagers() -> tuple[Damager, list[Damager]]:
    book = _read_book(BOUNTY)
    names = ("open", "submit s1", "accept s1", "dispute s1", "uphold c1", "settle")
    return Damager(BOUNTY, _check_bounty), [Damager(raw_event(book, MOVES[name]), _keeps_form) for name in names]


def _random_event(rng: random.Random) -> Any:
    raw = rng.choice(_damagers()[1])(rng, rng.choice((0.0, 0.0, 0.8)))
    if not isinstance(raw, dict) or rng.random() < 0.1:
        return raw
    signer = rng.randrange(4)
    if rng.random() < 0.9:
        raw["signer_key_hex"] = PUBLIC_KEYS[signer].hex()
    try:
        return signed(raw, signer)
    except (TypeError, ValueError):  # it holds a value that no bytes stand for
        return raw


def _random_rules(rng: random.Random) -> Raw:
    """A bounty that some story can end in every way."""
    amounts = (0, 1, 2, 50, MAX_ATOMS - 1, MAX_ATOMS)
    deadline, window, resolution = (rng.choice(times) for times in ((1, 9, 9, 20), (0, 3, 9, 9), (0, 2, 5)))
    judges = sorted(rng.sample(ACCOUNTS, rng.choice((1, 2, 2, 4))))
    return {
        **BOUNTY,
        "terms": {
            **BOUNTY["terms"], "sponsor_ref": rng.choice(ACCOUNTS[:2]), "context_ref": rng.choice((None, _ref("d"))),
            "reward_atoms": rng.choice(amounts[1:]), "minimum_submission_bond_atoms": rng.choice(amounts[:5]),
            "deadline_epoch_s": deadline, "challenge_window_seconds": window, "accepted_verifier_refs": judges,
        },
        "policy": {
            **BOUNTY["policy"], "minimum_bounty_atoms": rng.choice(amounts),
            "treasury_ref": rng.choice(("t", ACCOUNTS[0])),
            "minimum_submission_bond_atoms": rng.choice(amounts[:4]), "challenge_resolution_seconds": resolution,
            "minimum_challenge_deposit_atoms": rng.choice(amounts[:4]),
            "slashable_findings": rng.choice((["fake"],) * 20 + (["fake", "wrong"], ["wrong"], [""])),
        },
    }  # fmt: skip


def _random_move(rng: random.Random, book: Any) -> Raw:
    """A move that fits the book more often than not."""
    state, terms = book.state, book.bounty.terms
    phase = state.phase.value
    judge = ACCOUNTS.index(rng.choice(sorted(terms.accepted_verifier_refs)))
    pending = [entry for entry in state.submissions if entry.status.value == "pending"]
    verified = [entry for entry in state.submissions if entry.status.value == "verified"]
    disputed = [entry for entry in state.challenges if entry.status.value == "open"]
    likely = {
        "draft": ["open"], "payable": ["settle"],
        "open": ["submit"] * (3 if len(state.submissions) < 2 else 1) + ["verify"] * 3 * len(pending)
        + ["challenge", "advance"] * len(verified) + ["resolve"] * 3 * len(disputed),
    }.get(phase, ["settle", "advance"])  # fmt: skip
    kind = rng.choice(likely) if rng.random() < 0.9 else rng.choice(["open", "cancel", "settle", "submit", "resolve"])
    now = book.last_time + rng.choice((0, 0, 0, 0, 0, 1, 1, 3))
    waits = (terms.deadline_epoch_s, terms.challenge_window_seconds, book.bounty.policy.challenge_resolution_seconds)
    if kind == "advance" or rng.random() < 0.02:
        now = max(now, sum(waits[: rng.choice((1, 2, 2, 3, 3, 3))]) + rng.choice((-1, 0, 1, 1, 1)), 0)
    if rng.random() < 0.03:
        now = rng.choice((MAX_TIME_S, max(book.last_time - 1, 0), 0))
    submissions = [entry.submission_id for entry in state.submissions] or ["s1"]
    challenges = [entry.challenge_id for entry in state.challenges] or ["c1"]
    least = max(terms.minimum_submission_bond.atoms, book.bounty.policy.minimum_submission_bond.atoms)
    signer = rng.randrange(4)
    if kind == "submit":
        bond = min(least + rng.choice((0, 0, 1)), MAX_ATOMS) if rng.random() < 0.9 else rng.choice((0, MAX_ATOMS))
        action = _submit(rng.choice(("s1", "s2", "s3")), bond) | {"verifier_ref": ACCOUNTS[judge]}
    elif kind == "verify":
        name = rng.choice(submissions)
        if pending and rng.random() < 0.8:
            name, judge = pending[0].submission_id, ACCOUNTS.index(pending[0].verifier_ref)
        action, signer = _verify(name, rng.random() < 0.7), judge
    elif kind == "challenge":
        deposit = book.bounty.policy.minimum_challenge_deposit.atoms + rng.choice((0, 0, 1, -1))
        deposit = min(max(deposit, 0), MAX_ATOMS)
        action = _challenge(rng.choice(("c1", "c2")), rng.choice(submissions), deposit)
    elif kind == "resolve":
        name = rng.choice(challenges)
        about = {entry.challenge_id: entry.submission_id for entry in state.challenges}.get(name)
        judges = [entry.verifier_ref for entry in state.submissions if entry.submission_id == about]
        action, signer = _resolve(name, rng.random() < 0.5), ACCOUNTS.index(judges[0]) if judges else judge
    else:
        action = kind
        signer = ACCOUNTS.index(terms.sponsor_ref) if kind in ("open", "cancel") else signer
    return _move(action, signer if rng.random() < 0.95 else rng.randrange(4), min(now, MAX_TIME_S))


def _random_story(rng: random.Random) -> tuple[Raw, list[Raw]]:
    """A bounty and signed events, of which some follow each other and some are rivals or refused."""
    bounty = _random_rules(rng)
    book, raws = _read_book(bounty), []
    for _ in range(rng.choice((4, 8, 16, 24))):
        raw = raw_event(book, _random_move(rng, book))
        if raw in raws:
            continue
        raws.append(raw)
        [signed_event] = _read_events([raw])
        decision = events.apply_market_event(book, *signed_event)
        if not isinstance(decision, Reject) and rng.random() < 0.85:
            book = decision.next_state
    return bounty, raws


def _random_log(rng: random.Random, bounty: Raw, raws: list[Raw], damaged: bool) -> list[list[Any]]:
    log = [[number, raw["occurred_at"] + rng.choice((0, 0, 0, 1, 1000))] for number, raw in enumerate(raws)]
    if not damaged:
        return log
    for _ in range(rng.choice((1, 1, 2, 3))):
        at, to = rng.randrange(len(log)), rng.randrange(len(log))
        kind = rng.randrange(6)
        if kind == 0 and len(log) > 1:
            del log[at]
        elif kind == 1:
            log.insert(to, list(log[at]))
        elif kind == 2:
            log.insert(to, log.pop(at))
        elif kind == 3:
            log[at] = [log[at][0], rng.choice((-1, 0, raws[log[at][0]]["occurred_at"] - 1, MAX_TIME_S))]
        elif kind == 4:
            log[at], log[to] = log[to], log[at]
        elif rng.random() < 0.3:
            log[at] = [*log[at][:2], rng.choice((ref_of(bounty), _ref("9"), ref_of(raws[0])))]
    return log


@cache
def _stories_to_change() -> list[tuple[Raw, list[Raw]]]:
    """Always the same ones."""
    rng = random.Random(0)
    return [_random_story(rng) for _ in range(300)]


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.3:
        return ["market_events.bounty", _damagers()[0](rng, rng.choice((0.0, 0.7)))]
    if kind < 0.6:
        return ["market_events.event", _random_event(rng)]
    bounty, raws = _random_story(rng) if rng.random() < 0.1 else rng.choice(_stories_to_change())
    if kind < 0.95:
        return ["market_events.history", bounty, raws, _random_log(rng, bounty, raws, rng.random() < 0.7)]
    return ["market_events.replays", bounty, raws, [_random_log(rng, bounty, raws, True) for _ in range(3)]]
