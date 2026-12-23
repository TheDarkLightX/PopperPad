//! Kurate search results as triage-only discovery objects.
//!
//! The request itself is an effect. [`KurateRequest`] says what to ask for and reads what came back.

use super::decimal::Number;
use super::strict_json::{canonical_bytes, parse_strict_json, Exact, Value};
use super::url::{quote, urlencode, SplitUrl};
use super::{check, is_one_of, not_iterable, says, without_version, DISCOVERY_AUTHORITY};
use crate::codec::sha256_bytes;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::object;
use crate::pyrepr::to_str;
use crate::pytext::{length, strip};
use crate::refs::{as_ref, is_ref};
use crate::schemas::{
    SCHEMA_DISCOVERY_BATCH_V1, SCHEMA_DISCOVERY_CANDIDATE_V1, SCHEMA_DISCOVERY_FAILURE_V1,
};
use std::collections::BTreeSet;

pub const KURATE_PROVIDER: &str = "kurate";
pub const KURATE_BASE_URL: &str = "https://kurate.org";
pub const KURATE_MAX_LIMIT: u64 = 40;
/// A shell reads one byte more than this, so that a longer response is refused and not cut.
pub const KURATE_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const KURATE_METRICS: [&str; 16] = [
    "score",
    "significance",
    "rigor",
    "novelty",
    "clarity",
    "difficulty",
    "surprisingness",
    "reproducibility",
    "translational_potential",
    "evidence_strength",
    "generalisability",
    "interdisciplinarity",
    "refutation_value",
    "replication_value",
    "resource_intensity",
    "foundationality",
];
pub const DISCOVERY_NON_CLAIMS: [&str; 3] = [
    "Kurate assessments are discovery signals, not peer review.",
    "Discovery candidates do not support or refute PopperPad hypotheses.",
    "Primary-source review and independent checks remain required.",
];
pub const DISCOVERY_FAILURE_NON_CLAIM: &str =
    "No discovery candidate or truth evidence was produced.";

const MAX_URI_LENGTH: usize = 4096;
const MAX_OFFSET: u64 = 1_000_000;
const SORT_DIRECTIONS: [&str; 2] = ["asc", "desc"];
const REQUEST_FIELDS: [&str; 7] = [
    "search",
    "categories",
    "date_range",
    "sort_key",
    "sort_dir",
    "limit",
    "offset",
];

fn adapter_error(code: &str, detail: &str) -> Error {
    Error::new("KurateAdapterError", format!("{code}: {detail}"))
}

fn schema_drift(detail: &str) -> Error {
    adapter_error("SCHEMA_DRIFT", detail)
}

fn invalid_request(detail: &str) -> Error {
    adapter_error("INVALID_REQUEST", detail)
}

fn is_sort_key(text: &str) -> bool {
    text == "published" || KURATE_METRICS.contains(&text)
}

/// `[A-Za-z0-9<marks>]{shortest,longest}`
fn is_name(text: &str, marks: &[u8], shortest: usize, longest: usize) -> bool {
    (shortest..=longest).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || marks.contains(&byte))
}

fn is_category(text: &str) -> bool {
    is_name(text, b"_.-", 1, 64)
}

fn is_arxiv_id(text: &str) -> bool {
    is_name(text, b"._/-", 3, 64)
}

/// The seven settings of a search, in the form in which they are sent and stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    search: String,
    categories: Vec<String>,
    date_range: String,
    sort_key: String,
    sort_dir: String,
    limit: u64,
    offset: u64,
}

