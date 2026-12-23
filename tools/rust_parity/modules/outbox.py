"""Committed effects, their acknowledgements, and the journal that holds these."""

from __future__ import annotations

import json
import random
import re
from collections.abc import Iterator
from itertools import pairwise
from types import SimpleNamespace
from typing import Any

import session
from parity import line

from modules import commit as commit_plans
from modules.commit import A_REF, B_REF, TEXT, random_json
from popperpad.core import outbox
from popperpad.core.outbox import CommittedEffect, DeliveryAcknowledgement, DeliveryAttempt, OutboxSnapshot
from popperpad.core.result import Reject
from popperpad.core.values import freeze_json, thaw_json


def _effect(shown: list[Any]) -> CommittedEffect:
    effect_id, commit_record_hash, kind, payload = shown
    return CommittedEffect(effect_id, commit_record_hash, kind, freeze_json(payload))


def _show_effect(effect: CommittedEffect) -> list[Any]:
    return [effect.effect_id, effect.commit_record_hash, effect.kind, thaw_json(effect.payload)]


def _acknowledgement(shown: dict[str, Any]) -> DeliveryAcknowledgement:
    return DeliveryAcknowledgement(**{**shown, "delivery_receipt": freeze_json(shown["delivery_receipt"])})


def _show_acknowledgement(value: DeliveryAcknowledgement) -> dict[str, Any]:
    names = ("effect_id", "commit_record_hash", "handler_id", "delivered_at", "previous_ack_hash", "ack_hash")
    return {**{name: getattr(value, name) for name in names}, "delivery_receipt": thaw_json(value.delivery_receipt)}


def _shown(result: Any) -> Any:
    if isinstance(result, Reject):
        return {"reject": result.code, "details": thaw_json(result.details)}
    if isinstance(result, tuple):
        return [_show_acknowledgement(item) for item in result]
    if isinstance(result, outbox.PendingOutbox):
        return [_show_effect(effect) for effect in result.effects]
    return {"acknowledgement": _show_acknowledgement(result), "json": thaw_json(result.as_json())}


def _attempt(effect_id: str, status: str, acknowledgement_hash: str, error: str) -> list[str]:
    attempt = DeliveryAttempt(effect_id, status, acknowledgement_hash, error)
    return [attempt.effect_id, attempt.status, attempt.acknowledgement_hash, attempt.error]


def _pending(effects: list[Any], acknowledgements: list[Any]) -> Any:
    snapshot = OutboxSnapshot(tuple(map(_effect, effects)), tuple(map(_acknowledgement, acknowledgements)))
    return _shown(outbox.pending_outbox(snapshot))


def _plan(effect: list[Any], handler_id: str, delivered_at: str, receipt: Any, previous: str) -> Any:
    return _shown(
        outbox.plan_acknowledgement(
            effect=_effect(effect),
            handler_id=handler_id,
            delivered_at=delivered_at,
            delivery_receipt=freeze_json(receipt),
            previous_ack_hash=previous,
        )
    )


def _committed_effects(records: list[Any]) -> list[Any]:
    log = SimpleNamespace(verify=lambda: None, iter_raw_records=lambda: iter(records))
    return [_show_effect(effect) for effect in session.outbox_on_disk(log, b"").committed_effects()]


CALLS = {
    "pending": _pending,
    "plan": _plan,
    "verify_chain": lambda chain: _shown(outbox.verify_ack_chain(tuple(map(_acknowledgement, chain)))),
    "attempt": _attempt,
    "read_journal": lambda text: _shown(session.outbox_on_disk(None, text.encode()).journal.acknowledgements()),
    "committed_effects": _committed_effects,
    "session": session.run,
}


C_REF = "sha256:" + "c" * 64
EFFECT = [A_REF, B_REF, "k", {"v": 1}]
NOT_REFS = ("x", A_REF[:-1], A_REF + "\n", A_REF.upper())

