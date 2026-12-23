"""Exports of citation and search tools, and the objects that are stored of them."""

from __future__ import annotations

import json
import random
import sys
import unicodedata
from collections.abc import Iterator
from typing import Any

from damage import A_REF, Damager, extremes, long_lists, long_texts, neighbours, problems, single_damages
from popperpad.discovery import literature

B_REF = "sha256:" + "b" * 64
CITRACER: dict[str, Any] = {
    "metadata": {"retrieval_policy": {"kind": " lawful "}},
    "nodes": [
        {
            "id": " a ", "title": " Straße ", "authors": ["A. Author", " B"], "year": 2025, "doi": "DOI: 10.1/X",
            "status": "root", "depth": 0,
            "publication_date": "2025", "keyword_hits": ["hit"], "is_new": True, "abstract": "text", "journal": " ",
            "citation_count": 3,
            "url": "https://x.org",
        },
        {"id": "b", "title": "B", "arxiv_id": "arXiv:2608.00001V2", "extra": 1.50},
    ],
    "edges": [
        {"source": "a", "target": "b", "type": "primary", "depth": 1, "context": "cites"},
        {"source": " b", "target": "a ", "type": "secondary"},
        {"source": "a", "target": "b", "type": " primary ", "depth": 1, "context": " cites", "extra": 1},
    ],
}
MOSAIC: dict[str, Any] = {
    "status": "ok", "query": " q ", "errors": ["late "],
    "papers": [
        {
            "uid": "u", "title": "T", "authors": ["C"], "year": 0, "doi": "10.5/Y", "source": "s",
            "is_open_access": False, "relevance_score": 0.8125,
            "pdf_url": "p", "url": "ftp://x",
        },
        {"title": "T"},
        {"title": "T"},
    ],
}


def _import(provider: str, text: str, source_path: str, spaces: int = 0) -> literature.LiteratureBatch:
    return literature.normalize_literature_export(text.encode() + b" " * spaces, provider=provider,
    source_path=source_path)


def _show(batch: literature.LiteratureBatch) -> dict[str, Any]:
    return {
        "provider": batch.provider, "candidates": list(batch.candidates), "relations": list(batch.relations),
        "warnings": list(batch.warnings),
        "raw_export": len(batch.raw_export), "raw_export_ref": batch.raw_export_ref, "snapshot_ref": batch.snapshot_ref,
        "source_path": batch.source_path,
    }


def _failure(provider: str, text: str, source_path: str) -> dict[str, Any] | None:
    """What the shell stores when an import fails."""
    try:
        _import(provider, text, source_path)
    except literature.LiteratureAdapterError as error:
        return literature.build_failure_object(provider=provider, source_name=source_path, code=error.code,
        detail=error.detail)
    return None


def _batch_object(provider: str, text: str, candidate_refs: list[str], relation_refs: list[str]) -> dict[str, Any]:
    batch = _import(provider, text, "dir/export.json")
    return literature.build_batch_object(batch, candidate_refs=candidate_refs, relation_refs=relation_refs)


CHECKS = {
    "citracer export": lambda value: _import("citracer", json.dumps(value), "") and None,
    "mosaic export": lambda value: _import("mosaic", json.dumps(value), "") and None,
    "candidate": literature.validate_literature_candidate,
    "relation": literature.validate_literature_relation,
    "batch": literature.validate_literature_batch,
    "failure": literature.validate_literature_failure,
}
CALLS = {
    "import": lambda *arguments: _show(_import(*arguments)),
    "failure": _failure,
    "batch_object": _batch_object,
    "receipt_ref": literature.candidate_receipt_ref,
    "check": lambda kind, value: CHECKS[kind](value),
    "problems": lambda kind, value, damages: problems(value, damages, CHECKS[kind]),
}

_CITRACER = _import("citracer", json.dumps(CITRACER), "")
_MOSAIC = _import("mosaic", json.dumps(MOSAIC), "")
OBJECTS: dict[str, dict[str, Any]] = {
    "candidate": _CITRACER.candidates[0],
    "relation": _CITRACER.relations[0],
    "batch": _batch_object("citracer", json.dumps(CITRACER), [A_REF, B_REF], [B_REF, A_REF]),
    "failure": literature.build_failure_object(
        provider=" Mosaic ", source_name="a/b.json", code="CODE", detail="detail"
    ),
}
MOSAIC_CANDIDATE = _MOSAIC.candidates[0]
WARNED = {**OBJECTS["batch"], "warnings": ["late"]}

