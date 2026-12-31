//! Exports of citation and search tools as triage-only literature objects.

use super::decimal::Number;
use super::strict_json::{canonical_bytes, parse_strict_json, Exact, ExactMap, Value};
use super::{check, hashable, is_one_of, not_iterable, says, without_version, DISCOVERY_AUTHORITY};
use crate::codec::sha256_bytes;
use crate::error::{Error, Result};
use crate::json::{dumps, Json, Layout, Map};
use crate::object;
use crate::pytext::{casefold, is_space, length, strip};
use crate::refs::{as_ref, is_ref};
use crate::schemas::{
    SCHEMA_LITERATURE_BATCH_V1, SCHEMA_LITERATURE_CANDIDATE_V1, SCHEMA_LITERATURE_FAILURE_V1,
    SCHEMA_LITERATURE_RELATION_V1,
};
use num_bigint::BigInt;
use num_traits::{FromPrimitive, ToPrimitive};
use std::collections::{BTreeMap, BTreeSet};

pub const SUPPORTED_PROVIDERS: [&str; 2] = ["citracer", "mosaic"];
pub const MAX_EXPORT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_CANDIDATES: usize = 10_000;
pub const MAX_RELATIONS: usize = 100_000;
pub const LITERATURE_NON_CLAIMS: [&str; 3] = [
    "Search ranking and citation parsing are discovery signals, not peer review.",
    "No literature-import object is truth evidence or claim support.",
    "Primary-source review and independent checks remain required.",
];
pub const LITERATURE_FAILURE_NON_CLAIM: &str =
    "No discovery candidate or truth evidence was produced.";

const MAX_COUNT: i64 = 2_147_483_647;

#[derive(Debug, Clone, PartialEq)]
pub struct LiteratureBatch {
    pub provider: String,
    pub candidates: Vec<Json>,
    pub relations: Vec<Json>,
    pub warnings: Vec<String>,
    pub raw_export: Vec<u8>,
    pub raw_export_ref: String,
    pub snapshot_ref: String,
    pub source_path: String,
}

fn adapter_error(code: &str, detail: impl std::fmt::Display) -> Error {
    Error::new("LiteratureAdapterError", format!("{code}: {detail}"))
}

fn schema_drift(detail: impl std::fmt::Display) -> Error {
    adapter_error("SCHEMA_DRIFT", detail)
}

/// The text without the space around it, or nothing for null and blank text. Lengths count characters.
fn text<'a, V: Value>(
    value: Option<&'a V>,
    field: &str,
    maximum: usize,
) -> Result<Option<&'a str>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .map(strip)
        .ok_or_else(|| schema_drift(format!("{field} must be a string or null")))?;
    if length(text) > maximum {
        return Err(schema_drift(format!(
            "{field} exceeds {maximum} characters"
        )));
    }
    Ok(Some(text).filter(|text| !text.is_empty()))
}

fn required_text<'a, V: Value>(
    value: Option<&'a V>,
    field: &str,
    maximum: usize,
) -> Result<&'a str> {
    text(value, field, maximum)?.ok_or_else(|| schema_drift(format!("{field} is required")))
}

fn integer<V: Value>(value: Option<&V>, field: &str, maximum: i64) -> Result<Option<i64>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value
        .as_int()
        .ok_or_else(|| schema_drift(format!("{field} must be an integer or null")))?
        .to_i64()
        .filter(|number| (0..=maximum).contains(number))
        .map(Some)
        .ok_or_else(|| schema_drift(format!("{field} is out of range")))
}

fn boolean<V: Value>(value: Option<&V>, field: &str) -> Result<Option<bool>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    value
        .as_bool()
        .map(Some)
        .ok_or_else(|| schema_drift(format!("{field} must be a boolean or null")))
}

fn strings<V: Value>(
    value: Option<&V>,
    field: &str,
    maximum_items: usize,
    maximum_text: usize,
) -> Result<Vec<String>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(Vec::new());
    };
    value
        .as_array()
        .filter(|items| items.len() <= maximum_items)
        .ok_or_else(|| {
            schema_drift(format!(
                "{field} must be an array of at most {maximum_items} strings"
            ))
        })?
        .iter()
        .enumerate()
        .map(|(index, item)| {
            required_text(Some(item), &format!("{field}[{index}]"), maximum_text).map(str::to_owned)
        })
        .collect()
}

