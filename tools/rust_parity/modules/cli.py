"""The program's command lines: exit code, output and errors, and what each command leaves in the pad's folder.

The steps are those of ``modules.market_book`` and ``["command", arguments, input]``. In the arguments ``PAD`` stands
for the folder that holds the pad.
"""

from __future__ import annotations

import json
import random
from collections.abc import Iterator
from itertools import pairwise
from pathlib import Path
from typing import Any

import popperpad.cli_market
import popperpad.market_book
from cryptography.hazmat.primitives.serialization import Encoding, NoEncryption, PrivateFormat
from modules import gamification, market_book, pad
from modules import literature as papers
from modules.market_book import LOST, START, _with
from modules.market_events import ACCOUNTS, ALICE, BOB, JUDGE, KEYS, SPONSOR
from modules.pad import BASE, EDGES, HYPOTHESES, OBJECTS, C, E, H, K, R, _hypothesis, _semantic, file_of, ref_of
from popperpad.canonical import canonical_json_bytes
from popperpad.schemas import LOG_SCHEMA_V1


class Session(market_book.Session):
    def __init__(self, root: Path) -> None:
        super().__init__(root)
        popperpad.cli_market.time = popperpad.market_book.time


def run(steps: list[list[Any]]) -> list[dict[str, Any]]:
    usual = popperpad.market_book.time, popperpad.cli_market.time
    try:
        return pad.run(steps, Session)
    finally:
        popperpad.market_book.time, popperpad.cli_market.time = usual


CALLS = {"run": run}
IN_PAD = ["--pad", "PAD/pad"]


def _bytes(given: Any) -> bytes:
    return given if isinstance(given, bytes) else json.dumps(given).encode()


def _raw(*arguments: str, given: Any = b"") -> list[Any]:
    return ["command", list(arguments), _bytes(given).hex()]


def _do(*arguments: str, given: Any = b"") -> list[Any]:
    return _raw(*IN_PAD, *arguments, given=given)


def _file(name: str, content: Any) -> list[Any]:
    return ["write", name, _bytes(content).hex()]


def _pem(signer: int) -> bytes:
    return KEYS[signer].private_bytes(Encoding.PEM, PrivateFormat.PKCS8, NoEncryption())


def _key(signer: int) -> list[str]:
    return ["--key", f"PAD/{signer}.pem"]


NEW_YEAR = 1_767_225_600
TERMS = _with(market_book.TERMS, deadline_epoch_s=NEW_YEAR + 600, challenge_window_seconds=300)
OFFER = ref_of(TERMS)
SIGNERS = [_file(f"{signer}.pem", _pem(signer)) for signer in range(len(KEYS))]
FULL = [["init"], ["commit", {"objects": OBJECTS}]]
OPEN = _do("market", "open", *_key(SPONSOR), "--bounty", "-", given=TERMS)
SHOW = _do("market", "show")
EVENTS = [
    {**gamification.EVENT, "agent_ref": agent, "point_delta": points, "point_kind": kind, "event_kind": event}
    for agent, points, kind, event in (
        ("ann", 5, "xp", "curation_used"), ("ann", 7, "xp", "boundary_found"), ("bob", 9, "streak", "curation_used"), ("bob", 2, "xp", "curation_used"),
    )
]  # fmt: skip
# Four transfers in a row.
ROW = [_hypothesis(f"row-{number}", [R[0]]) for number in range(4)]
STEPS = [_semantic(ref_of(one), ref_of(other), "↦", [R[0]], [E[0]]) for one, other in pairwise([HYPOTHESES[0], *ROW])]


# Recipes whose program never starts, and claims that they are for.
UNABLE = [
    {**pad._recipe("needs", "support"), "requires": ["no such program"]}, {**pad._recipe("gone", "support"), "argv": ["no such program", "é"]},
    {**pad._recipe("path", "refute"), "requires_paths": ["/no/such/path"]}, {**pad._recipe("odd", "refute"), "expect": {"stdout_regex": "("}},
    {**pad._recipe("empty", "neutral"), "argv": ["true"]}, {**pad._recipe("lost", "support"), "stdin": {"ref": LOST}}, {**pad._recipe("bad", "support"), "expect": {"stderr_regex": "(?a)(?u)a"}},
]  # fmt: skip
CLAIMS = [_hypothesis(name, [ref_of(UNABLE[at]) for at in places]) for name, places in (("a", (0, 1, 1)), ("b", (2, 3)), ("c", (4,)), ("d", ()), ("e", (0, 6)))]