impl Query {
    /// Reads the settings from a request. Any value is taken as its text where Python's `str` is.
    pub fn new(request: &Map) -> Result<Self> {
        let search = text_or(request.get("search"), "");
        if length(&search) > 256 {
            return Err(invalid_request("search exceeds 256 characters"));
        }
        let categories = categories(request.get("categories"))?;
        if categories.len() > 16 {
            return Err(invalid_request("at most 16 categories may be requested"));
        }
        if !categories.iter().all(|category| is_category(category)) {
            return Err(invalid_request("category contains unsafe characters"));
        }
        let mut date_range = text_or(request.get("date_range"), "all");
        if date_range.is_empty() {
            "all".clone_into(&mut date_range);
        }
        if !is_name(&date_range, b"_-", 1, 32) {
            return Err(invalid_request("date_range contains unsafe characters"));
        }
        let sort_key = text_or(request.get("sort_key"), "score");
        if !is_sort_key(&sort_key) {
            return Err(invalid_request(&format!(
                "unsupported sort_key: {sort_key}"
            )));
        }
        let sort_dir = text_or(request.get("sort_dir"), "desc").to_lowercase();
        if !SORT_DIRECTIONS.contains(&sort_dir.as_str()) {
            return Err(invalid_request(&format!(
                "unsupported sort_dir: {sort_dir}"
            )));
        }
        let within = |name: &str, smallest: u64, largest: u64| {
            request
                .get(name)
                .and_then(Json::as_u64)
                .filter(|number| (smallest..=largest).contains(number))
                .ok_or_else(|| {
                    invalid_request(&format!("{name} must be between {smallest} and {largest}"))
                })
        };
        Ok(Self {
            search,
            categories,
            date_range,
            sort_key,
            sort_dir,
            limit: within("limit", 1, KURATE_MAX_LIMIT)?,
            offset: within("offset", 0, MAX_OFFSET)?,
        })
    }

    #[must_use]
    pub fn to_json(&self) -> Json {
        object! {
            "search" => &self.search,
            "categories" => self.categories.clone(),
            "date_range" => &self.date_range,
            "sort_key" => &self.sort_key,
            "sort_dir" => &self.sort_dir,
            "limit" => self.limit,
            "offset" => self.offset,
        }
    }

    fn uri(&self, base_url: &str) -> String {
        let (offset, limit) = (self.offset.to_string(), self.limit.to_string());
        let categories = self.categories.join(",");
        let mut parameters = vec![
            ("dataset", "live"),
            ("sort_key", &self.sort_key),
            ("sort_dir", &self.sort_dir),
            ("offset", &offset),
            ("limit", &limit),
            ("include_categories", "false"),
            ("include_histograms", "false"),
        ];
        if self.date_range != "all" {
            parameters.push(("date_range", &self.date_range));
        }
        if !categories.is_empty() {
            parameters.push(("cats", &categories));
        }
        if !self.search.is_empty() {
            parameters.push(("search", &self.search));
        }
        format!("{base_url}/api/papers-list?{}", urlencode(&parameters))
    }
}

/// Python's `str(value or default).strip()`.
fn text_or(value: Option<&Json>, default: &str) -> String {
    match value {
        Some(value) if value.is_truthy() => strip(&to_str(value)).to_owned(),
        _ => default.to_owned(),
    }
}