DOIS = (
    "10.1/X", "doi:10.1/x", "DOI: doi:\n10.1/x", "doi.org/10.1/x", "https://doi.org/10.1/x", "http://dx.doi.org/10.1/x",
    "HTTPS://WWW.DOI.ORG/10.1/x",
    "https://doi.org/ 10.1/x", "dx.doi.org/x", "https://dx.www.doi.org/x", "https://", "https://doi.org",
    "https://doi.org/", "doi:", "doi", "http://doi:x", "www.doi:x",
    "dx.doi:x", "dxxdoi.org/x", "doixorg/x", "ftp://doi.org/x", "httpſ://doi.org/x", "doı:x", "DOİ:x", "ⅾoi:x",
    "doi:\u2003\x1fx", "10.1/ΑΣ", "İ", "", "  ", "x" * 512, "x" * 513,
)
ARXIVS = (
    "2401.1v2", "arXiv: 2401.1V2", "arxiv:arxiv:x", "http://arxiv.org/abs/x", "https://www.arxiv.org/pdf/x.pdf",
    "export.arxiv.org/abs/x.PDF .pdf", "arxiv.org/x",
    "arxiv.org/abs", "arxiv.org/abs/", "arxiv.org/pdf/.pdf", ".pdf", "a.pdfx", "é.pdf", "é", "pdf", "arxıv:x", "xv1v2",
    "xv0", "xv01", "xv1é", "v3", "http://dx.arxiv.org/abs/x", "www.export.arxiv.org/abs/x",
    "arxiv:doi:x", "x" * 128, "x" * 129,
)
TITLES = (
    "STRASSE", "straße", "ẞ", "ı I İ", "ŉ ǰ ΐ ﬃ ᾳ ͅ", "Σςσ", "Ꭰꭰ Ᏸᏸ", "ſµK", "T\u0345", " ", "\x1f", "a\nb",
    "\U00010400\U0001e900",
)
SCORES = (
    "1", "-0", "0", "1.50", "1e3", "1.5e-3", "-1.5E+2", "0e5", "0e-5", "-0.0", '"1_0"', '" ٣.٥ "', '"0x1"', '"1e2"',
    '""', '"nan"', '"-inf"', '"sNaN1"', "true", "[]", "{}",
    '{"$decimal":"1"}', "1e400", "1e407", "1e408", "1e-405", "1e-407", "1e-408", "0." + "0" * 500 + "1",
    "1" + "0" * 450 + "e5",
    '"1e999999999999999999999"', "1e999999999999999999999", "1e-1999999999999999998",
    "12345678901234567890123456789012345678901234567890.5",
    # The digit one of every script.
    *(f'"{character}"' for character in map(chr, range(0x80, sys.maxunicode + 1)) if unicodedata.decimal(character, None) == 1),
)
PATHS = ("", "a.json", "a/b.json", "a/b/", "a/.", "..", "a/..", ".", "/", "//", "a//", "./", " a ", "a\\b", "é/ü")
BODIES = (
    "", "x", "null", "[]", "{}", '{"a":1,"a":2}', '{"a":NaN}', '{"a":1e999}', '{"a":-Infinity}', '{"a":"\\ud800"}',
    '{"status":"ok","papers":[{"title":"\\ud83d\\ude00"}]}',
    '{"status":"ok","papers":{}}', '{"status":"no","papers":[]}', '{"nodes":[],"edges":[]}',
    '{"status":"ok","papers":[]}', '\ufeff{}', "[" * 10_000,
)


def _exports(name: str, exports: dict[str, Any], values: tuple[Any, ...]) -> list[Any]:
    """Imports whose papers hold one of these values each."""
    papers = [{"title": f"T{index}", name: value} for index, value in enumerate(values)]
    return ["literature.import", "mosaic", json.dumps({**exports, "papers": papers}, ensure_ascii=False), ""]