def _submit(signer: int, *more: str, bond: int | str = 50, recipe: str = R[0], evidence: str = E[0], judge: str = ACCOUNTS[JUDGE]) -> list[Any]:
    return _do(
        "market", "submit", *_key(signer), OFFER, "--recipe", recipe, "--verifier", judge, "--evidence", evidence,
        "--bond", str(bond), *more,
    )  # fmt: skip


def _dispute(signer: int, of: str, *more: str, deposit: int = 100, finding: str = "") -> list[Any]:
    finding = finding or TERMS["policy"]["slashable_findings"][0]
    return _do("market", "challenge", *_key(signer), OFFER, of, "--finding", finding, "--evidence", E[1], "--deposit", str(deposit), *more)


def _judge(what: str, of: str, verdict: str, signer: int = JUDGE) -> list[Any]:
    return _do("market", what, *_key(signer), OFFER, of, verdict)


def _stories() -> Iterator[list[Any]]:
    yield [_raw(), _raw("--help"), _raw("init", "--help"), _raw("market"), _raw("nothing"), *(_do(command) for command in (
        "init", "checkpoint", "query", "status", "provenance", "plan-checks", "transfer-paths", "gamification-leaderboard", "doctor", "prove", "refute",
        "literature-import", "add", "blob-put", "blob-get", "initialize", "ini",
    ))]  # fmt: skip
    # Where the pad is.
    yield [
        _raw("--pad", "PAD/a", "init"), _raw("init", "--pad", "PAD/b/"), _raw("--pad", "PAD/a", "init", "--pad", "PAD/c/./d//e"),
        _raw("--pad=PAD/f", "init"), _raw("init", "--pa", "PAD/g"), _raw("init", "--pad", "PAD/h", "--pad", "PAD/i/../j"),
        _raw("--pad", "PAD/k", "market", "show"), _raw("--pad", "PAD/k", "market", "--pad", "PAD/l", "show"),
        _raw("market", "show", "--pad", "PAD/a"), _file("file", b""), _raw("--pad", "PAD/file", "init"),
        _raw("--pad", "PAD/file/pad", "query"), _raw("--pad", "PAD/file", "market", "show"), ["make_folder", "real"],
        ["link", "alias", "real"], _raw("--pad", "PAD/alias/pad", "init"), _raw("--pad", "PAD/alias/pad", "market", "show"),
        _raw("--pad"), _raw("--pad", "init"), _raw("help"), _raw("market", "help"), _raw("--pad", "/proc/none/of/this", "init"),
    ]  # fmt: skip
    # Objects and blobs.
    yield [
        _do("add", "--json", "-", given=BASE[0]), _file("o.json", BASE[1]), _do("add", "--json", "PAD/o.json"),
        _do("add", "--js", "PAD/o.json"), _do("add", "--json=PAD/o.json"), _do("add", "--json", "PAD/none"), _do("add", "--json", "PAD"),
        *(_do("add", "--json", "-", given=given) for given in (
            b"", b"{", b"[1]", b"\xff", b'{"a": 1}\r\n x', b'{"a": \r1}\r\r?', b"\xef\xbb\xbf{}", {"schema": "x"}, {"schema": 1},
            {**BASE[0], "name": 1}, pad.FLOATS, b"[]", b"[1.5]", b"1", b"null", b'"x"', b"{}",
        )),
        _do("blob-put", "--path", "-", given=b"\0\xff"), _file("b", b"blob"), _do("blob-put", "--path", "PAD/b", "--media-type", "é"),
        _do("blob-put", "--path", "PAD/b", "--media-type="), _do("blob-put", "--path", "PAD/none"), _do("blob-put", "--path", "PAD/b", "--media", "x"),
        *(_do("blob-get", ref_of_bytes, "--out", out) for ref_of_bytes in (_blob_ref(b"\0\xff"), _blob_ref(b"blob"), LOST, "x") for out in ("-", "PAD/out")),
        _do("blob-get", "--out", "PAD/./x/../out/", _blob_ref(b"blob")), _do("blob-get", _blob_ref(b"blob"), "--out", "PAD"),
        _do("blob-get", _blob_ref(b"blob"), "--out", "PAD/no/folder"), _do("blob-get", _blob_ref(b"blob"), "--out", "/dev/full"),
        ["link", "to", "new"], _do("blob-get", _blob_ref(b"blob"), "--out", "PAD/to"),
        _do("blob-get", _blob_ref(b"blob"), "--out", "PAD//b"), _do("checkpoint"), _do("query"), _do("checkpoint", "x"),
    ]  # fmt: skip
    # What a full pad says.
    yield [
        *FULL, *(_do(what, claim, *context) for what in ("status", "provenance") for claim in (*H, LOST, "x", K[0]) for context in ([], ["--context", C])),
        *(_do("provenance", H[0], *more) for more in (["--coalesce-receipt-reads"], ["--coal", "--context", C], ["--coalesce-receipt-reads=1"])),
        _do("status", H[0], "--context", "x"), _do("status", H[0], "--con", C), _do("status", H[0], H[1]), _do("status", H[0], "--context="),
        *(_do("transfer-paths", "--from", H[0], "--to", H[2], *more) for more in (
            [], ["--max-depth", "1"], ["--max-depth", "0"], ["--max-depth", "-1"], ["--max-depth", str(2**70)], ["--max-depth", str(-(2**70))],
            ["--require-validated"], ["--require-validated", "--max-depth=1"], ["--max-depth", "x"], ["--max-depth", ""], ["--max-depth", "1.0"],
            ["--max-depth", " 1_0 "], ["--max-depth", "+2"], ["--max-depth", "٣"], ["--max-depth", "1__0"], ["--max-depth", "_1"], ["--max", "1"],
            ["--max-depth", "\xa01"], ["--max-depth", "1\x1c"],
        )),
        _do("transfer-paths", "--from", H[0], "--to", H[0]), _do("transfer-paths", "--from", LOST, "--to", "x"),
        _do("transfer-paths", "--to", H[0]), ["records"], ["commit", {"objects": [*ROW, *STEPS]}],
        *(_do("transfer-paths", "--from", H[0], "--to", ref_of(ROW[-1]), *more) for more in ([], ["--max-depth", "3"], ["--max-depth", "4"])),
    ]  # fmt: skip
    yield [
        *FULL, *(_do("query", *more) for more in (
            [], ["--limit", "3"], ["--limit", "0"], ["--limit", "-5"], ["--limit", str(2**70)], ["--schema", " popperpad/recipe/v1\n"],
            ["--schema", "popperpad/hypothesis/v1", "--limit", "2"], ["--schema", "none"], ["--schema", ""], ["--schema", "popperpad/edge/v1"],
            ["--schema", "x", "--schema", "popperpad/context/v1"], ["--limit"], ["--limit", "1", "--limit", "2"], ["x"],
        )),
        _do("doctor"), _do("doctor", "--no-strict"), ["remove", file_of(H[0])], ["write", file_of(R[0]), "7b"], _do("query"),
        _do("doctor"), _do("doctor", "--no-strict"), _do("doctor", "--no"), _do("doctor", "x"), *market_book._record({"schema": 1, "title": [1]}, "t"),
        *market_book._record([], "t", obj_schema=None), _do("query", "--limit", "0"),
        *(["append", {"schema": LOG_SCHEMA_V1, "created_at": "t", "obj_ref": C, **more}] for more in ({"op": "add_object"}, {"op": "x", "obj_schema": "s"})),
        _do("query"), _do("query", "--schema", "s"), ["add_bytes", "pad/log.jsonl", "7b"], _do("query"),
        _do("checkpoint"), _do("status", H[0]),
    ]  # fmt: skip
    # Checks that start no program, so that no time and no program's hash is in the evidence.
    yield [
        ["init"], ["commit", {"objects": [*BASE, *UNABLE, *CLAIMS]}], *(_do(what, ref_of(claim), *context) for what in ("prove", "refute") for claim in CLAIMS for context in ([], ["--context", C])),
        *(_do("status", ref_of(claim)) for claim in CLAIMS), *(_do("prove", *more) for more in ([], [LOST], ["x"], [C], [ref_of(CLAIMS[0]), "--context", "x"], [ref_of(CLAIMS[0]), "--con", C], ["--context="])),
        *(step for refs in ([LOST], "x", 1, True, None, {ref_of(UNABLE[0]): 1}, [1, ref_of(UNABLE[0])], [C]) for step in (["store", {**CLAIMS[0], "check_recipe_refs": refs}], _do("prove", ref_of({**CLAIMS[0], "check_recipe_refs": refs})))),
        _do("doctor"), ["records"], ["visitor", "00"], _do("prove", ref_of(CLAIMS[0])), ["verify"],
    ]  # fmt: skip
    # Which checks to run.
    yield [
        ["init"], ["commit", {"objects": BASE}], *(_do("plan-checks", *more) for more in (
            [H[0]], H, [*H, "--context", C], [H[0], H[0]], [LOST], ["x"], [], [H[0], H[1], "--pending-cost", "1"], [*H, "--pending-cost", "0"],
            [*H, "--pending-cost", "-1"], [*H, "--regret-budget", "0"], [*H, "--regret-budget", "-1"], [*H, "--regret-budget", str(2**70)],
            [*H, "--cost", f"{R[0]}=7"], [*H, "--cost", f"{R[0]}=7", "--cost", f"{R[0]}=1"], [*H, "--cost", f"{R[0]}=0"], [H[0], "--cost", "x=1"],
            *([H[0], "--cost", cost] for cost in ("x", "x=", "=1", "x=-1", "x= 1", "x=1=1", "x=٣", "x=²", "x=1_0", "")),
            [H[0], "--cost", f"{R[0]}=1", "--cost", "bad"], ["--pending-cost", "2", "--", H[0]],
        )),
        ["commit", {"objects": EDGES}], _do("plan-checks", *H), _do("plan-checks", H[2]),
    ]  # fmt: skip
    yield [["init"], _do("gamification-leaderboard"), *(_do("add", "--json", "-", given=event) for event in EVENTS), *(_do("gamification-leaderboard", *more) for more in (
        [], ["--point-kind", "xp"], ["--point-kind", ""], ["--domain", EVENTS[0].get("domain_ref", LOST)], ["--domain", LOST],
        ["--event-kind", "curation_used"], ["--event-kind", "curation_used", "--event-kind", "boundary_found"], ["--event-kind", "x"], ["--limit", "1"], ["--limit", "0"], ["--limit", "-1"],
    )), *market_book._record({**EVENTS[0], "point_delta": "x"}, "t"), *market_book._record([], "t", obj_schema=EVENTS[0]["schema"]),
        _do("gamification-leaderboard")]  # fmt: skip
    # What others found.
    yield [
        *(_do("literature-import", "--provider", provider, "--input", "-", given=given) for provider, given in (
            ("citracer", papers.CITRACER), ("mosaic", papers.MOSAIC), ("mosaic", papers.CITRACER), ("citracer", b"{"), ("citracer", b"\xff"), ("other", b""),
        )),
        _file("a/export.json", papers.CITRACER), *(_do("literature-import", "--input", name, "--provider", "citracer") for name in (
            "PAD/a/export.json", "PAD/a/./export.json/", "PAD/a//export.json", "PAD/none.json", "PAD/a", "PAD/a/..", "PAD/a/export.json/x", "/", ".", "",
        )),
        ["records"],
    ]  # fmt: skip
    yield [
        _file("citracer", papers.CITRACER), _file("mosaic", papers.MOSAIC), _file("none", b"{"), _import(), _import(),
        _import("mosaic", {"--provider": "mosaic", "--import-id": "a" * 128, "--importer-id": "0-", "--receipt": "PAD/receipt"}),
        _import("mosaic"), _import("none"), _import(changes={"--artifact": "PAD/lost"}), _import(changes={"--artifact": "PAD"}),
        _import(changes={"--artifact": "PAD/mosaic"}), _import(changes={"--receipt": "PAD/none/x"}), _import(changes={"--pad": "PAD/none"}),
        *(_import(changes={name: None}) for name in IMPORT), _import(changes={"--provider": "x"}), _import(changes={"--artifact-sha256": "x"}),
        *(_import(changes={name: value}) for name in ("--import-id", "--importer-id") for value in ("", "A", "a" * 129, "a_b", "a\n", "é", "0")),
        ["add_bytes", "pad/log.jsonl", "7b"], _import(), ["remove", "pad/log.jsonl"], ["make_folder", "pad/log.jsonl"], _import(),
        ["importer", ["--help"]], ["importer", []],
    ]  # fmt: skip
    # The market.
    yield [
        *START, *SIGNERS, *(_do("market", "account", *_key(signer)) for signer in range(4)), OPEN, OPEN, SHOW, _submit(ALICE), _submit(BOB), _submit(ALICE, "--id", "x"),
        _judge("verify", "s1", "--accept"), _judge("verify", "s2", "--reject"), SHOW, _dispute(BOB, "s1"), _dispute(ALICE, "x"), _judge("resolve", "c1", "--uphold"),
        _do("market", "advance", *_key(BOB), OFFER), _do("market", "settle", *_key(BOB), OFFER), _do("market", "cancel", *_key(SPONSOR), OFFER),
        _do("market", "show", OFFER), _do("market", "show", LOST), _do("market", "show", H[0]), ["records"],
    ]  # fmt: skip
    yield [
        *START, *SIGNERS, OPEN, _judge("verify", "s1", "--accept"), _submit(ALICE, "--evidence", E[0], "--evidence", E[1]), _judge("verify", "s1", "--accept", ALICE),
        _judge("verify", "s1", "--accept"), _judge("resolve", "c1", "--reject"), _dispute(BOB, "s1", deposit=0), _dispute(BOB, "s1", finding="x"),
        _dispute(BOB, "s1", "--id", "mine"), _judge("resolve", "mine", "--reject", BOB), _judge("resolve", "mine", "--reject"),
        _do("market", "advance", *_key(BOB), OFFER), SHOW, _raw("market", "show", *IN_PAD), _judge("verify", "s1", "--uphold"),
        _do("market", "verify", *_key(JUDGE), OFFER, "s1"), _do("market", "verify", *_key(JUDGE), OFFER, "s1", "--accept", "--reject"),
        _do("market", "resolve", *_key(JUDGE), OFFER, "mine", "--uphold", "--uphold"),
    ]  # fmt: skip
    yield [*START, *SIGNERS, OPEN, _do("market", "cancel", *_key(ALICE), OFFER), _do("market", "cancel", *_key(SPONSOR), OFFER), SHOW, ["market"]]
    yield [
        *START, *SIGNERS, OPEN, *(_submit(ALICE, *more, **fields) for more, fields in (
            ([], {"bond": -1}), ([], {"bond": 2**128}), ([], {"bond": 2**128 - 1}), ([], {"bond": "x"}), ([], {"bond": -1, "evidence": LOST}), ([], {"bond": -1, "evidence": H[0]}), ([], {"bond": 49}),
            (["--artifact", LOST], {"bond": -1}), (["--artifact", "x"], {"bond": -1}), (["--artifact", H[0], "--artifact", H[0]], {}), (["--id", ""], {}),
            (["--id", "x" * 257], {}), (["--id", "a b"], {}), ([], {"recipe": "x"}), ([], {"judge": ACCOUNTS[BOB]}), ([], {"evidence": H[0]}), ([], {"recipe": "x", "bond": -1}),
        )),
        _dispute(BOB, "s1", deposit=-1), _dispute(BOB, "s1", deposit=2**128), _dispute(BOB, "s1", finding=""), SHOW,
        ["visitor", "00"], _submit(BOB), _do("market", "advance", *_key(BOB), LOST), _do("market", "submit", *_key(BOB), OFFER),
    ]  # fmt: skip
    # Keys, terms and pads that are not what they should be.
    yield [
        *START, *SIGNERS, _file("bad.pem", b"x"), *(_do("market", "account", "--key", key) for key in ("PAD/bad.pem", "PAD/none.pem", "PAD", "PAD/./0.pem", "PAD//0.pem/")),
        *([*step[:1], [word.replace("PAD/1.pem", "PAD/none") for word in step[1]], *step[2:]] for step in (_submit(ALICE, bond=-1), _dispute(ALICE, "s1", deposit=-1))),
        _do("market", "keygen", "--out", "PAD/0.pem"), _do("market", "keygen", "--out", "PAD/no/folder.pem"), _do("market", "keygen"),
        _do("market", "open", "--key", "PAD/none.pem", "--bounty", "PAD/none"), _do("market", "open", *_key(SPONSOR), "--bounty", "PAD/none"),
        _file("terms", TERMS), _do("market", "open", *_key(ALICE), "--bounty", "PAD/terms"), _do("market", "open", *_key(SPONSOR), "--bounty", "PAD/./terms"),
        *(_do("market", "open", *_key(SPONSOR), "--bounty", "-", given=given) for given in (
            b"", b"{", b"\xff", b"[]", b"1", b"\0", b"\0" * 5, b"\0" + b"1", b"1\0", b"\xc2 ", b"\xef\xbb\xbf\xef\xbb\xbf{}", b"\xff\xfe\xff\xfe{\0}\0", b"\xe0\xa0 ", b"\xf4 ", b"\xf5", b"1\xc2", *(json.dumps(TERMS).encode(encoding) for encoding in ENCODINGS),
            *(json.dumps(TERMS).encode(encoding) + cut for encoding in ENCODINGS[1:] for cut in (b"\0", b"\xff\xff", b"\xff" * 4, b"\xd8\0\xd8", b"\0\x11\0\0", b"\0\0\x11\0")),
            *(mark + json.dumps(TERMS).encode(encoding) for mark, encoding in ((b"\xfe\xff", "utf-16-be"), (b"\0\0\xfe\xff", "utf-32-be"))),
        )),
        _file("odd", b"{"), _do("market", "open", *_key(SPONSOR), "--bounty", "PAD/./odd"), SHOW,
    ]  # fmt: skip
    first = file_of(OFFER)
    for damage in (["remove", first], ["write", first, "7b7d"], ["write", first, "ff"], ["replace", "pad/log.jsonl", "2026", "2027"], ["add_bytes", "pad/log.jsonl", "7b"]):
        yield [*START, *SIGNERS, OPEN, damage, SHOW, _do("market", "show", OFFER), _submit(ALICE), _do("market", "settle", *_key(BOB), OFFER), OPEN]
    # Events from elsewhere, also from the future.
    yield [
        *START, *SIGNERS, ["open_bounty", market_book.TERMS, SPONSOR, 1], *market_book._moves("submit s1"), OPEN, SHOW,
        ["put_object", {**TERMS, "asset": "x" * 257}], ["commit", {"objects": [_opening(253_402_000_000)]}], SHOW,
        *market_book._record(_opening(253_402_000_000), "9999-12-30T00:00:00Z"), SHOW,
    ]  # fmt: skip
    yield [*START, ["put_object", TERMS], *market_book._record(_opening(NEW_YEAR + 480), "2026-01-01T00:08:00Z"), *[SHOW] * 9]
    # What a bounty asks for if its policy asks for more than its terms, and one whose challenges take longer.
    slow = {**TERMS, "policy": {**TERMS["policy"], "challenge_resolution_seconds": 3_600}}
    strict = {**TERMS["policy"], "minimum_bounty_atoms": 10**6, "minimum_submission_bond_atoms": 10**5, "minimum_challenge_deposit_atoms": 0}
    offer = ref_of(slow)
    yield [
        *START, *SIGNERS, ["put_object", {**TERMS, "policy": strict}], SHOW, _do("market", "open", *_key(SPONSOR), "--bounty", "-", given=slow),
        *([*step[:1], [offer if one == OFFER else one for one in step[1]], *step[2:]] for step in (_submit(ALICE), _judge("verify", "s1", "--accept"), _dispute(BOB, "s1"))),
        SHOW,
    ]  # fmt: skip
    # An event that came too early counts once it is recorded again.
    book, times = market_book.open_book(market_book.OFFER, market_book.parse_bounty(market_book.TERMS)), [market_book.RECORDED_AT(0, second) for second in (4, 6)]
    opening = market_book._event(book, market_book.MOVES["open"])
    opened = market_book.events.events.apply_market_event(book, ref_of(opening), market_book.events.events.parse_market_event(opening)).next_state
    submit = market_book._event(opened, market_book.MOVES["submit s1"])
    yield [
        *START, market_book.OPEN, *(step for time in times for step in (["commit", {"objects": [submit], "created_at": time}], SHOW)),
    ]  # fmt: skip