fn decimal_text<V: Value>(value: Option<&V>, field: &str) -> Result<Option<String>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    match value.to_number() {
        Some(Number::Finite(number)) => number.to_fixed().map(Some),
        Some(Number::NotFinite) => Err(schema_drift(format!("{field} must be finite"))),
        None => Err(schema_drift(format!("{field} must be numeric or null"))),
    }
}

/// What follows a word, in any case. Python's `re.IGNORECASE` also takes these three letters for `i` and `s`.
fn after<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let mut rest = text.chars();
    let matches = word.chars().all(|wanted| {
        rest.next().is_some_and(|found| match found {
            'İ' | 'ı' => wanted == 'i',
            'ſ' => wanted == 's',
            _ => wanted == found.to_ascii_lowercase(),
        })
    });
    matches.then_some(rest.as_str())
}

fn after_any<'a>(text: &'a str, words: &[&str]) -> &'a str {
    words
        .iter()
        .find_map(|word| after(text, word))
        .unwrap_or(text)
}

/// What follows `https://`, one of the `subdomains` and the `host`, of which only the host has to be there.
fn after_host<'a>(text: &'a str, subdomains: &[&str], host: &str) -> Option<&'a str> {
    after(
        after_any(after_any(text, &["https://", "http://"]), subdomains),
        host,
    )
}

fn after_doi_prefix(text: &str) -> Option<&str> {
    after_host(text, &["dx.", "www."], "doi.org/").or_else(|| after(text, "doi:"))
}

fn after_arxiv_prefix(text: &str) -> Option<&str> {
    after_host(text, &["www.", "export."], "arxiv.org/")
        .and_then(|path| after(path, "abs/").or_else(|| after(path, "pdf/")))
        .or_else(|| after(text, "arxiv:"))
}

/// Strip every leading prefix, so normalizing a normalized identifier changes nothing.
fn strip_prefixes(mut text: &str, after_prefix: fn(&str) -> Option<&str>) -> &str {
    while let Some(rest) = after_prefix(text) {
        text = rest.trim_start_matches(is_space);
    }
    text
}

fn normalize_doi<V: Value>(value: Option<&V>) -> Result<Option<String>> {
    let doi = text(value, "doi", 512)?.map(|text| strip_prefixes(text, after_doi_prefix));
    Ok(doi.filter(|text| !text.is_empty()).map(str::to_lowercase))
}

fn normalize_arxiv<V: Value>(value: Option<&V>) -> Result<Option<&str>> {
    let Some(text) = text(value, "arxiv_id", 128)? else {
        return Ok(None);
    };
    let mut identifier = strip_prefixes(text, after_arxiv_prefix);
    while let Some(at) = identifier.len().checked_sub(4) {
        match identifier.get(at..) {
            Some(end) if end.eq_ignore_ascii_case(".pdf") => {
                identifier = identifier[..at].trim_end_matches(is_space);
            }
            _ => break,
        }
    }
    Ok(Some(identifier).filter(|text| !text.is_empty()))
}

fn work_key(doi: Option<&str>, arxiv_id: Option<&str>, title: &str) -> String {
    if let Some(doi) = doi {
        return format!("doi:{doi}");
    }
    if let Some(arxiv_id) = arxiv_id {
        return format!("arxiv:{}", without_version(&arxiv_id.to_lowercase()));
    }
    let digest = sha256_bytes(casefold(title).as_bytes());
    format!("title:{}", &digest["sha256:".len()..][..32])
}

fn source_uri(doi: Option<&str>, arxiv_id: Option<&str>, url: Option<&str>) -> Option<String> {
    url.filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(str::to_owned)
        .or_else(|| doi.map(|doi| format!("https://doi.org/{doi}")))
        .or_else(|| arxiv_id.map(|arxiv_id| format!("https://arxiv.org/abs/{arxiv_id}")))
}