/// The distinct non-empty texts of whatever Python would iterate over, sorted.
fn categories(value: Option<&Json>) -> Result<Vec<String>> {
    let texts: Vec<String> = match value {
        None => Vec::new(),
        Some(Json::Array(items)) => items.iter().map(to_str).collect(),
        Some(Json::Object(map)) => map.keys().cloned().collect(),
        Some(Json::Str(text)) => text.chars().map(String::from).collect(),
        Some(other) => return Err(not_iterable(other)),
    };
    let names: BTreeSet<&str> = texts.iter().map(|text| strip(text)).collect();
    Ok(names
        .into_iter()
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// One search, checked before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KurateRequest {
    base_url: String,
    query: Query,
    uri: String,
    timeout_seconds: u64,
}

impl KurateRequest {
    /// `request` holds the settings that [`Query::new`] reads.
    pub fn new(base_url: &str, request: &Map, timeout_seconds: u64) -> Result<Self> {
        let base_url = base_url.trim_end_matches('/').to_owned();
        let parts = SplitUrl::new(&base_url)?;
        if parts.scheme != "https" || parts.netloc != "kurate.org" {
            return Err(invalid_request("base_url must be https://kurate.org"));
        }
        let query = Query::new(request)?;
        let uri = query.uri(&base_url);
        if length(&uri) > MAX_URI_LENGTH {
            return Err(invalid_request(&format!(
                "request exceeds {MAX_URI_LENGTH} characters once encoded"
            )));
        }
        if !(1..=60).contains(&timeout_seconds) {
            return Err(invalid_request("timeout_seconds must be between 1 and 60"));
        }
        Ok(Self {
            base_url,
            query,
            uri,
            timeout_seconds,
        })
    }

    #[must_use]
    pub fn uri(&self) -> &str {
        &self.uri
    }

    #[must_use]
    pub const fn timeout_seconds(&self) -> u64 {
        self.timeout_seconds
    }

    /// Reads the HTTP status and the body, or `None` when the server could not be reached.
    pub fn read(self, response: Option<(u16, Vec<u8>)>) -> Result<KurateBatch> {
        let Some((status, body)) = response else {
            return Err(adapter_error(
                "REMOTE_UNAVAILABLE",
                "Kurate could not be reached",
            ));
        };
        if !(200..300).contains(&status) {
            return Err(adapter_error(
                "REMOTE_HTTP_ERROR",
                &format!("Kurate returned HTTP {status}"),
            ));
        }
        if body.len() > KURATE_MAX_RESPONSE_BYTES {
            return Err(adapter_error(
                "RESPONSE_TOO_LARGE",
                "Kurate response exceeded 4 MiB",
            ));
        }
        normalize_kurate_response(body, self.uri, self.query, &self.base_url)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct KurateBatch {
    pub request_uri: String,
    pub query: Query,
    pub candidates: Vec<Json>,
    pub raw_response: Vec<u8>,
    pub raw_response_ref: String,
    pub snapshot_ref: String,
}

pub fn normalize_kurate_response(
    raw: Vec<u8>,
    request_uri: String,
    query: Query,
    base_url: &str,
) -> Result<KurateBatch> {
    let payload = parse_strict_json(&raw, "response")
        .map_err(|detail| adapter_error("MALFORMED_RESPONSE", &detail))?;
    let payload = payload
        .as_object()
        .ok_or_else(|| schema_drift("top-level response must be an object"))?;
    let rows = payload
        .get("rows")
        .and_then(Exact::as_array)
        .ok_or_else(|| schema_drift("response rows must be a list"))?;
    if rows.len() as u64 > query.limit {
        return Err(schema_drift("response contains more rows than requested"));
    }
    let entry = |name| (name, payload.get(name).unwrap_or(&Exact::Null));
    let snapshot_ref = sha256_bytes(&canonical_bytes(["dataset", "total", "rows"].map(entry))?);
    let source = Source {
        request_uri: &request_uri,
        snapshot_ref: &snapshot_ref,
        query: &query,
        base_url,
    };
    let candidates = (query.offset..)
        .zip(rows)
        .map(|(position, row)| candidate(row, position, &source))
        .collect::<Result<Vec<_>>>()?;
    let keys: BTreeSet<_> = candidates
        .iter()
        .map(|candidate| candidate.get("candidate_key").and_then(Json::as_str))
        .collect();
    if keys.len() != candidates.len() {
        return Err(schema_drift("response contains duplicate paper candidates"));
    }
    Ok(KurateBatch {
        candidates,
        raw_response_ref: sha256_bytes(&raw),
        raw_response: raw,
        snapshot_ref,
        request_uri,
        query,
    })
}

/// Where the rows of one response come from.
struct Source<'a> {
    request_uri: &'a str,
    snapshot_ref: &'a str,
    query: &'a Query,
    base_url: &'a str,
}

fn candidate(row: &Exact, position: u64, source: &Source<'_>) -> Result<Json> {
    let row = row
        .as_object()
        .ok_or_else(|| schema_drift("paper row must be an object"))?;
    let text =
        |name: &str, maximum| bounded_text(row.get(name).and_then(Value::as_str), name, maximum);
    let paper_id = text("paper_id", 128)?;
    let arxiv_id = text("arxiv_id", 64)?;
    if !is_arxiv_id(arxiv_id) {
        return Err(schema_drift("arxiv_id contains unsafe characters"));
    }
    let arxiv_base = without_version(arxiv_id);
    let title = text("title", 10_000)?;
    let published = text("published", 128)?;
    let authors = bounded_list(row.get("authors"), "authors", 1024)?;
    let categories = bounded_list(row.get("categories"), "categories", 64)?;
    let authors = bounded_texts(authors, "author", 512)?;
    let categories = bounded_texts(categories, "category", 64)?;
    if !categories.iter().all(|category| is_category(category)) {
        return Err(schema_drift("paper category contains unsafe characters"));
    }
    let primary_category = text("category", 64)?;
    if !is_category(primary_category) {
        return Err(schema_drift("primary category contains unsafe characters"));
    }
    let metrics_milli = metrics_milli(row.get("ratings"))?;
    Ok(object! {
        "schema" => SCHEMA_DISCOVERY_CANDIDATE_V1,
        "provider" => KURATE_PROVIDER,
        "authority" => DISCOVERY_AUTHORITY,
        "candidate_key" => format!("kurate:{paper_id}:{arxiv_id}"),
        "work_key" => format!("arxiv:{arxiv_base}"),
        "paper" => object! {
            "provider_id" => paper_id,
            "arxiv_id" => arxiv_id,
            "arxiv_id_base" => arxiv_base,
            "title" => title,
            "authors" => authors,
            "primary_category" => primary_category,
            "categories" => categories,
            "published" => published,
        },
        "assessment" => object! {"metrics_milli" => metrics_milli, "scale" => scale()},
        "provenance" => object! {
            "paper_uri" => format!("{}/paper/{}", source.base_url, quote(paper_id)),
            "api_uri" => source.request_uri,
            "snapshot_ref" => source.snapshot_ref,
        },
        "selection" => object! {
            "sort_key" => &source.query.sort_key,
            "sort_dir" => &source.query.sort_dir,
            "position" => position,
        },
    })
}

fn scale() -> Json {
    object! {"minimum" => 0, "maximum" => 10_000, "unit" => "milli_point"}
}

/// The text without the space around it. Lengths count characters.
fn bounded_text<'a>(value: Option<&'a str>, field: &str, maximum: usize) -> Result<&'a str> {
    let text = value.map(strip).unwrap_or_default();
    if text.is_empty() {
        return Err(schema_drift(&format!("{field} must be a non-empty string")));
    }
    if length(text) > maximum {
        return Err(schema_drift(&format!(
            "{field} exceeds {maximum} characters"
        )));
    }
    Ok(text)
}