NOTE = {"schema": "popperpad/log_record/v1", "op": "note", "created_at": "t"}
STEPS: dict[str, list[Any]] = {
    "append": ["append", NOTE],
    "commit": ["commit", {"created_at": "t", "outbox": [["notify", {"v": 1}]]}],
    "replay": ["publish"],
    "ack0": ["acknowledge", 0, "h", "t", {}],
    "ack1": ["acknowledge", 1, "h", "t", {}],
    "tamper": ["replace", "log", '"t"', '"u"'],
    "repair": ["replace", "log", '"u"', '"t"'],
    "tamper_ack": ["replace", "journal", '"h"', '"x"'],
    "reopen": ["reopen"],
}
QUESTIONS: list[list[Any]] = [["verify"], ["head"], ["pending"], ["journal_head"]]
# Every history of at most five of these steps answers all later questions like one of 162 of them. Whenever two of
# the 162 differ, one of 17 ways to go on shows it, and these histories contain each of the 17 after both sides of a
# pair that nothing before it tells apart.
HISTORIES = (
    "append tamper repair append",
    "append tamper replay",
    "append append append",
    "append append tamper repair append",
    "append append tamper tamper repair",
    "append append commit tamper tamper repair",
    "append commit append tamper tamper repair",
    "append commit tamper repair",
    "append commit tamper tamper repair repair",
    "append commit commit tamper tamper repair repair",
    "append tamper commit replay",
    "append commit ack0",
    "commit replay",
    "commit append tamper",
    "commit append ack0",
    "commit commit tamper",
    "commit tamper commit",
    "commit ack0 ack1",
    "commit ack0 tamper_ack ack0",
    "commit ack0 tamper repair ack1",
    "commit commit ack0 ack0",
    "commit commit ack1 ack0",
    "commit commit ack0 ack1 ack1",
    "commit commit commit ack0 ack1 ack1",
    "commit commit ack0 tamper repair ack0",
    "commit commit ack1 tamper repair ack0",
    "commit commit ack0 ack1 tamper repair ack1",
    "commit commit reopen tamper commit",
    "commit commit reopen commit",
)


def _asked(history: list[list[Any]]) -> list[Any]:
    """All questions after each step."""
    return ["outbox.session", [call for step in history for call in (step, *QUESTIONS)]]


def _acknowledged(effect: list[Any], previous: str = "", receipt: Any = None, handler_id: str = "h") -> dict[str, Any]:
    return _plan(effect, handler_id, "t", receipt or {}, previous)["acknowledgement"]


def _chain(*effects: list[Any], receipt: Any = None) -> list[dict[str, Any]]:
    chain: list[dict[str, Any]] = []
    for effect in effects:
        chain.append(_acknowledged(effect, chain[-1]["ack_hash"] if chain else "", receipt))
    return chain


def _pending_cases() -> Iterator[list[Any]]:
    other = [B_REF, A_REF, "l", {}]
    changed = [
        [C_REF, *EFFECT[1:]],
        [A_REF, C_REF, "k", {"v": 1}],
        [A_REF, B_REF, "l", {"v": 1}],
        [A_REF, B_REF, "k", {"v": 2}],
        [A_REF, B_REF, "k", {"v": True}],
    ]
    for effects in ([], [EFFECT], [other, EFFECT], [EFFECT, other, EFFECT], *([EFFECT, effect] for effect in changed)):
        yield ["outbox.pending", effects, []]
    for ref in NOT_REFS:
        yield ["outbox.pending", [[ref, *EFFECT[1:]]], []]
        yield ["outbox.pending", [[A_REF, ref, "k", {}]], []]
    yield ["outbox.pending", [["x", "x", "k", {}]], []]
    for effect in (
        ["", B_REF, "k", {}],
        [A_REF, "", "k", {}],
        [A_REF, B_REF, "", {}],
        ["", "", "", {}],
        [A_REF, "", "", {}],
        [A_REF, B_REF, "", {"v": 0.5}],
    ):
        yield ["outbox.pending", [effect], []]
    good = _acknowledged(EFFECT, receipt={"v": 1})
    for change in (
        {},
        {"handler_id": "i"},
        {"delivered_at": "u"},
        {"previous_ack_hash": "x"},
        {"ack_hash": "x"},
        {"delivery_receipt": {"v": True}},
        {"delivery_receipt": {}},
    ):
        yield ["outbox.pending", [other, EFFECT], [good, {**good, **change}]]
    for change in (
        {"effect_id": "x"},
        {"effect_id": C_REF},
        {"commit_record_hash": C_REF},
        {"effect_id": C_REF, "commit_record_hash": C_REF},
        {"effect_id": B_REF},
    ):
        yield ["outbox.pending", [other, EFFECT], [{**good, **change}]]
    yield ["outbox.pending", [other, EFFECT], [good, _acknowledged(other)]]
    names = [("effect_id", ""), ("commit_record_hash", ""), ("handler_id", ""), ("delivered_at", ""), ("ack_hash", "")]
    for changes in (
        [names[0]],
        *pairwise(names),
        [names[-1]],
        [("previous_ack_hash", "")],
        [("delivery_receipt", {"v": 0.5}), names[0]],
    ):
        yield ["outbox.pending", [EFFECT], [{**good, **dict(changes)}]]