/// The paper of a record and the key of the work it is a copy of.
fn paper(record: &ExactMap, provider_id: &str) -> Result<(Json, String)> {
    let title = required_text(record.get("title"), "title", 10_000)?;
    let doi = normalize_doi(record.get("doi"))?;
    let doi = doi.as_deref();
    let arxiv_id = normalize_arxiv(record.get("arxiv_id"))?;
    let url = text(record.get("url"), "url", 4_096)?;
    let paper = object! {
        "provider_id" => provider_id,
        "title" => title,
        "authors" => strings(record.get("authors"), "authors", 1_024, 512)?,
        "year" => integer(record.get("year"), "year", 9_999)?,
        "doi" => doi,
        "arxiv_id" => arxiv_id,
        "abstract" => text(record.get("abstract"), "abstract", 200_000)?,
        "journal" => text(record.get("journal"), "journal", 2_000)?,
        "citation_count" => integer(record.get("citation_count"), "citation_count", MAX_COUNT)?,
        "url" => url,
        "source_uri" => source_uri(doi, arxiv_id, url),
    };
    Ok((paper, work_key(doi, arxiv_id, title)))
}

/// What the candidates of one export have in common.
struct Export<'a> {
    provider: &'a str,
    snapshot_ref: &'a str,
    input_format: &'a str,
    retrieval_policy_kind: &'a str,
}

/// A candidate with its `candidate_key` and `work_key`.
struct Candidate {
    key: String,
    work_key: String,
    object: Json,
}

impl Export<'_> {
    fn candidate(&self, provider_id: &str, record: &ExactMap, context: Json) -> Result<Candidate> {
        let (paper, work_key) = paper(record, provider_id)?;
        let entries = record.iter().map(|(key, value)| (key.as_str(), value));
        let record_ref = sha256_bytes(&canonical_bytes(entries)?);
        let key = key(self.provider, &record_ref);
        let object = object! {
            "schema" => SCHEMA_LITERATURE_CANDIDATE_V1,
            "provider" => self.provider,
            "authority" => DISCOVERY_AUTHORITY,
            "candidate_key" => &key,
            "work_key" => &work_key,
            "paper" => paper,
            "context" => context,
            "provenance" => object! {
                "snapshot_ref" => self.snapshot_ref,
                "record_ref" => record_ref,
                "input_format" => self.input_format,
                "retrieval_policy_kind" => self.retrieval_policy_kind,
            },
        };
        Ok(Candidate {
            key,
            work_key,
            object,
        })
    }
}

fn key(provider: &str, reference: &str) -> String {
    format!("{provider}:{}", &reference["sha256:".len()..])
}

/// Candidates, relations and warnings.
type Normalized = (Vec<Json>, Vec<Json>, Vec<String>);

fn normalize_citracer(payload: &ExactMap, snapshot_ref: &str) -> Result<Normalized> {
    let list = |name| payload.get(name).and_then(Exact::as_array);
    let (Some(nodes), Some(edges)) = (list("nodes"), list("edges")) else {
        return Err(schema_drift(
            "citracer export requires nodes and edges arrays",
        ));
    };
    if nodes.len() > MAX_CANDIDATES || edges.len() > MAX_RELATIONS {
        return Err(adapter_error(
            "EXPORT_TOO_LARGE",
            "citracer graph exceeds bounded item limits",
        ));
    }
    let policy = payload
        .get("metadata")
        .and_then(Exact::as_object)
        .and_then(|metadata| metadata.get("retrieval_policy"))
        .and_then(Exact::as_object)
        .and_then(|policy| policy.get("kind"));
    let export = Export {
        provider: "citracer",
        snapshot_ref,
        input_format: "citracer-json/v1",
        retrieval_policy_kind: text(policy, "retrieval_policy.kind", 128)?.unwrap_or("unspecified"),
    };

    let mut candidates = Vec::with_capacity(nodes.len());
    let mut works = BTreeMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let node = node
            .as_object()
            .ok_or_else(|| schema_drift(format!("nodes[{index}] must be an object")))?;
        let id = required_text(node.get("id"), &format!("nodes[{index}].id"), 512)?;
        if works.contains_key(id) {
            return Err(schema_drift(format!("duplicate citracer node id: {id}")));
        }
        let context = object! {
            "status" => text(node.get("status"), "status", 64)?,
            "depth" => integer(node.get("depth"), "depth", 10_000)?,
            "publication_date" => text(node.get("publication_date"), "publication_date", 128)?,
            "keyword_hits" => strings(node.get("keyword_hits"), "keyword_hits", 10_000, 20_000)?,
            "is_new" => boolean(node.get("is_new"), "is_new")?,
        };
        let candidate = export.candidate(id, node, context)?;
        works.insert(id, candidate.work_key);
        candidates.push(candidate.object);
    }

    let mut relations = Vec::with_capacity(edges.len());
    let mut keys = BTreeSet::new();
    for (index, edge) in edges.iter().enumerate() {
        let edge = edge
            .as_object()
            .ok_or_else(|| schema_drift(format!("edges[{index}] must be an object")))?;
        let (key, relation) = relation(edge, &works, snapshot_ref)?;
        if keys.insert(key) {
            relations.push(relation);
        }
    }
    Ok((candidates, relations, Vec::new()))
}

