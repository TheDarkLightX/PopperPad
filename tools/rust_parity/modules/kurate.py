"""Kurate searches: what is asked for, what comes back, and the objects that are stored."""

from __future__ import annotations

import json
import random
from collections.abc import Iterator
from typing import Any

from damage import A_REF, Damager, extremes, long_lists, long_texts, neighbours, problems, single_damages
from popperpad.discovery import kurate

B_REF = "sha256:" + "b" * 64
BASE = "https://kurate.org"
REQUEST: dict[str, Any] = {
    "search": "a b&c", "categories": ["math.AG", "cs.AI"], "date_range": "30d", "sort_key": "novelty",
    "sort_dir": "asc",
    "limit": 2, "offset": 3,
}
PLAIN: dict[str, Any] = {
    "search": "", "categories": [], "date_range": "all", "sort_key": "score", "sort_dir": "desc", "limit": 40,
    "offset": 0,
}
ROW: dict[str, Any] = {
    "paper_id": "p/1 é", "title": " A title ", "category": "cs.AI", "categories": ["cs.AI", "cs.LG"],
    "authors": ["Ada", " Bob"],
    "published": "2026", "arxiv_id": "2608.01234v12",
    "ratings": {"score": 8.125, "rigor": 9, "novelty": None, "clarity": "7.5"},
}


class _Response:
    def __init__(self, status: int, body: bytes) -> None:
        self.status = status
        self.body = body

    def read(self, limit: int) -> bytes:
        return self.body[:limit]

    def __enter__(self) -> _Response:
        return self

    def __exit__(self, *_: object) -> None:
        return None


def _fetch(base_url: str, request: dict[str, Any], timeout: int, response: list[Any] | None) -> kurate.KurateBatch:
    """``response`` is the status, the text and how many spaces follow it, or nothing when there is no connection."""

    def opener(_request: object, *, timeout: int) -> _Response:
        if response is None:
            raise OSError
        status, text, spaces = response
        return _Response(status, text.encode() + b" " * spaces)

    return kurate.fetch_kurate_candidates(**request, timeout_seconds=timeout, opener=opener, base_url=base_url)


def _show(batch: kurate.KurateBatch) -> dict[str, Any]:
    return {
        "request_uri": batch.request_uri, "query": batch.query, "candidates": list(batch.candidates),
        "raw_response": len(batch.raw_response), "raw_response_ref": batch.raw_response_ref,
        "snapshot_ref": batch.snapshot_ref,
    }


def _failure(*arguments: Any) -> dict[str, Any] | None:
    """What the shell stores when a search fails."""
    try:
        _fetch(*arguments)
    except kurate.KurateAdapterError as error:
        return kurate.build_failure_object(request=arguments[1], code=error.code, detail=error.detail)
    return None


def _row(row: Any) -> None:
    _fetch(BASE, REQUEST, 1, [200, json.dumps({"rows": [row]}), 0])


CHECKS = {
    "row": _row,
    "candidate": kurate.validate_discovery_candidate,
    "batch": kurate.validate_discovery_batch,
    "failure": kurate.validate_discovery_failure,
}
CALLS = {
    "fetch": lambda *arguments: _show(_fetch(*arguments)),
    "failure": _failure,
    "batch_object": lambda request, text, refs: kurate.build_batch_object(
        _fetch(BASE, request, 60, [200, text, 0]), candidate_refs=refs
    ),
    "check": lambda kind, value: CHECKS[kind](value),
    "problems": lambda kind, value, damages: problems(value, damages, CHECKS[kind]),
}


def _text(*rows: Any, **rest: Any) -> str:
    return json.dumps({"dataset": "live", "total": len(rows), "rows": list(rows), **rest}, ensure_ascii=False)


_BATCH = _fetch(BASE, REQUEST, 60, [200, _text(ROW, {**ROW, "paper_id": "2", "arxiv_id": "abcv0"}), 0])
OBJECTS: dict[str, dict[str, Any]] = {
    "candidate": _BATCH.candidates[0],
    "batch": kurate.build_batch_object(_BATCH, candidate_refs=[A_REF, B_REF]),
    "failure": kurate.build_failure_object(request=REQUEST, code="CODE", detail="detail"),
}