def _is_taken(name: str, value: Any) -> bool:
    return problems({"status": "ok", "papers": [{"title": "T", name: value}]}, [[]], CHECKS["mosaic export"]) == [None]


def cases() -> Iterator[list[Any]]:
    citracer, mosaic = (json.dumps(value, ensure_ascii=False) for value in (CITRACER, MOSAIC))
    yield ["literature.import", " CITRACER\n", citracer, "exports/trace.json"]
    yield ["literature.import", "mosaic", mosaic, "search.json"]
    for provider in ("", "x", " ΑΣ ", "citracer x"):
        yield ["literature.import", provider, "x", ""]
        yield ["literature.failure", provider, "x", "a/b"]
    for path in PATHS:
        yield ["literature.import", "mosaic", '{"status":"ok","papers":[]}', path]
        yield ["literature.failure", " MOSAIC", "x", path]
    yield ["literature.failure", "mosaic", mosaic, ""]
    for body in BODIES:
        for provider in ("citracer", "mosaic"):
            yield ["literature.import", provider, body, ""]
    for spaces in (32 * 1024 * 1024 - 1, 32 * 1024 * 1024):
        yield ["literature.import", "mosaic", "x", "", spaces]
    two = [A_REF, B_REF]
    for refs in (
        [two, [A_REF, A_REF]], [[A_REF], two], [[A_REF, "x"], two], [two, [A_REF]], [two, [A_REF, ""]], [[], []],
    ):
        yield ["literature.batch_object", "citracer", citracer, *refs]

    # The words that identify a work, in every spelling.
    for name, values in (("doi", DOIS), ("arxiv_id", ARXIVS), ("title", TITLES)):
        yield _exports(name, MOSAIC, tuple(value for value in values if _is_taken(name, value)))
        yield ["literature.problems", "mosaic export", MOSAIC, [[[["papers", 0, name], value]] for value in values]]
    for score in SCORES:
        text = f'{{"status":"ok","papers":[{{"title":"T","relevance_score":{score}}}]}}'
        yield ["literature.import", "mosaic", text, ""]
    for url in ("https://a", "http://a", "HTTPS://a", "x", ""):
        for record in ({}, {"doi": "d"}, {"arxiv_id": "a"}, {"doi": "d", "arxiv_id": "a"}):
            text = json.dumps({"status": "ok", "papers": [{"title": "T", "url": url, **record}]})
            yield ["literature.import", "mosaic", text, ""]

    for kind, value in (("citracer export", CITRACER), ("mosaic export", MOSAIC)):
        yield ["literature.problems", kind, value, single_damages(value)]
        yield ["literature.problems", kind, value, neighbours(value, CHECKS[kind])]
    yield ["literature.problems", "citracer export", CITRACER, [
        *long_texts(["nodes", 0], id=512, title=10_000, status=64, publication_date=128),
        *long_texts(["nodes", 0], abstract=200_000, journal=2_000, url=4_096),
        *extremes(["nodes", 0], year=9_999, citation_count=2_147_483_647, depth=10_000),
        *extremes(["edges", 0], depth=10_000),
        *long_texts(["edges", 0], type=64, context=100_000), *long_texts(["edges", 0], source=512),
        *long_texts(["edges", 0], target=512),
        *long_texts(["metadata", "retrieval_policy"], kind=128),
        *long_lists(["nodes", 0, "authors"], 1_024, 512), *long_lists(["nodes", 0, "keyword_hits"], 10_000, 20_000),
        [[["nodes", 1, "id"], "a"]], [[["nodes"], [1], 10_000]], [[["nodes"], [1], 10_001]],
        [[["edges"], [1], 100_000]], [[["edges"], [1], 100_001]],
        [[["nodes"], [1], 10_001], [["metadata", "retrieval_policy", "kind"], 5]],
        [[["nodes", 0, "id"], 5], [["metadata", "retrieval_policy", "kind"], 5]],
    ]]
    yield ["literature.problems", "mosaic export", MOSAIC, [
        *long_texts(["papers", 0], uid=512, source=512, pdf_url=4_096), *long_texts([], query=10_000),
        *long_lists(["errors"], 1_000, 10_000),
        [[["papers"], [1], 10_000]], [[["papers"], [1], 10_001]], [[["papers", 0, "title"], "é", 10_000]],
        [[["papers", 0, "title"], " x\u2003"]],
    ]]
    yield from _object_cases()