/// The `relation_key` of a citation and its object.
fn relation(
    edge: &ExactMap,
    works: &BTreeMap<&str, String>,
    snapshot_ref: &str,
) -> Result<(String, Json)> {
    let source = required_text(edge.get("source"), "edge.source", 512)?;
    let target = required_text(edge.get("target"), "edge.target", 512)?;
    let (Some(source), Some(target)) = (works.get(source), works.get(target)) else {
        return Err(schema_drift("citracer edge references an unknown node"));
    };
    let mut relation = object! {
        "source_work_key" => source,
        "target_work_key" => target,
        "relation_type" => "cites",
        "parser_edge_type" => required_text(edge.get("type"), "edge.type", 64)?,
        "depth" => integer(edge.get("depth"), "edge.depth", 10_000)?,
        "context" => text(edge.get("context"), "edge.context", 100_000)?,
        "snapshot_ref" => snapshot_ref,
    };
    let bytes = dumps(&relation, Layout::Canonical)?;
    let key = key("citracer", &sha256_bytes(bytes.as_bytes()));
    if let Json::Object(relation) = &mut relation {
        relation.extend([
            ("schema".to_owned(), SCHEMA_LITERATURE_RELATION_V1.into()),
            ("provider".to_owned(), "citracer".into()),
            ("authority".to_owned(), DISCOVERY_AUTHORITY.into()),
            ("relation_key".to_owned(), (&key).into()),
        ]);
    }
    Ok((key, relation))
}

fn normalize_mosaic(payload: &ExactMap, snapshot_ref: &str) -> Result<Normalized> {
    if payload.get("status").and_then(Exact::as_str) != Some("ok") {
        return Err(adapter_error(
            "REMOTE_UNKNOWN",
            "MOSAIC export status is not ok",
        ));
    }
    let papers = payload
        .get("papers")
        .and_then(Exact::as_array)
        .filter(|papers| papers.len() <= MAX_CANDIDATES)
        .ok_or_else(|| schema_drift("MOSAIC export requires a bounded papers array"))?;
    let warnings = strings(payload.get("errors"), "errors", 1_000, 10_000)?;
    let query = text(payload.get("query"), "query", 10_000)?;
    let export = Export {
        provider: "mosaic",
        snapshot_ref,
        input_format: "mosaic-search-json/v1",
        retrieval_policy_kind: "provider_reported",
    };

    let mut candidates = Vec::with_capacity(papers.len());
    let mut keys = BTreeSet::new();
    for (index, record) in papers.iter().enumerate() {
        let record = record
            .as_object()
            .ok_or_else(|| schema_drift(format!("papers[{index}] must be an object")))?;
        let id = text(record.get("uid"), &format!("papers[{index}].uid"), 512)?
            .map_or_else(|| format!("row:{index}"), str::to_owned);
        let relevance = record.get("relevance_score");
        let context = object! {
            "query" => query,
            "source" => text(record.get("source"), "source", 512)?,
            "is_open_access" => boolean(record.get("is_open_access"), "is_open_access")?,
            "pdf_url" => text(record.get("pdf_url"), "pdf_url", 4_096)?,
            "relevance_decimal" => decimal_text(relevance, "relevance_score")?,
        };
        let candidate = export.candidate(&id, record, context)?;
        if keys.insert(candidate.key) {
            candidates.push(candidate.object);
        }
    }
    Ok((candidates, Vec::new(), warnings))
}