fn bounded_list<'a>(value: Option<&'a Exact>, field: &str, maximum: usize) -> Result<&'a [Exact]> {
    value
        .and_then(Value::as_array)
        .filter(|items| items.len() <= maximum)
        .ok_or_else(|| schema_drift(&format!("{field} must be a bounded list")))
}

fn bounded_texts<'a>(items: &'a [Exact], field: &str, maximum: usize) -> Result<Vec<&'a str>> {
    items
        .iter()
        .map(|item| bounded_text(item.as_str(), field, maximum))
        .collect()
}

fn metrics_milli(ratings: Option<&Exact>) -> Result<Map> {
    let ratings = ratings
        .and_then(Exact::as_object)
        .ok_or_else(|| schema_drift("ratings must be an object"))?;
    let unknown: BTreeSet<&str> = ratings
        .keys()
        .map(String::as_str)
        .filter(|name| !KURATE_METRICS.contains(name))
        .collect();
    if !unknown.is_empty() {
        return Err(schema_drift(&format!(
            "unknown rating fields: {}",
            joined(&unknown)
        )));
    }
    KURATE_METRICS
        .iter()
        .map(|metric| {
            let milli = metric_milli(ratings.get(*metric), metric)?;
            Ok(((*metric).to_owned(), milli.into()))
        })
        .collect()
}

fn metric_milli(value: Option<&Exact>, metric: &str) -> Result<Option<u64>> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let problem = |problem: &str| schema_drift(&format!("rating {metric} {problem}"));
    match value.to_number() {
        None => Err(problem("must be numeric or null")),
        Some(Number::Finite(number)) if number.is_between_0_and_10() => number
            .to_milli()
            .map(Some)
            .ok_or_else(|| problem("has excessive precision")),
        Some(_) => Err(problem("must be between 0 and 10")),
    }
}

fn joined(names: &BTreeSet<&str>) -> String {
    names.iter().copied().collect::<Vec<_>>().join(", ")
}

pub fn build_batch_object(batch: &KurateBatch, candidate_refs: &[String]) -> Result<Json> {
    if candidate_refs.len() != batch.candidates.len()
        || !candidate_refs.iter().all(|text| is_ref(text))
    {
        return Err(Error::value(
            "candidate_refs must bind every candidate with sha256 refs",
        ));
    }
    Ok(object! {
        "schema" => SCHEMA_DISCOVERY_BATCH_V1,
        "provider" => KURATE_PROVIDER,
        "authority" => DISCOVERY_AUTHORITY,
        "request" => batch.query.to_json(),
        "request_uri" => &batch.request_uri,
        "snapshot_ref" => &batch.snapshot_ref,
        "raw_response_ref" => &batch.raw_response_ref,
        "candidate_refs" => candidate_refs.to_vec(),
        "non_claims" => DISCOVERY_NON_CLAIMS.to_vec(),
    })
}