def _nested(levels: int) -> dict[str, Any]:
    value: dict[str, Any] = {}
    for _ in range(levels - 1):
        value = {"a": value}
    return value


def _plan_cases() -> Iterator[list[Any]]:
    good: dict[str, Any] = {"effect": EFFECT, "handler": "h", "at": "t", "receipt": {"b": [1, None], "a": TEXT}, "previous": ""}
    wrong = [("effect", ["x", "x", "k", {}]), ("effect", [A_REF, "x", "k", {}]), ("handler", ""), ("at", ""), ("previous", "x")]
    for changes in (
        [],
        [("previous", C_REF)],
        [("effect", [A_REF, B_REF, "l", {}])],
        [("handler", TEXT), ("at", TEXT)],
        [("receipt", {"v": 0.5})],
        [wrong[0]],
        *pairwise(wrong),
        [wrong[-1]],
    ):
        yield ["outbox.plan", *{**good, **dict(changes)}.values()]
    for ref in NOT_REFS[1:]:
        yield ["outbox.plan", *{**good, "previous": ref}.values()]
    for levels in range(125, 131):
        yield ["outbox.plan", *{**good, "receipt": _nested(levels)}.values()]
        yield ["outbox.verify_chain", [{**_acknowledged(EFFECT), "delivery_receipt": _nested(levels)}]]
        deep = [A_REF, B_REF, "k", _nested(levels)]
        yield ["outbox.plan", *{**good, "effect": deep}.values()]


def _journal_cases() -> Iterator[list[Any]]:
    second, third = [B_REF, A_REF, "l", {}], [C_REF, A_REF, "l", {}]
    chain = _chain(EFFECT, second, third)
    one, two, three = chain
    for links in ([], [one], chain, [two], [one, three], [two, one], [one, one], _chain(EFFECT, second, EFFECT)):
        yield ["outbox.verify_chain", links]
    for name in one:
        yield ["outbox.verify_chain", [one, {**two, name: {"v": 1} if name == "delivery_receipt" else C_REF}]]
        yield ["outbox.read_journal", line({key: value for key, value in one.items() if key != name}) + "\n"]
        for value in (None, 1.5, [], {"v": 0.5}, {"v": 1}, ""):
            yield ["outbox.read_journal", line({**one, name: value})]
    first, last = line(one), line(two)
    unescaped = _acknowledged(EFFECT, receipt={"text": "\u0085\u2028\u2029\x1c"})
    for text in (
        "",
        "\n",
        " \n\x1c\n\u2003\n",
        f"{first}\n{last}\n",
        f"{first}\r\n\r\n{last}\r",
        f"{first}\n\n{{",
        f"{first}\r\n\r\n{{",
        f"\r\r{first}\r{{",
        f"{first}\n{last}x\n",
        f"\u00a0{first}",
        f"\n{last}",
        f"{last}\n{first}\n",
        "[]",
        "1",
        "null\n",
        '\r{"a":\r1}',
        "\ufeff{}",
        "[1,\n",
        "1" * 4_301,
        json.dumps(unescaped, ensure_ascii=False),
    ):
        yield ["outbox.read_journal", text]