ENCODINGS = ("utf-8-sig", "utf-16", "utf-16-le", "utf-16-be", "utf-32", "utf-32-le", "utf-32-be")


def _opening(time: int) -> Any:
    book = market_book.open_book(OFFER, market_book.parse_bounty(TERMS))
    return market_book.raw_event(book, {**market_book.MOVES["open"], "occurred_at": time})


def _blob_ref(data: bytes) -> str:
    return pad.sha256_bytes(data)


NUMBERS = ("0", "1", "2", "3", "-1", "+1", " 2 ", "1_0", "x", "", "1.0", "-", "--", "٣", str(2**64), str(-(2**64)), str(2**128))
TEXTS = ("", "x", "xp", "badge", "é", "-", "a b", "popperpad/edge/v1", "popperpad/recipe/v1", "=", "x=1")
REFS = (*H, *H, *R[:2], *E[:2], *K[:2], C, OFFER, LOST, "x", "", "-1")
FILES = ("-", "PAD/terms", "PAD/export", "PAD/o.json", "PAD/0.pem", "PAD/1.pem", "PAD/none", "PAD/pad", "PAD/../x/none", "")
COSTS = (*(f"{recipe}={cost}" for recipe in R[:3] for cost in (0, 1, 5)), "x", "x=", "x=-1")
# What each command takes: what stands on its own, and its options, first those that it needs.
GRAMMAR: dict[str, tuple[tuple[tuple[str, ...], ...], dict[str, tuple[str, ...] | None], int]] = {
    "init": ((), {}, 0),
    "add": ((), {"--json": FILES}, 1),
    "blob-put": ((), {"--path": FILES, "--media-type": TEXTS}, 1),
    "blob-get": ((REFS,), {"--out": ("-", "PAD/out", "PAD/no/out", "PAD")}, 1),
    "status": ((REFS,), {"--context": (C, C, LOST, "x")}, 0),
    "provenance": ((REFS,), {"--context": (C, C, LOST, "x"), "--coalesce-receipt-reads": None}, 0),
    "doctor": ((), {"--no-strict": None}, 0),
    "prove": (((LOST, "x", "", C, R[0], ref_of(CLAIMS[0])),), {"--context": (C, LOST, "x")}, 0),
    "refute": (((LOST, "x", "", C, R[0], ref_of(CLAIMS[1])),), {"--context": (C, LOST, "x")}, 0),
    "plan-checks": ((REFS,), {"--context": (C, LOST), "--pending-cost": NUMBERS, "--regret-budget": NUMBERS, "--cost": COSTS}, 0),
    "checkpoint": ((), {}, 0),
    "query": ((), {"--schema": TEXTS, "--limit": NUMBERS}, 0),
    "transfer-paths": ((), {"--from": REFS, "--to": REFS, "--max-depth": NUMBERS, "--require-validated": None}, 2),
    "gamification-leaderboard": ((), {"--point-kind": TEXTS, "--domain": REFS, "--event-kind": TEXTS, "--limit": NUMBERS}, 0),
    "literature-import": ((), {"--provider": ("citracer", "mosaic", "mosaic", "x"), "--input": FILES}, 2),
    "kurate-discover": ((), {
        "--search": TEXTS, "--category": TEXTS, "--date-range": TEXTS, "--sort-key": ("score", "published", "x"), "--sort-dir": ("asc", "desc", "x"), "--limit": NUMBERS, "--offset": NUMBERS, "--timeout-seconds": NUMBERS,
    }, 0),
}
TRUST: dict[str, tuple[str, ...] | None] = {"--root": (LOST, LOST, "x"), "--trust-key": ("0" * 64, "x")}
NODE: dict[str, tuple[str, ...] | None] = {"--api": ("http://127.0.0.1:1", "x"), "--timeout": NUMBERS}
FOLDERS = ("PAD/a", "PAD/a", "PAD/b", "PAD/pad", "PAD/none", "PAD/terms", "PAD")
SHARING: dict[str, tuple[tuple[tuple[str, ...], ...], dict[str, tuple[str, ...] | None], int]] = {
    "bundle export": ((REFS,), {"--out": FOLDERS, "--all": None, "--key": ("PAD/0.pem", "PAD/none"), "--id": TEXTS, "--previous": REFS}, 1),
    "bundle verify": ((FOLDERS,), {}, 0),
    "bundle import": ((FOLDERS,), TRUST, 1),
    "adapter ipfs publish": ((FOLDERS,), {"--api": NODE["--api"], "--receipt": FILES[1:-1], "--timeout": NUMBERS}, 2),
    "adapter ipfs verify": ((FILES[1:-1],), NODE, 1),
    "adapter ipfs import": ((FILES[1:-1],), {"--api": NODE["--api"], **TRUST, **NODE}, 1),
}  # fmt: skip
SIGNER = {"--key": ("PAD/0.pem", "PAD/1.pem", "PAD/2.pem", "PAD/3.pem", "PAD/3.pem", "PAD/none")}
BOUNTIES = (OFFER, OFFER, OFFER, OFFER, OFFER, LOST, H[0], "x")
ENTRIES = ("s1", "s1", "s2", "s3", "c1", "c2", "x", "")
FINDINGS = (*TERMS["policy"]["slashable_findings"], "x")
MARKET: dict[str, tuple[tuple[tuple[str, ...], ...], dict[str, tuple[str, ...] | None], int]] = {
    "account": ((), SIGNER, 1),
    "open": ((), {**SIGNER, "--bounty": ("-", "PAD/terms", "PAD/none")}, 2),
    "submit": ((BOUNTIES,), {**SIGNER, "--recipe": tuple(R[:3]), "--verifier": tuple(ACCOUNTS[2:]), "--evidence": tuple(E),
                             "--bond": ("50", "50", "60", "60", *NUMBERS), "--artifact": REFS, "--id": ENTRIES}, 5),
    "verify": ((BOUNTIES, ENTRIES), {**SIGNER, "--accept": None, "--reject": None}, 2),
    "challenge": ((BOUNTIES, ENTRIES), {**SIGNER, "--finding": FINDINGS, "--evidence": tuple(E), "--deposit": ("100", "100", *NUMBERS), "--id": ENTRIES}, 4),
    "resolve": ((BOUNTIES, ENTRIES), {**SIGNER, "--uphold": None, "--reject": None}, 2),
    "advance": ((BOUNTIES,), SIGNER, 1),
    "settle": ((BOUNTIES,), SIGNER, 1),
    "cancel": ((BOUNTIES,), SIGNER, 1),
    "show": ((BOUNTIES,), {}, 0),
}  # fmt: skip