# For each setting of a request: values that are taken, refused or read as text.
SETTINGS: dict[str, tuple[Any, ...]] = {
    "search": (None, "", " x ", "x" * 256, "é" * 256, "x" * 257, 5, 0, True, 1.5, ["a"], {"a": None},
    "a+b/c?d=e&f~g_h-i.j%", "\u2003\x1fx\x85"),
    "categories": (
        None, 5, 1.5, True, "", "ba b", {"b": 1, "a": 2}, [""], [" b ", "a", "b", ""], ["a b"], ["a\n"], ["x" * 64],
        ["x" * 65], ["é"], [5, None, True],
        [["a"]], [f"c{number}" for number in range(16)], [f"c{number}" for number in range(17)], ["A.z_0-9"],
    ),
    "date_range": (None, "", "  ", "all", " 7d ", "a_b-C9", "x" * 32, "x" * 33, "a.b", "7d\nx", "é", 7, 0.0, ["7d"]),
    "sort_key": (None, "", " ", " rigor ", "published", "Score", "foundationality", 1, ["score"], {"it's": '"'},
    "é\u2028"),
    "sort_dir": (None, "", " ", " ASC\n", "Desc", "up", "ΑΣ", "ΣΑΣ Σ", "İ", 0, True, [1]),
    "limit": (None, 0, 1, 40, 41, -1, True, 1.0, "1", 2**64, [1]),
    "offset": (None, 0, 1_000_000, 1_000_001, -1, True, 0.0, "0", 2**64),
}
BASES = (
    "", "https://kurate.org/", "https://kurate.org//", "HTTPS://kurate.org", "https://kurate.org/x?y#z",
    "http://kurate.org", "https://kurate.org:443",
    "https://u@kurate.org", "https://kurate.orgx", "//kurate.org", "kurate.org", "\x00 https:\t//kurate\n.org",
    "https://[::1", "https://KURATE.org", "https://a\u2100[", "https://a@[b@::1]", "https://kurate.org/" + "é" * 3_880,
)
URIS = (
    "https://kurate.org/paper/x", "https://kurate.org/paper/x#", "https://kurate.org/paper/x?",
    "https://kurate.org/paper/x#f", "https://kurate.org/paper/x?q",
    "https://kurate.org/paper/x?#?", "HTTPS://kurate.org/paper/x", "https://Kurate.org/paper/x",
    "https://u:p@kurate.org/paper/x", "https://kurate.org",
    "https:/kurate.org/paper/x", "https:kurate.org/paper/x", "://kurate.org/paper/x", "1https://kurate.org/paper/x",
    "hé://kurate.org/paper/x",
    "h+-.1://kurate.org/paper/x", "https://kurate.org\\paper/x", "ht\ntps://kur\tate.org/paper\r/x",
    "\x00\x1f https://kurate.org/paper/x", "\x7fhttps://kurate.org/paper/x",
    "https://kurate.org?/paper/x", "https://kurate.org#/paper/x", " https://kurate.org/paper/x",
    "https://kurate.org/paper/x ",
    # hosts in brackets
    "https://[/x", "https://]/x", "https://[]/x", "https://][/x", "https://[::1]/x", "https://[::1]:1/x",
    "https://[::1]1/x", "https://a[::1]/x", "https://a@[::1]/x",
    "https://[::1]@a/x", "https://[a]@1.2.3.4/x", "https://[a]@v1.x:1/x", "https://[a]@:1/x", "https://[1.2.3.4]/x",
    "https://[01.2.3.4]/x", "https://[1.2.3.256]/x",
    "https://[v1.x]/x", "https://[v.x]/x", "https://[v1.]/x", "https://[vg.x]/x", "https://[v1]/x", "https://[V1.x]/x",
    "https://[v1.é]/x", "https://[::1%a]/x",
    "https://[::1%]/x", "https://[::1%a%b]/x", "https://[1.2.3.4%a]/x", "https://[1:2:3:4:5:6:7:8]/x",
    "https://[1:2:3:4:5:6:7::]/x", "https://[1:2:3:4:5:6:7:8::]/x",
    "https://[1::2::3]/x", "https://[::1.2.3.4]/x", "https://[1.2.3.4::]/x", "https://[12345::]/x", "https://[:1::]/x",
    "https://['\"]/x", "https://[é]/x", "https://[:::]/x",
    # hosts that Unicode normalization would split
    *(f"https://kurate.org{character}/x" for character in
      "\u2047\u2048\u2049\u2100\u2101\u2105\u2106\u2a74\ufe13\ufe16\ufe55\ufe56\ufe5f\ufe6b\uff03\uff0f\uff1a\uff1f\uff20é½ﬁ．"),
    "https://a'\uff0f\"@b/x", "https://kurate.org/\uff0f",
)
NUMBERS = (
    0, 10, 11, -1, 2**70, 0.0, -0.0, 10.0, 10.001, 0.001, 0.0005, 9.9995, 1e-7, 1e300, "8.5", " 8.5\n", "8_5e-1", "_5",
    "", "x", "1e", "1e1", "1E+1", "+1", "--1",
    "1.2.3", ".5", "5.", ".", "-0", "-0.001", "inf", "-Infinity", "nan", "sNaN12", "nanx", "infinit", "٣", "٣.٥", "3٫5",
    "1 2", "1\x00", "\x1f3\u2003",
    "1.00000000000000000000000000004", "1.0000000000000000000000004", "9.9999999999999999999999999999",
    "10.0000000000000000000000000001", "10.000",
    "1.00000000000000000000000000005", "0.00000000000000000000000000000001", "1e-1000026", "1e-1000029", "5e-1000030",
    "6e-1000030", "15e-1000030", "1e-99999999",
    "0e99999999", "0e999999999999999999", "0e1000000000000000000", "1e999999999999999999", "10e999999999999999999",
    "1e-1999999999999999997", "1e-1999999999999999998",
    "1e99999999999999999999999999", "0.5e1000000000000000000", True, [], ["1"], {}, {"$decimal": "1"},
)
BODIES = (
    "", "null", "[]", "{}", '{"rows":{}}', '{"rows":[]}', '{"rows":[1]}', '{"rows":[],"rows":[]}',
    '{"rows":[],"total":1e401}', '{"rows":[],"total":NaN}',
    '{"rows":[],"total":0.50,"dataset":{"b":[1.0,null],"a":"é"},"timing":1}', '{"rows":[],"total":{"$decimal":"0.50"}}',
    '{"rows":[{},{},{}]}', "x",
)


