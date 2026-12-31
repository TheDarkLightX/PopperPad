//! Consistency checks of a pad: its hash chain, its objects and what they refer to.

use crate::cas::Store;
use crate::log::{Log, LogText};
use indexmap::{IndexMap, IndexSet};
use popperpad_core::json::{dumps, Layout};
use popperpad_core::log::mapping;
use popperpad_core::pyrepr::{repr_str, to_str};
use popperpad_core::refs::as_ref;
use popperpad_core::schemas::{
    SCHEMA_ARTIFACT_V1, SCHEMA_CONTEXT_V1, SCHEMA_DOMAIN_V1, SCHEMA_EDGE_V1, SCHEMA_EVIDENCE_V1,
    SCHEMA_HYPOTHESIS_V1, SCHEMA_MARKET_BOUNTY_V1, SCHEMA_MARKET_EVENT_V1, SCHEMA_RECIPE_V1,
};
use popperpad_core::validate::validate_object;
use popperpad_core::{object, Error, Json, Map, Result};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq)]
pub struct DoctorReport {
    /// Objects with a `kind`, and what is wrong.
    pub issues: Vec<Json>,
    pub stats: DoctorStats,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoctorStats {
    /// How many records of the log add an object or a blob.
    pub objects: usize,
    pub blobs: usize,
    /// How many of the objects that can be read have each schema.
    pub schemas: BTreeMap<String, usize>,
    /// The log's length and its last hash, or those of the part before the damage.
    pub event_count: usize,
    pub head: String,
}

impl DoctorReport {
    #[must_use]
    pub fn ok(&self) -> bool {
        self.issues.is_empty()
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        let schemas = self.stats.schemas.iter();
        let schemas = schemas.map(|(schema, count)| (schema.clone(), Json::from(*count)));
        object! {
            "ok" => self.ok(),
            "issues" => self.issues.clone(),
            "stats" => object! {
                "objects" => self.stats.objects,
                "blobs" => self.stats.blobs,
                "schemas" => schemas.collect::<Map>(),
                "event_count" => self.stats.event_count,
                "head" => &self.stats.head,
            },
        }
    }

    /// The report if there is no issue, or an error that shows it.
    pub fn require_ok(self) -> Result<Self> {
        if self.ok() {
            return Ok(self);
        }
        Err(Error::value(dumps(&self.as_json(), Layout::Pretty)?))
    }
}

/// Check everything that the log names.
#[must_use]
pub fn check(store: &Store, log: &Log) -> DoctorReport {
    let mut doctor = Doctor {
        store,
        issues: Vec::new(),
        blob_errors: BTreeMap::new(),
    };
    let text = log.read().unwrap_or_else(|error| {
        doctor.log_issue(&error);
        LogText::default()
    });
    if let Err(error) = text.verify() {
        doctor.log_issue(&error);
    }
    let mut stats = DoctorStats::default();
    let objects = doctor.load_objects(&text, &mut stats);
    for (reference, object) in &objects {
        doctor.check_references(reference, object, &objects);
    }
    if let Some(cycle) = find_cycle(&supersedes_graph(&objects)) {
        let issue = object! {"kind" => "supersedes_cycle", "cycle" => cycle};
        doctor.issues.push(issue);
    }
    doctor.count_records(&text, &mut stats);
    DoctorReport {
        issues: doctor.issues,
        stats,
    }
}

/// The objects that can be read, in the order in which the log first names them.
type Objects = IndexMap<String, Map>;

struct Doctor<'a> {
    store: &'a Store,
    issues: Vec<Json>,
    /// Why a blob cannot be read, if it cannot. Each is read and hashed once, however many objects use it.
    blob_errors: BTreeMap<String, Option<String>>,
}

fn shown(error: &Error) -> String {
    format!("{}: {}", error.class, error.message)
}

fn schema_of(object: &Map) -> &str {
    let schema = object.get("schema").and_then(Json::as_str);
    schema.unwrap_or_default()
}

/// The items of a list. A field that is missing or null has none.
fn items<'a>(object: &'a Map, name: &str) -> &'a [Json] {
    let list = object.get(name).and_then(Json::as_array);
    list.unwrap_or_default()
}

/// A field that is there and not null.
fn given<'a>(object: &'a Map, name: &str) -> Option<&'a Json> {
    object.get(name).filter(|value| !value.is_null())
}