IMPORT = {
    "--pad": "PAD/pad", "--artifact": "PAD/citracer", "--artifact-sha256": _blob_ref(_bytes(papers.CITRACER)), "--provider": "citracer",
    "--receipt": "PAD/new/receipt.json", "--import-id": "one", "--importer-id": "two",
}  # fmt: skip


def _import(name: str = "citracer", changes: dict[str, str | None] | None = None) -> list[Any]:
    data = {"citracer": papers.CITRACER, "mosaic": papers.MOSAIC, "none": b"{"}[name]
    given = {**IMPORT, "--artifact": f"PAD/{name}", "--artifact-sha256": _blob_ref(_bytes(data)), **(changes or {})}
    return ["importer", [word for option, value in given.items() if value is not None for word in (option, value)]]


def _random_command(rng: random.Random) -> list[Any]:
    commands = rng.choices((MARKET, GRAMMAR, SHARING), (6, 3, 1))[0]
    in_market = commands is MARKET
    name = rng.choice(sorted(commands))
    alone, options, needed = commands[name]
    chosen = [*list(options)[:needed], *(option for option in list(options)[needed:] if rng.random() < 0.3)]
    if rng.random() < 0.05 and options:
        chosen = rng.choices(list(options), k=rng.randrange(5))
    if name in ("verify", "resolve") and rng.random() < 0.95:
        chosen = ["--key", rng.choice(list(options)[1:])]
    given = [[rng.choice(values)] for values in alone if rng.random() < 0.97]
    if name == "plan-checks":
        given = [[rng.choice(REFS[:8]) for _ in range(rng.choice((1, 2, 3)))]]
    for option in chosen:
        given.append(_random_option(rng, option, options[option]))
    # The Rust program also takes refs that an option stands between.
    has_list = name in ("plan-checks", "bundle export")
    if rng.random() < 0.05 and not has_list:
        given.append([rng.choice(("x", "", "-x", "--x", "-1", "--pad", "--help", "-h"))])
    rng.shuffle(given)
    words = [*name.split(), *(word for words in given for word in words)]
    words = ["market", *words] if in_market else words
    at = 0 if has_list or rng.random() < 0.9 else rng.randrange(len(words) + 1)
    if name.startswith("adapter") and 0 < at < 3:
        at = 0  # The Rust program takes the pad there too.
    words[at:at] = ["--pad", "PAD/pad"] if rng.random() < 0.95 else ["--pad=PAD/pad", "--pad", rng.choice(("PAD/other", "PAD/terms"))]
    given = rng.choice((TERMS, BASE[0], papers.CITRACER, b"x")) if name != "open" else TERMS
    return ["command", words, _bytes(given).hex() if "-" in words else ""]


