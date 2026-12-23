"""Discovery exports are untrusted: anything unusable must become a typed adapter failure."""
import json

import pytest

from popperpad.discovery.kurate import KurateAdapterError, fetch_kurate_candidates, normalize_kurate_response
from popperpad.discovery.literature import (
    LiteratureAdapterError,
    normalize_literature_export,
    validate_literature_candidate,
)

QUERY = {"limit": 1, "offset": 0, "sort_key": "score", "sort_dir": "desc"}
ROW = {
    "paper_id": "p", "arxiv_id": "2401.00001", "title": "t", "published": "d",
    "authors": [], "categories": [], "category": "c", "ratings": {},
}


def _mosaic(paper="", rest=""):
    return ('{"status":"ok","papers":[{"title":"T"%s}]%s}' % (paper, rest)).encode()


def _candidate(**paper):
    raw = json.dumps({"status": "ok", "papers": [{"title": "T", **paper}]}).encode()
    candidate = normalize_literature_export(raw, provider="mosaic").candidates[0]
    validate_literature_candidate(candidate)
    return candidate


def _nested(depth):
    return "[" * depth + "]" * depth


@pytest.mark.parametrize("raw", [
    _mosaic(',"title2":"\\ud800"'),
    _mosaic(rest=',"query":"\\ud800"'),
    _mosaic(rest=',"errors":["\\ud800"]'),
    _mosaic(',"x":' + _nested(200_000)),
    _mosaic(',"relevance_score":1e99999999'),
    _mosaic(',"x":-1E-99999999'),
    _mosaic(',"x":0e99999999'),
], ids=["text", "query", "warning", "very-nested", "score", "tiny", "zero"])
def test_unusable_literature_exports_are_typed_failures(raw):
    with pytest.raises(LiteratureAdapterError) as caught:
        normalize_literature_export(raw, provider="mosaic")
    assert caught.value.code == "MALFORMED_EXPORT"


@pytest.mark.parametrize("raw", [
    b'{"rows":' + _nested(200_000).encode() + b"}",
    b'{"rows":[],"total":1e99999999}',
    b'{"rows":[],"total":"\\ud800"}',
], ids=["very-nested", "number", "text"])
def test_unusable_kurate_responses_are_typed_failures(raw):
    with pytest.raises(KurateAdapterError) as caught:
        normalize_kurate_response(raw, request_uri="u", query=QUERY)
    assert caught.value.code == "MALFORMED_RESPONSE"


@pytest.mark.parametrize("depth", [50, 300, 500, 700, 950, 3000])
def test_nesting_is_either_accepted_or_a_typed_failure(depth):
    # How deep is too deep depends on the Python version; escaping as another exception never does.
    try:
        normalize_literature_export(_mosaic(',"x":' + _nested(depth)), provider="mosaic")
    except LiteratureAdapterError as exc:
        assert exc.code == "MALFORMED_EXPORT" and depth > 50
    try:
        normalize_kurate_response(b'{"rows":[],"total":' + _nested(depth).encode() + b"}", request_uri="u", query=QUERY)
    except KurateAdapterError as exc:
        assert exc.code == "MALFORMED_RESPONSE" and depth > 50


def test_numbers_a_double_can_hold_and_escaped_emoji_are_still_accepted():
    raw = _mosaic(',"relevance_score":1.5e308,"x":5e-324,"y":"\\ud83d\\ude00"')
    context = normalize_literature_export(raw, provider="mosaic").candidates[0]["context"]
    assert context["relevance_decimal"] == "15" + "0" * 307
    long_fraction = "0." + "0" * 2000 + "1"
    raw = _mosaic(',"relevance_score":' + long_fraction)
    context = normalize_literature_export(raw, provider="mosaic").candidates[0]["context"]
    assert context["relevance_decimal"] == long_fraction


@pytest.mark.parametrize("doi", [
    "10.1/X", "doi:10.1/x", "doi: 10.1/x", "DOI:doi:10.1/x", "doi.org/10.1/x", "https://doi.org/10.1/x",
    "http://dx.doi.org/10.1/x", "https://dx.doi.org/10.1/X", "https://www.doi.org/10.1/x", "https://doi.org/ 10.1/x",
])
def test_every_spelling_of_a_doi_names_one_work(doi):
    candidate = _candidate(doi=doi)
    assert candidate["work_key"] == "doi:10.1/x"
    assert candidate["paper"]["doi"] == "10.1/x"
    assert candidate["paper"]["source_uri"] == "https://doi.org/10.1/x"


@pytest.mark.parametrize("arxiv_id", [
    "2401.00001v2", "arXiv:2401.00001v2", "arxiv: 2401.00001v2", "arxiv:arXiv:2401.00001v2",
    "http://arxiv.org/abs/2401.00001v2", "https://www.arxiv.org/abs/2401.00001v2",
    "https://export.arxiv.org/abs/2401.00001v2", "http://arxiv.org/pdf/2401.00001v2.pdf",
])
def test_every_spelling_of_an_arxiv_id_names_one_work(arxiv_id):
    candidate = _candidate(arxiv_id=arxiv_id)
    assert candidate["work_key"] == "arxiv:2401.00001"
    assert candidate["paper"]["arxiv_id"] == "2401.00001v2"
    assert candidate["paper"]["source_uri"] == "https://arxiv.org/abs/2401.00001v2"


@pytest.mark.parametrize("field, stored, key", [
    ("doi", "http://dx.doi.org/10.1/x", "doi:http://dx.doi.org/10.1/x"),
    ("arxiv_id", "http://arxiv.org/abs/2401.00001v1", "arxiv:http://arxiv.org/abs/2401.00001"),
])
def test_candidates_stored_under_the_older_spelling_stay_valid(field, stored, key):
    candidate = _candidate(**{field: stored})
    candidate["paper"][field] = stored
    candidate["work_key"] = key
    validate_literature_candidate(candidate)
    candidate["work_key"] = key + "0"
    with pytest.raises(ValueError, match="work key does not match"):
        validate_literature_candidate(candidate)


def test_a_kurate_request_too_long_to_record_is_refused_before_it_is_sent():
    def opener(request, timeout):
        raise AssertionError("must not reach the network")

    with pytest.raises(KurateAdapterError) as caught:
        fetch_kurate_candidates(
            search="\N{GRINNING FACE}" * 256, categories=[f"{i:02d}" + "x" * 62 for i in range(16)], opener=opener
        )
    assert caught.value.code == "INVALID_REQUEST"