impl Doctor<'_> {
    /// The same damage stops every way to read the log, so it is reported once.
    fn log_issue(&mut self, error: &Error) {
        let issue = object! {"kind" => "log", "error" => shown(error)};
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }

    /// Do some work for every record up to the first that cannot be read, which is an issue.
    fn for_each(
        &mut self,
        records: impl Iterator<Item = Result<Json>>,
        mut work: impl FnMut(&mut Self, usize, &Map),
    ) {
        for (record, place) in records.zip(1..) {
            match record.as_ref().map_err(Error::clone).and_then(mapping) {
                Ok(record) => work(self, place, record),
                Err(error) => return self.log_issue(&error),
            }
        }
    }

    fn count_records(&mut self, log: &LogText, stats: &mut DoctorStats) {
        self.for_each(log.raw_records(), |_, place, record| {
            stats.event_count = place;
            stats.head = record.get("record_hash").map_or_else(String::new, to_str);
        });
    }

    fn load_objects(&mut self, log: &LogText, stats: &mut DoctorStats) -> Objects {
        let mut objects = Objects::new();
        self.for_each(log.records(), |doctor, place, record| {
            match record.get("op").and_then(Json::as_str) {
                Some("add_object") => {
                    stats.objects += 1;
                    if let Some((reference, object)) = doctor.load_object(place, record) {
                        let schema = schema_of(&object).to_owned();
                        *stats.schemas.entry(schema).or_default() += 1;
                        objects.insert(reference, object);
                    }
                }
                Some("add_blob") => {
                    stats.blobs += 1;
                    doctor.load_blob(place, record);
                }
                _ => {}
            }
        });
        objects
    }

    fn load_object(&mut self, place: usize, record: &Map) -> Option<(String, Map)> {
        let Some(reference) = record.get("obj_ref").and_then(as_ref) else {
            self.record_issue(place, "invalid obj_ref");
            return None;
        };
        match self.read_object(reference) {
            Ok(object) => Some((reference.to_owned(), object)),
            Err(error) => {
                let error = shown(&error);
                let issue = object! {"kind" => "object", "ref" => reference, "error" => error};
                self.issues.push(issue);
                None
            }
        }
    }

    fn read_object(&self, reference: &str) -> Result<Map> {
        let object = self.store.get_json(reference)?;
        validate_object(&object)?;
        mapping(&object).cloned()
    }

    fn load_blob(&mut self, place: usize, record: &Map) {
        let Some(reference) = record.get("blob_ref").and_then(as_ref) else {
            return self.record_issue(place, "invalid blob_ref");
        };
        if given(record, "media_type").is_some_and(|kind| kind.as_str().is_none()) {
            self.record_issue(place, "invalid media_type");
        }
        if let Some(error) = self.blob_error(reference) {
            let issue = object! {"kind" => "blob", "ref" => reference, "error" => error};
            self.issues.push(issue);
        }
    }

    fn record_issue(&mut self, place: usize, error: &str) {
        let issue = object! {"kind" => "record", "line" => place, "error" => error};
        self.issues.push(issue);
    }

    /// Why a blob cannot be read, if it cannot.
    fn blob_error(&mut self, reference: &str) -> Option<String> {
        if let Some(known) = self.blob_errors.get(reference) {
            return known.clone();
        }
        let error = self.store.get(reference).err().map(|error| shown(&error));
        self.blob_errors.insert(reference.to_owned(), error.clone());
        error
    }

    /// Check what one object refers to. It is valid, so that every field has its form.
    fn check_references(&mut self, reference: &str, object: &Map, objects: &Objects) {
        let mut check = |target: Option<&Json>, place: String, schema: Option<&str>| {
            self.require_object(target, format!("{place} ({reference})"), schema, objects);
        };
        match schema_of(object) {
            SCHEMA_EDGE_V1 => {
                check(object.get("from_ref"), "edge.from_ref".to_owned(), None);
                check(object.get("to_ref"), "edge.to_ref".to_owned(), None);
                if let Some(context) = given(object, "context_ref") {
                    let place = "edge.context_ref".to_owned();
                    check(Some(context), place, Some(SCHEMA_CONTEXT_V1));
                }
                for (at, evidence) in items(object, "evidence_refs").iter().enumerate() {
                    let place = format!("edge.evidence_refs[{at}]");
                    check(Some(evidence), place, Some(SCHEMA_EVIDENCE_V1));
                }
                if object.get("edge_type").and_then(Json::as_str) == Some("semantic") {
                    for (at, obligation) in items(object, "obligations").iter().enumerate() {
                        let place = format!("edge.obligations[{at}].recipe_ref");
                        check(obligation.get("recipe_ref"), place, Some(SCHEMA_RECIPE_V1));
                    }
                }
            }
            SCHEMA_EVIDENCE_V1 => {
                let place = "evidence.recipe_ref".to_owned();
                check(object.get("recipe_ref"), place, Some(SCHEMA_RECIPE_V1));
                if let Some(context) = given(object, "context_ref") {
                    let place = "evidence.context_ref".to_owned();
                    check(Some(context), place, Some(SCHEMA_CONTEXT_V1));
                }
                for (at, subject) in items(object, "subject_refs").iter().enumerate() {
                    check(Some(subject), format!("evidence.subject_refs[{at}]"), None);
                }
                for stream in ["stdout_ref", "stderr_ref"] {
                    let blob = object.get(stream).filter(|blob| blob.is_truthy());
                    if let Some(blob) = blob {
                        self.require_blob(blob, format!("evidence.{stream} ({reference})"));
                    }
                }
                for (at, output) in items(object, "outputs").iter().enumerate() {
                    let place = format!("evidence.outputs[{at}].ref ({reference})");
                    self.require_blob(output.get("ref").unwrap_or(&Json::Null), place);
                }
            }
            SCHEMA_ARTIFACT_V1 => {
                let blob = object.get("blob_ref").unwrap_or(&Json::Null);
                self.require_blob(blob, format!("artifact.blob_ref ({reference})"));
            }
            SCHEMA_HYPOTHESIS_V1 => {
                for (name, schema) in [
                    ("domain_ref", SCHEMA_DOMAIN_V1),
                    ("context_ref", SCHEMA_CONTEXT_V1),
                ] {
                    if let Some(target) = given(object, name) {
                        check(Some(target), format!("hypothesis.{name}"), Some(schema));
                    }
                }
                for (at, recipe) in items(object, "check_recipe_refs").iter().enumerate() {
                    let place = format!("hypothesis.check_recipe_refs[{at}]");
                    check(Some(recipe), place, Some(SCHEMA_RECIPE_V1));
                }
            }
            SCHEMA_CONTEXT_V1 => {
                if let Some(domain) = given(object, "domain_ref") {
                    let place = "context.domain_ref".to_owned();
                    check(Some(domain), place, Some(SCHEMA_DOMAIN_V1));
                }
            }
            SCHEMA_RECIPE_V1 => self.check_recipe(reference, object),
            SCHEMA_MARKET_BOUNTY_V1 => {
                let Some(terms) = object.get("terms").and_then(Json::as_object) else {
                    return;
                };
                let place = |name: &str| format!("bounty.terms.{name}");
                check(
                    terms.get("claim_ref"),
                    place("claim_ref"),
                    Some(SCHEMA_HYPOTHESIS_V1),
                );
                for recipe in items(terms, "accepted_recipe_refs") {
                    let place = place("accepted_recipe_refs");
                    check(Some(recipe), place, Some(SCHEMA_RECIPE_V1));
                }
                if let Some(context) = given(terms, "context_ref") {
                    check(Some(context), place("context_ref"), Some(SCHEMA_CONTEXT_V1));
                }
            }
            SCHEMA_MARKET_EVENT_V1 => {
                let place = "market_event.bounty_ref".to_owned();
                check(
                    object.get("bounty_ref"),
                    place,
                    Some(SCHEMA_MARKET_BOUNTY_V1),
                );
                let Some(action) = object.get("action").and_then(Json::as_object) else {
                    return;
                };
                for evidence in items(action, "evidence_refs") {
                    let place = "market_event.action.evidence_refs".to_owned();
                    check(Some(evidence), place, Some(SCHEMA_EVIDENCE_V1));
                }
                for artifact in items(action, "artifact_refs") {
                    let known = as_ref(artifact).is_some_and(|one| objects.contains_key(one));
                    if !known {
                        let place = format!("market_event.action.artifact_refs ({reference})");
                        self.require_blob(artifact, place);
                    }
                }
            }
            _ => {}
        }
    }

    /// The bytes that a recipe takes from the store.
    fn check_recipe(&mut self, reference: &str, recipe: &Map) {
        let files = recipe.get("files").and_then(Json::as_object);
        for (name, file) in files.into_iter().flatten() {
            if let Some(blob) = file.get("ref") {
                let place = format!("recipe.files[{}].ref ({reference})", repr_str(name));
                self.require_blob(blob, place);
            }
        }
        if let Some(blob) = recipe.get("stdin").and_then(|stdin| stdin.get("ref")) {
            self.require_blob(blob, format!("recipe.stdin.ref ({reference})"));
        }
    }

    /// The log must name the object, and it must have the schema if one is given.
    fn require_object(
        &mut self,
        target: Option<&Json>,
        place: String,
        schema: Option<&str>,
        objects: &Objects,
    ) {
        let target = target.unwrap_or(&Json::Null);
        let Some(reference) = as_ref(target) else {
            return self.ref_issue("ref", place, "invalid sha256 ref", &to_str(target));
        };
        let Some(object) = objects.get(reference) else {
            let problem = match self.store.get_json(reference) {
                Ok(object) if validate_object(&object).is_ok() => {
                    "ref exists in CAS but is not logged"
                }
                Ok(object) if object.as_object().is_none() => {
                    "ref exists in CAS but is not an object"
                }
                _ => "missing object ref",
            };
            return self.ref_issue("ref", place, problem, reference);
        };
        let found = schema_of(object);
        if let Some(expected) = schema.filter(|schema| *schema != found) {
            self.issues.push(object! {
                "kind" => "ref",
                "where" => place,
                "error" => "schema mismatch",
                "ref" => reference,
                "expected" => expected,
                "got" => found,
            });
        }
    }

    fn require_blob(&mut self, target: &Json, place: String) {
        let Some(reference) = as_ref(target) else {
            return self.ref_issue("blob_ref", place, "invalid sha256 ref", &to_str(target));
        };
        if let Some(error) = self.blob_error(reference) {
            self.ref_issue("blob_ref", place, &error, reference);
        }
    }

    fn ref_issue(&mut self, kind: &str, place: String, error: &str, reference: &str) {
        self.issues.push(object! {
            "kind" => kind,
            "where" => place,
            "error" => error,
            "ref" => reference,
        });
    }
}