/// Python's `str(provider or "").strip().lower()`.
fn provider_name(provider: &str) -> String {
    strip(provider).to_lowercase()
}

/// `source_path` says where the bytes came from. Only the name of the file is kept.
pub fn normalize_literature_export(
    raw: Vec<u8>,
    provider: &str,
    source_path: &str,
) -> Result<LiteratureBatch> {
    let provider = provider_name(provider);
    let normalize = match provider.as_str() {
        "citracer" => normalize_citracer,
        "mosaic" => normalize_mosaic,
        _ => {
            return Err(adapter_error(
                "INVALID_REQUEST",
                format!("unsupported provider: {provider}"),
            ));
        }
    };
    if raw.len() > MAX_EXPORT_BYTES {
        return Err(adapter_error("EXPORT_TOO_LARGE", "export exceeds 32 MiB"));
    }
    let payload = parse_strict_json(&raw, "export")
        .map_err(|detail| adapter_error("MALFORMED_EXPORT", detail))?;
    let payload = payload
        .as_object()
        .ok_or_else(|| schema_drift("top-level export must be an object"))?;
    let snapshot_ref = sha256_bytes(&raw);
    let (candidates, relations, warnings) = normalize(payload, &snapshot_ref)?;
    Ok(LiteratureBatch {
        provider,
        candidates,
        relations,
        warnings,
        raw_export: raw,
        raw_export_ref: snapshot_ref.clone(),
        snapshot_ref,
        source_path: file_name(source_path).to_owned(),
    })
}

/// Python's `Path(path).name` for a POSIX path.
fn file_name(path: &str) -> &str {
    path.split('/')
        .rfind(|part| !matches!(*part, "" | "."))
        .unwrap_or_default()
}

pub fn candidate_receipt_ref(candidate: &Map) -> Result<String> {
    validate_literature_candidate(candidate)?;
    let bytes = dumps(&Json::Object(candidate.clone()), Layout::Canonical)?;
    Ok(sha256_bytes(bytes.as_bytes()))
}

pub fn build_batch_object(
    batch: &LiteratureBatch,
    candidate_refs: &[String],
    relation_refs: &[String],
) -> Result<Json> {
    for (kind, refs, bound) in [
        ("candidate", candidate_refs, batch.candidates.len()),
        ("relation", relation_refs, batch.relations.len()),
    ] {
        if refs.len() != bound || !refs.iter().all(|text| is_ref(text)) {
            return Err(Error::value(format!(
                "{kind}_refs must bind every {kind} with sha256 refs"
            )));
        }
    }
    Ok(object! {
        "schema" => SCHEMA_LITERATURE_BATCH_V1,
        "provider" => &batch.provider,
        "authority" => DISCOVERY_AUTHORITY,
        "snapshot_ref" => &batch.snapshot_ref,
        "raw_export_ref" => &batch.raw_export_ref,
        "source_name" => &batch.source_path,
        "candidate_refs" => candidate_refs.to_vec(),
        "relation_refs" => relation_refs.to_vec(),
        "warnings" => batch.warnings.clone(),
        "non_claims" => LITERATURE_NON_CLAIMS.to_vec(),
    })
}

/// An import that failed, with the code and the detail of its error.
#[must_use]
pub fn build_failure_object(provider: &str, source_name: &str, code: &str, detail: &str) -> Json {
    object! {
        "schema" => SCHEMA_LITERATURE_FAILURE_V1,
        "provider" => provider_name(provider),
        "authority" => DISCOVERY_AUTHORITY,
        "source_name" => file_name(source_name),
        "status" => "UNKNOWN",
        "error" => object! {"code" => code, "detail" => detail},
        "non_claim" => LITERATURE_FAILURE_NON_CLAIM,
    }
}

fn exact_keys(map: &Map, expected: &[&str], label: &str) -> Result<()> {
    let same = map.len() == expected.len() && expected.iter().all(|name| map.contains_key(*name));
    check(same, &format!("{label} fields are not canonical"))
}