/// A search that failed, with the code and the detail of its error.
#[must_use]
pub fn build_failure_object(request: Map, code: &str, detail: &str) -> Json {
    object! {
        "schema" => SCHEMA_DISCOVERY_FAILURE_V1,
        "provider" => KURATE_PROVIDER,
        "authority" => DISCOVERY_AUTHORITY,
        "request" => request,
        "status" => "UNKNOWN",
        "error" => object! {"code" => code, "detail" => detail},
        "non_claim" => DISCOVERY_FAILURE_NON_CLAIM,
    }
}

fn is_whole_within(value: Option<&Json>, smallest: i64, largest: i64) -> bool {
    value
        .and_then(Json::as_int)
        .is_some_and(|number| (smallest.into()..=largest.into()).contains(number))
}

fn require_exact_keys(map: &Map, required: &[&str], label: &str) -> Result<()> {
    let expected: BTreeSet<&str> = required.iter().copied().collect();
    let actual: BTreeSet<&str> = map.keys().map(String::as_str).collect();
    let problems: Vec<String> = [
        ("missing", &expected - &actual),
        ("unknown", &actual - &expected),
    ]
    .iter()
    .filter(|(_, names)| !names.is_empty())
    .map(|(problem, names)| format!("{problem} {}", joined(names)))
    .collect();
    check(
        problems.is_empty(),
        &format!("{label} fields are invalid: {}", problems.join("; ")),
    )
}

fn canonical_text<'a>(value: Option<&'a Json>, field: &str, maximum: usize) -> Result<&'a str> {
    let given = value.and_then(Json::as_str);
    let text = bounded_text(given, field, maximum)?;
    check(
        given == Some(text),
        &format!("{field} must not contain leading or trailing whitespace"),
    )?;
    Ok(text)
}

fn validate_kurate_uri(value: Option<&Json>, path: &str, has_query: bool) -> Result<()> {
    let uri = canonical_text(value, "Kurate URI", MAX_URI_LENGTH)?;
    let parts = SplitUrl::new(uri)?;
    check(
        parts.scheme == "https"
            && parts.netloc == "kurate.org"
            && parts.fragment.is_empty()
            && parts.path == path
            && parts.query.is_empty() != has_query,
        "Kurate URI is outside the fixed adapter boundary",
    )
}

pub fn validate_discovery_candidate(candidate: &Map) -> Result<()> {
    check(
        says(candidate, "schema", SCHEMA_DISCOVERY_CANDIDATE_V1),
        "unsupported discovery candidate schema",
    )?;
    check(
        says(candidate, "provider", KURATE_PROVIDER)
            && says(candidate, "authority", DISCOVERY_AUTHORITY),
        "discovery candidate must be Kurate triage_only data",
    )?;
    let sections = ["paper", "assessment", "provenance", "selection"];
    let names = [
        "schema",
        "provider",
        "authority",
        "candidate_key",
        "work_key",
    ];
    require_exact_keys(
        candidate,
        &[&names[..], &sections].concat(),
        "discovery candidate",
    )?;
    let [Some(paper), Some(assessment), Some(provenance), Some(selection)] =
        sections.map(|name| candidate.get(name).and_then(Json::as_object))
    else {
        return Err(Error::value("discovery candidate sections must be objects"));
    };
    let paper_id = validate_paper(candidate, paper)?;
    validate_assessment(assessment)?;
    validate_provenance(provenance, paper_id)?;
    validate_selection(selection)
}