def _effect_cases() -> Iterator[list[Any]]:
    good: dict[str, Any] = {
        "schema": "popperpad/log_record/v2",
        "op": "commit_bundle",
        "record_hash": B_REF,
        "outbox": [{"effect_id": A_REF, "kind": "k", "payload": {"v": 1}}],
    }
    effect = good["outbox"][0]
    records: list[Any] = [good, 1, None, [], NOTE]
    for name in ("schema", "op", "record_hash", "outbox"):
        records += [{key: value for key, value in good.items() if key != name}]
        records += [{**good, name: value} for value in (None, 1, "", "x", [], {}, {"a": 1}, A_REF + "\n")]
    for name in effect:
        rows = [
            {key: value for key, value in effect.items() if key != name},
            *({**effect, name: value} for value in (None, 1, "", [], {}, {"v": 0.5})),
        ]
        records += [{**good, "outbox": [row]} for row in rows]
    records += [{**good, "outbox": [effect, row]} for row in (None, 1, "x", [], {})]
    # The hash is checked before anyone looks for effects.
    records += [{"schema": good["schema"], "op": good["op"], "record_hash": "x"}, {**good, "outbox": [], "record_hash": "x"}]
    for record in records:
        yield ["outbox.committed_effects", [record]]
    yield ["outbox.committed_effects", [NOTE, good, {**good, "outbox": [effect, effect]}, good]]


def cases() -> Iterator[list[Any]]:
    yield from _pending_cases()
    yield from _plan_cases()
    yield from _journal_cases()
    yield from _effect_cases()
    for status in ("delivered", "failed", "missing_handler", "already_delivered", "", "x"):
        yield ["outbox.attempt", "e", status, "", TEXT]
    yield ["outbox.attempt", "", "failed", "", ""]
    for history in HISTORIES:
        yield _asked([STEPS[name] for name in history.split()])
    commit = STEPS["commit"]
    yield _asked(
        [
            commit,
            ["acknowledge", 0, "", "t", {}],
            ["acknowledge", 0, "h", "", {}],
            ["acknowledge", 0, "h", "t", {"v": 0.5}],
            ["acknowledge", 0, TEXT, TEXT, {TEXT: [1]}],
        ]
    )
    yield _asked([commit, STEPS["ack0"], ["replace", "journal", "\n", ""], commit, STEPS["ack1"], STEPS["ack0"]])
    yield _asked(
        [
            commit,
            commit,
            STEPS["ack0"],
            STEPS["ack1"],
            ["swap_lines", "journal"],
            ["swap_lines", "journal"],
            ["swap_lines", "log"],
            commit,
        ]
    )
    # A sound journal whose acknowledgement of this effect names another commit.
    effect_id = commit_plans.planned_record({"expected_head": "", **commit[1]})["outbox"][0]["effect_id"]
    foreign = line(_acknowledged([effect_id, C_REF, "notify", {}])) + "\n"
    yield _asked([commit, ["replace", "journal", "", foreign], STEPS["ack0"]])


def _random_effect(rng: random.Random) -> list[Any]:
    payload = {} if rng.random() < 0.5 else {"v": rng.choice((1, 1, True, 2, 0.5 if rng.random() < 0.1 else 3))}
    effect = [rng.choice((A_REF, B_REF, C_REF)), rng.choice((A_REF, A_REF, A_REF, B_REF)), "k", payload]
    if rng.random() < 0.03:
        effect[rng.randrange(3)] = rng.choice(("", "x", *NOT_REFS))
    return effect


def _random_receipt(rng: random.Random) -> dict[str, Any]:
    return {rng.choice(("a", "b", TEXT)): random_json(rng) for _ in range(rng.randrange(3))} if rng.random() < 0.3 else {}


def _random_chain(rng: random.Random) -> list[dict[str, Any]]:
    """The acknowledgements of different effects, sometimes damaged at one place."""
    refs = rng.sample((A_REF, B_REF, C_REF), rng.randrange(4))
    receipt = {"v": rng.choice((1, True, TEXT, None))}
    chain = _chain(*([ref, rng.choice((A_REF, B_REF)), "k", {}] for ref in refs), receipt=receipt)
    if chain and rng.random() < 0.5:
        damaged = rng.randrange(len(chain))
        name = rng.choice(list(chain[0]))
        value: Any = (
            rng.choice(({}, {"v": 1}, {"v": 0.5}))
            if name == "delivery_receipt"
            else rng.choice(("", "x", A_REF, B_REF, chain[0]["ack_hash"]))
        )
        action = rng.randrange(4)
        if action == 0:
            chain[damaged], chain[0] = chain[0], chain[damaged]
        elif action == 1:
            del chain[damaged]
        elif action == 2:
            chain.append(chain[damaged])
        else:
            chain[damaged] = {**chain[damaged], name: value}
    return chain