fn require_ref<'a>(value: Option<&'a Json>, label: &str) -> Result<&'a str> {
    value
        .and_then(as_ref)
        .ok_or_else(|| Error::value(format!("{label} must be a sha256 ref")))
}

/// `citracer:` or `mosaic:` and 64 lowercase hexadecimal digits.
fn holds_key(map: &Map, name: &str) -> bool {
    map.get(name)
        .and_then(Json::as_str)
        .and_then(|text| text.split_once(':'))
        .is_some_and(|(provider, digits)| {
            SUPPORTED_PROVIDERS.contains(&provider) && is_ref(&format!("sha256:{digits}"))
        })
}

pub fn validate_literature_candidate(candidate: &Map) -> Result<()> {
    check(
        says(candidate, "schema", SCHEMA_LITERATURE_CANDIDATE_V1),
        "unsupported literature candidate schema",
    )?;
    check(
        is_one_of(candidate.get("provider"), &SUPPORTED_PROVIDERS)?,
        "unsupported literature candidate provider",
    )?;
    check(
        says(candidate, "authority", DISCOVERY_AUTHORITY),
        "literature candidate must be triage_only",
    )?;
    let sections = ["paper", "context", "provenance"];
    let names = [
        "schema",
        "provider",
        "authority",
        "candidate_key",
        "work_key",
    ];
    exact_keys(
        candidate,
        &[&names[..], &sections].concat(),
        "literature candidate",
    )?;
    check(
        holds_key(candidate, "candidate_key"),
        "literature candidate key is invalid",
    )?;
    let work_key = candidate
        .get("work_key")
        .and_then(Json::as_str)
        .filter(|key| !key.is_empty() && length(key) <= 600)
        .ok_or_else(|| Error::value("literature work key is invalid"))?;
    let [Some(paper), Some(context), Some(provenance)] =
        sections.map(|name| candidate.get(name).and_then(Json::as_object))
    else {
        return Err(Error::value(
            "literature candidate sections must be objects",
        ));
    };
    validate_paper(paper, work_key)?;
    if says(candidate, "provider", "citracer") {
        validate_citracer_context(context)?;
    } else {
        validate_mosaic_context(context)?;
    }
    validate_provenance(provenance)
}

fn validate_paper(paper: &Map, given_work_key: &str) -> Result<()> {
    exact_keys(
        paper,
        &[
            "provider_id",
            "title",
            "authors",
            "year",
            "doi",
            "arxiv_id",
            "abstract",
            "journal",
            "citation_count",
            "url",
            "source_uri",
        ],
        "literature paper",
    )?;
    required_text(paper.get("provider_id"), "paper.provider_id", 512)?;
    required_text(paper.get("title"), "paper.title", 10_000)?;
    strings(paper.get("authors"), "paper.authors", 1_024, 512)?;
    integer(paper.get("year"), "paper.year", 9_999)?;
    integer(
        paper.get("citation_count"),
        "paper.citation_count",
        MAX_COUNT,
    )?;
    for (name, maximum) in [
        ("doi", 512),
        ("arxiv_id", 128),
        ("abstract", 200_000),
        ("journal", 2_000),
        ("url", 4_096),
        ("source_uri", 4_096),
    ] {
        text(paper.get(name), &format!("paper.{name}"), maximum)?;
    }
    let as_stored = |name: &str| {
        paper
            .get(name)
            .and_then(Json::as_str)
            .filter(|text| !text.is_empty())
    };
    let title = as_stored("title").unwrap_or_default();
    let doi = normalize_doi(paper.get("doi"))?;
    let arxiv_id = normalize_arxiv(paper.get("arxiv_id"))?;
    // Candidates stored before every spelling was recognised carry a key built from the spelling they kept.
    check(
        given_work_key == work_key(doi.as_deref(), arxiv_id, title)
            || given_work_key == work_key(as_stored("doi"), as_stored("arxiv_id"), title),
        "literature work key does not match paper identity",
    )
}