type Graph = IndexMap<String, Vec<String>>;

/// Which objects each object supersedes.
fn supersedes_graph(objects: &Objects) -> Graph {
    let mut graph = Graph::new();
    for edge in objects.values() {
        let kind = edge.get("edge_type").and_then(Json::as_str);
        if schema_of(edge) != SCHEMA_EDGE_V1 || kind != Some("supersedes") {
            continue;
        }
        let end = |name| edge.get(name).and_then(as_ref).map(str::to_owned);
        if let (Some(from), Some(to)) = (end("from_ref"), end("to_ref")) {
            graph.entry(from).or_default().push(to);
        }
    }
    graph
}

/// The first way that leads back to where it started. The chain of an attacker can be longer than any stack, so the
/// search keeps its own.
fn find_cycle(graph: &Graph) -> Option<Vec<String>> {
    let targets = |from: &String| graph.get(from).map_or(&[][..], Vec::as_slice).iter();
    let mut visited: BTreeSet<&String> = BTreeSet::new();
    for start in graph.keys() {
        if !visited.insert(start) {
            continue;
        }
        let mut way = IndexSet::from([start]);
        let mut open = vec![targets(start)];
        while let Some(next) = open.last_mut() {
            match next.next() {
                None => {
                    open.pop();
                    way.pop();
                }
                Some(target) => {
                    if let Some(at) = way.get_index_of(target) {
                        let cycle = way.iter().skip(at).copied().chain([target]);
                        return Some(cycle.cloned().collect());
                    }
                    if visited.insert(target) {
                        way.insert(target);
                        open.push(targets(target));
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(edges: &[(&str, &[&str])]) -> Graph {
        let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        let edges = edges.iter().map(|&(from, to)| (from.to_owned(), owned(to)));
        edges.collect()
    }

    #[test]
    fn a_cycle_is_shown_from_where_it_starts() {
        let shared = graph(&[("a", &["b", "c"]), ("b", &["d"]), ("c", &["d"])]);
        assert_eq!(find_cycle(&shared), None);
        let round = graph(&[
            ("a", &["b"]),
            ("b", &["c", "d"]),
            ("d", &["e"]),
            ("e", &["b"]),
        ]);
        let cycle = find_cycle(&round).expect("b leads back to b");
        assert_eq!(cycle, ["b", "d", "e", "b"]);
        assert_eq!(
            find_cycle(&graph(&[("a", &["a"])])).expect("a loop").len(),
            2
        );
    }

    #[test]
    fn a_chain_can_be_longer_than_the_stack() {
        let name = |number: usize| number.to_string();
        let chain = (0..200_000).map(|number| (name(number), vec![name(number + 1)]));
        assert_eq!(find_cycle(&chain.collect()), None);
    }
}