def _object_cases() -> Iterator[list[Any]]:
    candidate, relation, batch, failure = OBJECTS.values()
    for kind, value in (*OBJECTS.items(), ("candidate", MOSAIC_CANDIDATE), ("batch", WARNED)):
        yield ["literature.problems", kind, value, [[], [[["extra"], 1]], *single_damages(value)]]
        yield ["literature.problems", kind, value, neighbours(value, CHECKS[kind])]
    for value in (candidate, MOSAIC_CANDIDATE, relation, {"schema": 1}):
        yield ["literature.receipt_ref", value]
    yield ["literature.problems", "candidate", candidate, [
        *long_texts([], work_key=600), *long_texts(["paper"], provider_id=512, doi=512, arxiv_id=128),
        *long_texts(["paper"], title=10_000, abstract=200_000, journal=2_000, url=4_096, source_uri=4_096),
        *extremes(["paper"], year=9_999, citation_count=2_147_483_647), *extremes(["context"], depth=10_000),
        *long_texts(["context"], status=64, publication_date=128),
        *long_texts(["provenance"], input_format=128, retrieval_policy_kind=128),
        *long_lists(["paper", "authors"], 1_024, 512), *long_lists(["context", "keyword_hits"], 10_000, 20_000),
        *([[["candidate_key"], key + "0" * 64]] for key in ("mosaic:", "citracer:", "x:", "")),
        [[["candidate_key"], "mosaic:" + "0" * 64 + "\n"]],
        [[["provider"], "mosaic"]],
        *([[["paper", "doi"], doi], [["work_key"], key]] for doi, key in (
            ("http://dx.doi.org/10.1/x", "doi:http://dx.doi.org/10.1/x"), ("http://dx.doi.org/10.1/X", "doi:10.1/x"),
            (" doi: ", "doi: doi: "), (" doi: ", None),
        )),
        *([[["paper", "doi"], None], [["paper", "arxiv_id"], arxiv_id], [["work_key"], key]] for arxiv_id, key in (
            ("http://arxiv.org/abs/xv1", "arxiv:http://arxiv.org/abs/x"), ("arXiv:Xv1", "arxiv:x"),
            ("xv2\n", "arxiv:x\n"), ("xv2\n", "arxiv:x"), ("xv2\n\n", "arxiv:xv2\n\n"), ("xv2 ", "arxiv:xv2 "),
        )),
        *(
            [[["paper", "doi"], None], [["paper", "title"], title], [["work_key"], key]]
            for title in ("Straße", " Straße ") for key in _title_keys()
        ),
    ]]
    yield ["literature.problems", "candidate", MOSAIC_CANDIDATE, [
        *long_texts(["context"], query=10_000, source=512, pdf_url=4_096), [[["provider"], "citracer"]],
        *(
            [[["context", "relevance_decimal"], text]]
            for text in ("1", "1.50", "+1", " 1", "1e2", "0e5", "nan", "x", "-0", "00", ".5", "1_0", "٣")
        ),
    ]]
    yield ["literature.problems", "relation", relation, [
        *long_texts([], source_work_key=600, target_work_key=600, parser_edge_type=64, context=100_000),
        *extremes([], depth=10_000),
        [[["relation_key"], "mosaic:" + "0" * 64]], [[["provider"], "mosaic"]],
    ]]
    claims = batch["non_claims"]
    yield ["literature.problems", "batch", batch, [
        *long_texts([], source_name=512), *long_lists(["warnings"], 1_000, 10_000),
        # A list that is too long is refused before its unhashable items are.
        *([[["candidate_refs"], [[]], count]] for count in (10_000, 10_001)),
        *([[["relation_refs"], [[]], count]] for count in (100_000, 100_001)),
        [[["raw_export_ref"], A_REF], [["snapshot_ref"], B_REF]], [[["provider"], "mosaic"]],
        [[["non_claims"], claims[::-1]]], [[["non_claims"], claims[:2]]], [[["non_claims"], dict.fromkeys(claims, 1)]],
        [[["non_claims"], dict.fromkeys(claims, float("nan"))]],
        [[["non_claims"], dict.fromkeys(claims[::-1])]],
        *([[["candidate_refs"], refs]] for refs in (
            [A_REF, A_REF], [1, True], [1, 1.0], [0, False], [0, -0.0], [None, None], [1, 2], [0.5, 0.5], [0.5, 0.25],
            [1e300, int(1e300)], ["1", 1],
            [float("inf"), float("inf")], [float("inf"), float("-inf")], [None, 0, "", 0.5], [A_REF, [], {}],
            [1, 1, {}], [A_REF, "x"],
        )),
    ]]
    yield ["literature.problems", "failure", failure, [
        *long_texts([], source_name=512), *long_texts(["error"], code=128, detail=2_000), [[["provider"], "citracer"]],
    ]]