def _random_option(rng: random.Random, option: str, values: tuple[str, ...] | None) -> list[str]:
    if rng.random() < 0.05:
        option = option[: rng.randrange(2, len(option) + 1)]
    if values is None:
        return [option]
    return [f"{option}={rng.choice(values)}"] if rng.random() < 0.1 else [option, rng.choice(values)]


def random_call(rng: random.Random) -> list[Any]:
    files = [*SIGNERS, _file("terms", TERMS), _file("export", rng.choice((papers.CITRACER, papers.MOSAIC))), _file("o.json", BASE[0])]
    steps = [*rng.choice((START, START, FULL)), ["commit", {"objects": [*UNABLE, *CLAIMS]}], *files, *([OPEN] if rng.random() < 0.9 else [])]
    steps += [_submit(rng.choice((ALICE, BOB))) for _ in range(rng.choice((0, 1, 1, 2)))]
    steps += [_judge("verify", "s1", rng.choice(("--accept", "--accept", "--reject"))) for _ in range(rng.choice((0, 1, 1)))]
    steps += [_dispute(BOB, "s1") for _ in range(rng.choice((0, 0, 1)))]
    return ["cli.run", [*steps, *(_random_command(rng) for _ in range(rng.randrange(4, 16)))]]


def cases() -> Iterator[list[Any]]:
    for story in _stories():
        yield ["cli.run", story]