/// Returns the provider's own name for the paper.
fn validate_paper<'a>(candidate: &Map, paper: &'a Map) -> Result<&'a str> {
    require_exact_keys(
        paper,
        &[
            "provider_id",
            "arxiv_id",
            "arxiv_id_base",
            "title",
            "authors",
            "primary_category",
            "categories",
            "published",
        ],
        "discovery candidate paper",
    )?;
    let text =
        |name: &str, maximum| canonical_text(paper.get(name), &format!("paper.{name}"), maximum);
    let paper_id = text("provider_id", 128)?;
    let arxiv_id = text("arxiv_id", 64)?;
    check(is_arxiv_id(arxiv_id), "paper.arxiv_id is invalid")?;
    let arxiv_base = without_version(arxiv_id);
    check(
        says(paper, "arxiv_id_base", &arxiv_base),
        "paper.arxiv_id_base does not match paper.arxiv_id",
    )?;
    text("title", 10_000)?;
    text("published", 128)?;
    let list = |name: &str, maximum| {
        paper
            .get(name)
            .and_then(Json::as_array)
            .filter(|items| items.len() <= maximum)
            .ok_or_else(|| Error::value(format!("paper.{name} must be a bounded list")))
    };
    let authors = list("authors", 1024)?;
    let categories = list("categories", 64)?;
    for author in authors {
        canonical_text(Some(author), "paper.author", 512)?;
    }
    for category in categories {
        let category = canonical_text(Some(category), "paper.category", 64)?;
        check(is_category(category), "paper.category is invalid")?;
    }
    check(
        is_category(text("primary_category", 64)?),
        "paper.primary_category is invalid",
    )?;
    check(
        says(
            candidate,
            "candidate_key",
            &format!("kurate:{paper_id}:{arxiv_id}"),
        ),
        "candidate_key does not match the paper identity",
    )?;
    check(
        says(candidate, "work_key", &format!("arxiv:{arxiv_base}")),
        "work_key does not match the paper identity",
    )?;
    Ok(paper_id)
}

fn validate_assessment(assessment: &Map) -> Result<()> {
    require_exact_keys(assessment, &["metrics_milli", "scale"], "assessment")?;
    let metrics = assessment
        .get("metrics_milli")
        .and_then(Json::as_object)
        .filter(|metrics| {
            metrics.len() == KURATE_METRICS.len()
                && KURATE_METRICS
                    .iter()
                    .all(|name| metrics.contains_key(*name))
        })
        .ok_or_else(|| Error::value("discovery candidate metrics are incomplete"))?;
    let is_valid = |value: &Json| value.is_null() || is_whole_within(Some(value), 0, 10_000);
    if let Some((name, _)) = metrics.iter().find(|(_, value)| !is_valid(value)) {
        return Err(Error::value(format!(
            "discovery candidate metric {name} is invalid"
        )));
    }
    check(
        assessment
            .get("scale")
            .is_some_and(|given| given.py_eq(&scale())),
        "discovery candidate scale is invalid",
    )
}

fn validate_provenance(provenance: &Map, paper_id: &str) -> Result<()> {
    require_exact_keys(
        provenance,
        &["paper_uri", "api_uri", "snapshot_ref"],
        "provenance",
    )?;
    let paper_path = format!("/paper/{}", quote(paper_id));
    validate_kurate_uri(provenance.get("paper_uri"), &paper_path, false)?;
    validate_kurate_uri(provenance.get("api_uri"), "/api/papers-list", true)?;
    check(
        holds_ref(provenance, "snapshot_ref"),
        "discovery candidate snapshot_ref is invalid",
    )
}

fn holds_ref(map: &Map, name: &str) -> bool {
    map.get(name).and_then(as_ref).is_some()
}

fn validate_selection(selection: &Map) -> Result<()> {
    require_exact_keys(
        selection,
        &["sort_key", "sort_dir", "position"],
        "selection",
    )?;
    let sort_keys = [&KURATE_METRICS[..], &["published"]].concat();
    check(
        is_one_of(selection.get("sort_key"), &sort_keys)?,
        "discovery candidate sort_key is invalid",
    )?;
    check(
        is_one_of(selection.get("sort_dir"), &SORT_DIRECTIONS)?,
        "discovery candidate sort_dir is invalid",
    )?;
    check(
        is_whole_within(selection.get("position"), 0, 1_000_040),
        "discovery candidate position is invalid",
    )
}