fn validate_citracer_context(context: &Map) -> Result<()> {
    exact_keys(
        context,
        &[
            "status",
            "depth",
            "publication_date",
            "keyword_hits",
            "is_new",
        ],
        "literature context",
    )?;
    text(context.get("status"), "context.status", 64)?;
    integer(context.get("depth"), "context.depth", 10_000)?;
    text(
        context.get("publication_date"),
        "context.publication_date",
        128,
    )?;
    strings(
        context.get("keyword_hits"),
        "context.keyword_hits",
        10_000,
        20_000,
    )?;
    boolean(context.get("is_new"), "context.is_new")?;
    Ok(())
}

fn validate_mosaic_context(context: &Map) -> Result<()> {
    exact_keys(
        context,
        &[
            "query",
            "source",
            "is_open_access",
            "pdf_url",
            "relevance_decimal",
        ],
        "literature context",
    )?;
    text(context.get("query"), "context.query", 10_000)?;
    text(context.get("source"), "context.source", 512)?;
    boolean(context.get("is_open_access"), "context.is_open_access")?;
    text(context.get("pdf_url"), "context.pdf_url", 4_096)?;
    let relevance = context.get("relevance_decimal");
    let canonical = decimal_text(relevance, "context.relevance_decimal")?;
    check(
        canonical.as_deref() == relevance.and_then(Json::as_str)
            && (canonical.is_some() || relevance.is_none_or(Json::is_null)),
        "context.relevance_decimal is not canonical",
    )
}

fn validate_provenance(provenance: &Map) -> Result<()> {
    exact_keys(
        provenance,
        &[
            "snapshot_ref",
            "record_ref",
            "input_format",
            "retrieval_policy_kind",
        ],
        "literature provenance",
    )?;
    require_ref(provenance.get("snapshot_ref"), "provenance.snapshot_ref")?;
    require_ref(provenance.get("record_ref"), "provenance.record_ref")?;
    required_text(
        provenance.get("input_format"),
        "provenance.input_format",
        128,
    )?;
    required_text(
        provenance.get("retrieval_policy_kind"),
        "provenance.retrieval_policy_kind",
        128,
    )?;
    Ok(())
}

pub fn validate_literature_relation(relation: &Map) -> Result<()> {
    check(
        says(relation, "schema", SCHEMA_LITERATURE_RELATION_V1),
        "unsupported literature relation schema",
    )?;
    check(
        says(relation, "provider", "citracer") && says(relation, "authority", DISCOVERY_AUTHORITY),
        "literature relation must be citracer triage_only data",
    )?;
    exact_keys(
        relation,
        &[
            "schema",
            "provider",
            "authority",
            "relation_key",
            "source_work_key",
            "target_work_key",
            "relation_type",
            "parser_edge_type",
            "depth",
            "context",
            "snapshot_ref",
        ],
        "literature relation",
    )?;
    check(
        holds_key(relation, "relation_key"),
        "literature relation key is invalid",
    )?;
    for (name, maximum) in [
        ("source_work_key", 600),
        ("target_work_key", 600),
        ("parser_edge_type", 64),
    ] {
        required_text(relation.get(name), &format!("relation.{name}"), maximum)?;
    }
    check(
        says(relation, "relation_type", "cites"),
        "unsupported literature relation type",
    )?;
    integer(relation.get("depth"), "relation.depth", 10_000)?;
    text(relation.get("context"), "relation.context", 100_000)?;
    require_ref(relation.get("snapshot_ref"), "relation.snapshot_ref")?;
    Ok(())
}