def _title_keys() -> list[str]:
    return [literature._work_key(doi=None, arxiv_id=None, title=title) for title in ("strasse", " strasse ", "straße ")]


PARTS = ("v1", ".pdf", " ", "doi:", "arXiv:", "Σ", "ß", "https://", "\n", "abs/")
_DAMAGERS: dict[str, Damager] = {}


def _variant(rng: random.Random, kind: str, damaged: float) -> Any:
    if not _DAMAGERS:
        values = {**OBJECTS, "mosaic candidate": MOSAIC_CANDIDATE, "citracer export": CITRACER, "mosaic export": MOSAIC}
        for name, value in values.items():
            _DAMAGERS[name] = Damager(value, CHECKS["candidate" if name == "mosaic candidate" else name])
    return _DAMAGERS[kind](rng, damaged)


def _score(rng: random.Random) -> str:
    if rng.random() < 0.3:
        return rng.choice(SCORES)
    digits = "".join(rng.choice("0123456789") for _ in range(rng.choice((1, 2, 5, 30))))
    fraction = rng.choice(("", ".5", ".00", ".0" + digits))
    exponent = rng.choice(("", "", "e3", "E-7", "e+40", "e410"))
    number = f"{rng.choice(('', '-'))}{digits.lstrip('0') or 0}{fraction}{exponent}"
    if rng.random() < 0.7:
        return number
    return json.dumps(rng.choice(("", " ", "+")) + number.replace("1", rng.choice(("1", "1_", "١"))))


def random_call(rng: random.Random) -> list[Any]:
    if rng.random() < 0.5:
        kind = rng.choice(("mosaic candidate", *OBJECTS))
        return ["literature.check", "candidate" if kind == "mosaic candidate" else kind, _variant(rng, kind, 0.7)]
    provider = rng.choice(("citracer", "mosaic"))
    export = _variant(rng, f"{provider} export", 0.4)
    records = export.get("nodes" if provider == "citracer" else "papers") if isinstance(export, dict) else None
    for record in records if isinstance(records, list) else ():
        if isinstance(record, dict) and rng.random() < 0.5:
            name, values = rng.choice((("doi", DOIS), ("arxiv_id", ARXIVS), ("title", TITLES)))
            text = rng.choice(values)
            if rng.random() < 0.5:
                at = rng.randrange(len(text) + 1)
                text = text[:at] + rng.choice(PARTS) + text[at:]
            record[name] = text
    text = json.dumps(export, ensure_ascii=rng.random() < 0.5)
    if provider == "mosaic" and '"relevance_score": 0.8125' in text and rng.random() < 0.7:
        text = text.replace('"relevance_score": 0.8125', f'"relevance_score": {_score(rng)}')
    if rng.random() < 0.1:
        at = rng.randrange(len(text))
        text = text[:at] + rng.choice(("", " ", ",", '"', "}", "]", "0", "e5", ".5")) + text[at + rng.randrange(2):]
    if rng.random() < 0.1:
        return ["literature.failure", provider, text, rng.choice(PATHS)]
    return ["literature.import", provider, text, rng.choice(PATHS)]