pub fn validate_discovery_batch(batch: &Map) -> Result<()> {
    check(
        says(batch, "schema", SCHEMA_DISCOVERY_BATCH_V1),
        "unsupported discovery batch schema",
    )?;
    check(
        says(batch, "provider", KURATE_PROVIDER) && says(batch, "authority", DISCOVERY_AUTHORITY),
        "discovery batch must be Kurate triage_only data",
    )?;
    require_exact_keys(
        batch,
        &[
            "schema",
            "provider",
            "authority",
            "request",
            "request_uri",
            "snapshot_ref",
            "raw_response_ref",
            "candidate_refs",
            "non_claims",
        ],
        "discovery batch",
    )?;
    for name in ["snapshot_ref", "raw_response_ref"] {
        check(
            holds_ref(batch, name),
            &format!("discovery batch {name} is invalid"),
        )?;
    }
    let refs = distinct_refs(batch.get("candidate_refs"))
        .ok_or_else(|| Error::value("discovery batch candidate_refs are invalid"))?;
    let request = batch.get("request").unwrap_or(&Json::Null);
    let (Some(settings), Some(non_claims)) = (
        request.as_object(),
        batch.get("non_claims").and_then(Json::as_array),
    ) else {
        return Err(Error::value(
            "discovery batch request and non_claims are required",
        ));
    };
    require_exact_keys(settings, &REQUEST_FIELDS, "discovery request")?;
    let query = Query::new(settings)?;
    check(
        request.py_eq(&query.to_json()),
        "discovery request is not canonical",
    )?;
    check(
        says(batch, "request_uri", &query.uri(KURATE_BASE_URL)),
        "discovery batch request_uri does not match its request",
    )?;
    check(
        refs as u64 <= query.limit,
        "discovery batch has more candidates than requested",
    )?;
    check(
        non_claims
            .iter()
            .map(Json::as_str)
            .eq(DISCOVERY_NON_CLAIMS.map(Some)),
        "discovery batch non_claims are invalid",
    )
}

/// How many references a list holds, when it holds nothing else and none twice.
fn distinct_refs(value: Option<&Json>) -> Option<usize> {
    let refs = value?.as_array()?;
    let distinct: BTreeSet<&str> = refs.iter().map(as_ref).collect::<Option<_>>()?;
    (distinct.len() == refs.len() && refs.len() as u64 <= KURATE_MAX_LIMIT).then_some(refs.len())
}

pub fn validate_discovery_failure(failure: &Map) -> Result<()> {
    check(
        says(failure, "schema", SCHEMA_DISCOVERY_FAILURE_V1),
        "unsupported discovery failure schema",
    )?;
    check(
        says(failure, "provider", KURATE_PROVIDER)
            && says(failure, "authority", DISCOVERY_AUTHORITY),
        "discovery failure must be Kurate triage_only data",
    )?;
    require_exact_keys(
        failure,
        &[
            "schema",
            "provider",
            "authority",
            "request",
            "status",
            "error",
            "non_claim",
        ],
        "discovery failure",
    )?;
    check(
        says(failure, "status", "UNKNOWN"),
        "discovery failure status must be UNKNOWN",
    )?;
    let [Some(request), Some(error)] =
        ["request", "error"].map(|name| failure.get(name).and_then(Json::as_object))
    else {
        return Err(Error::value(
            "discovery failure request and error are required",
        ));
    };
    validate_failed_request(request)?;
    require_exact_keys(error, &["code", "detail"], "discovery failure error")?;
    let text = |name| error.get(name).and_then(Json::as_str);
    bounded_text(text("code"), "error.code", 128)?;
    bounded_text(text("detail"), "error.detail", 1024)?;
    check(
        says(failure, "non_claim", DISCOVERY_FAILURE_NON_CLAIM),
        "discovery failure non_claim is invalid",
    )
}

/// The settings of a search that failed only have to be small.
fn validate_failed_request(request: &Map) -> Result<()> {
    require_exact_keys(request, &REQUEST_FIELDS, "failed discovery request")?;
    let is_text = |value: Option<&Json>, maximum| {
        value
            .and_then(Json::as_str)
            .is_some_and(|text| length(text) <= maximum)
    };
    let invalid = |name| format!("failed discovery request {name} is invalid");
    check(is_text(request.get("search"), 2048), &invalid("search"))?;
    let categories = request.get("categories").and_then(Json::as_array);
    check(
        categories.is_some_and(|items| {
            items.len() <= 64 && items.iter().all(|item| is_text(Some(item), 256))
        }),
        "failed discovery request categories are invalid",
    )?;
    for name in ["date_range", "sort_key", "sort_dir"] {
        let value = request.get(name);
        check(
            is_text(value, 256) && value.is_some_and(Json::is_truthy),
            &invalid(name),
        )?;
    }
    for name in ["limit", "offset"] {
        let (smallest, largest) = (i32::MIN.into(), i32::MAX.into());
        check(
            is_whole_within(request.get(name), smallest, largest),
            &invalid(name),
        )?;
    }
    Ok(())
}