pub fn validate_literature_batch(batch: &Map) -> Result<()> {
    check(
        says(batch, "schema", SCHEMA_LITERATURE_BATCH_V1),
        "unsupported literature batch schema",
    )?;
    check(
        is_one_of(batch.get("provider"), &SUPPORTED_PROVIDERS)?
            && says(batch, "authority", DISCOVERY_AUTHORITY),
        "literature batch must be supported triage_only data",
    )?;
    exact_keys(
        batch,
        &[
            "schema",
            "provider",
            "authority",
            "snapshot_ref",
            "raw_export_ref",
            "source_name",
            "candidate_refs",
            "relation_refs",
            "warnings",
            "non_claims",
        ],
        "literature batch",
    )?;
    let snapshot = require_ref(batch.get("snapshot_ref"), "batch.snapshot_ref")?;
    let export = require_ref(batch.get("raw_export_ref"), "batch.raw_export_ref")?;
    check(
        export == snapshot,
        "literature raw export and snapshot refs differ",
    )?;
    text(batch.get("source_name"), "batch.source_name", 512)?;
    validate_refs(batch, "candidate_refs", MAX_CANDIDATES)?;
    validate_refs(batch, "relation_refs", MAX_RELATIONS)?;
    strings(batch.get("warnings"), "batch.warnings", 1_000, 10_000)?;
    check(
        makes_the_non_claims(batch.get("non_claims").unwrap_or(&Json::Null))?,
        "literature batch non_claims are invalid",
    )?;
    // An object can stand for the non-claims, and its values can be numbers that JSON does not have.
    dumps(
        batch.get("non_claims").unwrap_or(&Json::Null),
        Layout::Canonical,
    )
    .map(drop)
}

fn validate_refs(batch: &Map, name: &str, maximum: usize) -> Result<()> {
    let refs = batch
        .get(name)
        .and_then(Json::as_array)
        .filter(|refs| refs.len() <= maximum)
        .ok_or_else(|| Error::value(format!("literature {name} is invalid")))?;
    check(
        are_distinct(refs)?,
        &format!("literature {name} is invalid"),
    )?;
    for reference in refs {
        require_ref(Some(reference), name)?;
    }
    Ok(())
}

/// Whether Python's set of these values is as large as the list: numbers of different types can be equal.
fn are_distinct(values: &[Json]) -> Result<bool> {
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Member<'a> {
        Null,
        Text(&'a str),
        Whole(BigInt),
        /// The bits of a number with a fraction, an infinity or NaN.
        Other(u64),
    }
    let mut members = BTreeSet::new();
    for value in values {
        hashable(value)?;
        members.insert(match value {
            Json::Str(text) => Member::Text(text),
            Json::Bool(value) => Member::Whole(u8::from(*value).into()),
            Json::Int(value) => Member::Whole(value.clone()),
            Json::Float(value) => match BigInt::from_f64(*value) {
                Some(whole) if value.fract() == 0.0 => Member::Whole(whole),
                _ => Member::Other(value.to_bits()),
            },
            _ => Member::Null,
        });
    }
    Ok(members.len() == values.len())
}

/// Python's `tuple(value)` compared with the non-claims, where the tuple of an object is its keys.
fn makes_the_non_claims(value: &Json) -> Result<bool> {
    match value {
        Json::Array(items) => Ok(items
            .iter()
            .map(Json::as_str)
            .eq(LITERATURE_NON_CLAIMS.map(Some))),
        Json::Object(map) => Ok(map.keys().eq(LITERATURE_NON_CLAIMS)),
        Json::Str(_) => Ok(false),
        _ => Err(not_iterable(value)),
    }
}

pub fn validate_literature_failure(failure: &Map) -> Result<()> {
    check(
        says(failure, "schema", SCHEMA_LITERATURE_FAILURE_V1),
        "unsupported literature failure schema",
    )?;
    check(
        is_one_of(failure.get("provider"), &SUPPORTED_PROVIDERS)?
            && says(failure, "authority", DISCOVERY_AUTHORITY),
        "literature failure must be supported triage_only data",
    )?;
    exact_keys(
        failure,
        &[
            "schema",
            "provider",
            "authority",
            "source_name",
            "status",
            "error",
            "non_claim",
        ],
        "literature failure",
    )?;
    text(failure.get("source_name"), "failure.source_name", 512)?;
    check(
        says(failure, "status", "UNKNOWN")
            && says(failure, "non_claim", LITERATURE_FAILURE_NON_CLAIM),
        "literature failure status or non_claim is invalid",
    )?;
    let error = failure
        .get("error")
        .and_then(Json::as_object)
        .ok_or_else(|| Error::value("literature failure error is missing"))?;
    exact_keys(error, &["code", "detail"], "literature failure error")?;
    required_text(error.get("code"), "error.code", 128)?;
    required_text(error.get("detail"), "error.detail", 2_000)?;
    Ok(())
}