def cases() -> Iterator[list[Any]]:
    good = [200, _text(ROW, {**ROW, "paper_id": "2"}, timing_ms=3.14159), 0]
    empty = [200, '{"rows":[]}', 0]
    yield ["kurate.fetch", BASE, REQUEST, 20, good]
    yield ["kurate.fetch", BASE, PLAIN, 60, [299, _text(), 0]]
    yield ["kurate.fetch", BASE, REQUEST, 1, [200, _text(ROW, ROW), 0]]
    for body in BODIES:
        yield ["kurate.fetch", BASE, REQUEST, 1, [200, body, 0]]
    for base in BASES:
        yield ["kurate.fetch", base, REQUEST, 1, empty]
    for name, values in SETTINGS.items():
        for value in values:
            yield ["kurate.fetch", BASE, {**PLAIN, name: value}, 1, empty]
    long = [f"{number:02d}" + "x" * 62 for number in range(16)]
    encoded = {**PLAIN, "search": "\U0001f600" * 238, "categories": long}
    room = 4_096 - len(_uri(encoded))
    for more in (room, room + 1):
        yield ["kurate.fetch", BASE, {**encoded, "search": encoded["search"] + "x" * more}, 1, empty]
    # Each limit with the one after it, and each problem with the next one, which must stay unseen.
    for timeout in (0, 1, 60, 61):
        yield ["kurate.fetch", BASE, PLAIN, timeout, empty]
    broken = {
        "search": "x" * 257, "categories": [f"é{number}" for number in range(17)], "date_range": "é", "sort_key": "x",
        "sort_dir": "x", "limit": 0, "offset": -1,
    }
    yield ["kurate.fetch", "x", {**PLAIN, **broken}, 0, None]
    for start in range(len(broken) + 1):
        yield ["kurate.fetch", BASE, {**PLAIN, **dict(list(broken.items())[start:])}, 0, None]
    yield ["kurate.fetch", BASE, {**PLAIN, "categories": ["é"], "date_range": "é"}, 0, None]
    limit = 4 * 1024 * 1024
    bodies = ([199, "x", 0], [300, "x", 0], [404, "", 0], [200, "x", limit - 1], [200, "x", limit])
    for response in (None, *bodies):
        yield ["kurate.fetch", BASE, PLAIN, 1, response]
        yield ["kurate.failure", BASE, PLAIN, 1, response]
    yield ["kurate.failure", BASE, REQUEST, 20, good]
    for refs in ([A_REF, B_REF], [A_REF, A_REF], [A_REF], [A_REF, "x"], [A_REF, B_REF, B_REF]):
        yield ["kurate.batch_object", REQUEST, good[1], refs]

    yield ["kurate.problems", "row", ROW, single_damages(ROW)]
    yield ["kurate.problems", "row", ROW, [[[["ratings", "rigor"], number]] for number in NUMBERS]]
    taken = [number for number in NUMBERS if problems(ROW, [[[["ratings", "rigor"], number]]], _row) == [None]]
    for start in range(0, len(taken), 16):  # the numbers that are taken, sixteen to a row
        ratings = dict(zip(kurate.KURATE_METRICS, taken[start : start + 16], strict=False))
        rated = {**ROW, "ratings": ratings}
        yield ["kurate.fetch", BASE, REQUEST, 1, [200, _text(rated), 0]]
    yield ["kurate.problems", "row", ROW, neighbours(ROW, _row)]
    yield ["kurate.problems", "row", ROW, [
        *long_texts([], paper_id=128, title=10_000, published=128), [[["published"], " " + "x" * 128 + "\u2003"]],
        *([[[name], "x", length]] for name in ("arxiv_id", "category") for length in (64, 65)),
        *long_lists(["authors"], 1_024, 512), *([[["categories"], ["x"], length]] for length in (64, 65)),
    ]]
    yield from _object_cases()