def is_exempt(text: str) -> bool:
    """A known difference: Rust refuses an escape for half a surrogate pair when it reads it."""
    return bool(re.search(r"\\ud[89a-f]", re.sub(r"\\ud[89ab]..\\ud[c-f]..", "", text), re.IGNORECASE))


def damaged_text(rng: random.Random, text: str) -> str:
    """Another text of lines, with something wrong at up to two places."""
    for _ in range(rng.choice((0, 0, 1, 1, 2))):
        at = rng.randrange(len(text) + 1)
        new = rng.choice(
            ("", " ", "\n", "\r\n", "\r", ",", '"', "}", "[", "0", "é", "\u2028", "\x1c", "\n\u00a0\n", "null", "\n1\n")
        )
        text = text[:at] + new + text[at + rng.choice((0, 0, 1, 40)) :]
    return text


def random_session(rng: random.Random) -> list[list[Any]]:
    changes = [
        ["replace", name, rng.choice(('"t"', '"', "a", "\n", ":")), rng.choice(('"t"', "b", "", "\n", "\r\n", " "))]
        for name in ("log", "journal")
    ]
    steps: list[list[Any]] = []
    for _ in range(rng.randrange(1, 8)):
        name = rng.choice(
            (
                "append",
                "append",
                "commit",
                "commit",
                "commit",
                "replay",
                "ack0",
                "ack1",
                "ack1",
                "tamper",
                "repair",
                "tamper_ack",
                "reopen",
                "other",
            )
        )
        steps.append(
            STEPS[name]
            if name in STEPS
            else rng.choice(
                (
                    *changes,
                    ["swap_lines", "log"],
                    ["swap_lines", "journal"],
                    ["publish", A_REF],
                    ["acknowledge", rng.randrange(3), "h", "u", _random_receipt(rng)],
                )
            )
        )
        if rng.random() < 0.5:
            steps.append(rng.choice(QUESTIONS))
    return [*steps, *QUESTIONS]


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.25:
        effects = [_random_effect(rng) for _ in range(rng.randrange(1, 4))]
        acknowledged = (
            [_acknowledged(rng.choice(effects), receipt={"v": rng.choice((1, True))}) for _ in range(rng.randrange(3))]
            if all(map(_is_sound, effects))
            else []
        )
        return ["outbox.pending", effects, acknowledged if rng.random() < 0.7 else acknowledged + _random_chain(rng)]
    if kind < 0.4:
        words = [rng.choice(("h", "h", "h", TEXT, "")) for _ in range(2)]
        return ["outbox.plan", _random_effect(rng), *words, _random_receipt(rng), rng.choice(("", A_REF, B_REF, "x"))]
    if kind < 0.55:
        return ["outbox.verify_chain", _random_chain(rng)]
    if kind < 0.75:
        end = rng.choice(("\n", "\n", "\r\n", "\r", "\n\n"))
        text = damaged_text(rng, "".join(line(link) + end for link in _random_chain(rng)))
        return random_call(rng) if is_exempt(text) else ["outbox.read_journal", text]
    if kind < 0.9:
        rows = [
            {"effect_id": effect[0], "kind": effect[2], "payload": effect[3]}
            for effect in (_random_effect(rng) for _ in range(rng.randrange(3)))
        ]
        records: list[Any] = [
            {"schema": "popperpad/log_record/v2", "op": "commit_bundle", "record_hash": B_REF, "outbox": rows},
            NOTE,
        ]
        if rng.random() < 0.5:
            place = rng.choice((records[0], *rows))
            place[rng.choice(list(place))] = random_json(rng)
        return ["outbox.committed_effects", rng.sample(records, rng.randrange(1, 3))]
    return ["outbox.session", random_session(rng)]


def _is_sound(effect: list[Any]) -> bool:
    return effect[0] in (A_REF, B_REF, C_REF) and effect[1] in (A_REF, B_REF) and effect[2] == "k" and effect[3].get("v") != 0.5