def _object_cases() -> Iterator[list[Any]]:
    candidate, batch, failure = OBJECTS.values()
    for kind, value in OBJECTS.items():
        extra = [[["b"], 1], [["a"], 1]]
        yield ["kurate.problems", kind, value, [
            [], *([change] for change in extra), [*extra, [["schema"]]], [*extra, [["authority"]]],
            *single_damages(value),
        ]]
        yield ["kurate.problems", kind, value, neighbours(value, CHECKS[kind])]
    yield ["kurate.problems", "candidate", candidate, [
        *long_texts(["paper"], title=10_000, published=128),
        *([[["paper", "primary_category"], "x", length]] for length in (64, 65)),
        *long_lists(["paper", "authors"], 1_024, 512),
        *([[["paper", "categories"], ["x"], length]] for length in (64, 65)),
        *_renamed(candidate, "provider_id", ("x" * 128, "x" * 129, "a/b?c#d%e~f_g-h.i j", "\n", "é")),
        *_renamed(candidate, "arxiv_id", ("x" * 64, "x" * 65, "ab", "abc", "a:b", "123", "a\nb")),
        *_renamed(candidate, "arxiv_id", ("v1v2", "av0", "av10", "av1x", "aV2", "av01", "v12")),
        *extremes(["assessment", "metrics_milli"], rigor=10_000), *extremes(["selection"], position=1_000_040),
        *([[["assessment", "scale", "maximum"], number]] for number in (10_000.0, 9_999)),
        *([[["selection", "sort_key"], name]] for name in ("published", "score", "asc")),
        [[["selection", "sort_dir"], "desc"]],
        *([[["provenance", "api_uri"], f"{BASE}/api/{path}"]] for path in ("papers-list", "papers-list?", "papers?q")),
    ]]
    yield ["kurate.problems", "candidate", candidate, [
        *([*_renamed(candidate, "provider_id", ("x",))[0], [["provenance", "paper_uri"], uri]] for uri in URIS),
        *([[["provenance", "paper_uri"], "é", length]] for length in (4_096, 4_097)),
    ]]
    yield ["kurate.problems", "batch", batch, [
        *([[["request", name], value]] for name, values in SETTINGS.items() for value in values),
        *([[["request", "limit"], limit], [["request_uri"], _uri({**REQUEST, "limit": limit})]] for limit in (1, 40)),
        [[["candidate_refs"], [A_REF, A_REF]]], [[["candidate_refs"], []]],
        [[["candidate_refs"], [f"sha256:{number:064}" for number in range(41)]]],
        [[["non_claims"], batch["non_claims"][::-1]]], [[["non_claims"], batch["non_claims"][:2]]],
        [
            [["request", "limit"], 1], [["request_uri"], _uri({**REQUEST, "limit": 1})], [["non_claims"], []],
        ],
        [
            [["request", "limit"], 40], [["request_uri"], _uri({**REQUEST, "limit": 40})],
            [["candidate_refs"], [f"sha256:{number:064}" for number in range(40)]],
        ],
    ]]
    yield ["kurate.problems", "failure", failure, [
        *long_texts(["request"], search=2_048, date_range=256), *long_lists(["request", "categories"], 64, 256),
        *extremes(["request"], limit=2**31 - 1),
        *([[["request", "offset"], number]] for number in (-(2**31), -(2**31) - 1)),
        *long_texts(["error"], code=128, detail=1_024),
    ]]


def _uri(request: dict[str, Any]) -> str:
    return _fetch(BASE, request, 1, [200, '{"rows":[]}', 0]).request_uri


def _renamed(candidate: dict[str, Any], name: str, texts: tuple[str, ...]) -> list[list[Any]]:
    """The candidate under another identifier, with everything that has to follow it."""
    damages = []
    for text in texts:
        paper = {**candidate["paper"], name: text}
        base = kurate._VERSION_SUFFIX_RE.sub("", paper["arxiv_id"])
        damages.append([
            [["paper", name], text], [["paper", "arxiv_id_base"], base], [["work_key"], f"arxiv:{base}"],
            [["candidate_key"], f"kurate:{paper['provider_id']}:{paper['arxiv_id']}"],
            [["provenance", "paper_uri"], f"{BASE}/paper/{kurate.urllib.parse.quote(paper['provider_id'], safe='')}"],
        ])
    return damages


_DAMAGERS: dict[str, Damager] = {}


def _variant(rng: random.Random, kind: str, damaged: float) -> Any:
    if kind not in _DAMAGERS:
        value = {"row": ROW, "request": REQUEST}.get(kind) or OBJECTS[kind]
        check = CHECKS.get(kind) or (lambda request: _fetch(BASE, request, 1, [200, '{"rows":[]}', 0]) and None)
        _DAMAGERS[kind] = Damager(value, check)
    return _DAMAGERS[kind](rng, damaged)


def _number(rng: random.Random) -> Any:
    if rng.random() < 0.3:
        return rng.choice(NUMBERS)
    length = rng.choice((1, 2, 3, 4, 27, 28, 29, 30, 40))
    digits = "".join(rng.choice("0123456789" if rng.random() < 0.6 else "059") for _ in range(length))
    point = rng.randrange(3)
    text = f"{digits[:point]}.{digits[point:]}" if rng.random() < 0.8 else digits
    if rng.random() < 0.3:
        text += f"e{rng.choice((-1, 1, 3, -3, -28, -1000026, -1000025, 400, -400))}"
    return text


def random_call(rng: random.Random) -> list[Any]:
    kind = rng.random()
    if kind < 0.5:
        name = rng.choice(list(OBJECTS))
        return ["kurate.check", name, _variant(rng, name, 0.7)]
    request = _variant(rng, "request", 0.2)
    if not isinstance(request, dict) or request.keys() != REQUEST.keys():
        request = REQUEST
    if rng.random() < 0.1:
        name = rng.choice(list(SETTINGS))
        request = {**request, name: rng.choice(SETTINGS[name])}
    rows = []
    for number in range(rng.randrange(3)):
        row = _variant(rng, "row", 0.2)
        if isinstance(row, dict) and rng.random() < 0.9:
            row["paper_id"] = f"paper {number}"
        if isinstance(row, dict) and rng.random() < 0.5:
            row["ratings"] = {rng.choice(kurate.KURATE_METRICS): _number(rng) for _ in range(rng.randrange(3))}
        rows.append(row)
    text = _text(*rows, extra=rng.random())
    if rng.random() < 0.1:
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice(("", " ", ",", '"', "}", "]", "0", "e5", ".5")) + text[at + rng.randrange(2):]
    response = None if rng.random() < 0.02 else [rng.choice((200,) * 30 + (199, 204, 300, 503)), text, 0]
    base = rng.choice(BASES) if rng.random() < 0.05 else BASE
    call = "kurate.failure" if rng.random() < 0.1 else "kurate.fetch"
    return [call, base, request, rng.choice((1, 20, 60)) if rng.random() < 0.95 else 0, response]
