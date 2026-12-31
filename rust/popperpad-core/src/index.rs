//! What the log says about objects, kept so that questions about edges need not read the whole log.
//!
//! The index is a projection of the log: adding records one at a time and rebuilding it give the same value. The log
//! names an edge's object but not what the edge connects, so [`edge_targets`] and [`semantic_adjacency`] take the
//! edge objects. A store that keeps their answers has to read every edge again once [`PadIndex::insert`] says so.
//! A missing or damaged edge is then reported by the next question about edges.

use crate::json::{Json, Map};
use crate::pyrepr::to_str;
use crate::refs::as_ref;
use crate::schemas::SCHEMA_EDGE_V1;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PadIndex {
    schema_to_refs: BTreeMap<String, BTreeSet<String>>,
    edge_refs: BTreeSet<String>,
}

impl PadIndex {
    #[must_use]
    pub fn rebuild_from_log<'a>(records: impl IntoIterator<Item = &'a Map>) -> Self {
        let mut index = Self::default();
        for record in records {
            index.insert(record);
        }
        index
    }

    /// Adds one log record. Returns whether it is an edge record, which puts earlier answers about edges out of date.
    pub fn insert(&mut self, record: &Map) -> bool {
        let text = |name| record.get(name).and_then(Json::as_str);
        if text("op") != Some("add_object") {
            return false;
        }
        let Some(reference) = record.get("obj_ref").and_then(as_ref) else {
            return false;
        };
        let schema = record.get("obj_schema").map_or_else(String::new, to_str);
        let is_edge = text("obj_schema") == Some(SCHEMA_EDGE_V1);
        if is_edge && text("authority_scope") != Some("import_quarantined") {
            self.edge_refs.insert(reference.to_owned());
        }
        self.schema_to_refs
            .entry(schema)
            .or_default()
            .insert(reference.to_owned());
        is_edge
    }

    pub fn refs_by_schema(&self, schema: &str) -> impl Iterator<Item = &str> {
        let refs = self.schema_to_refs.get(schema);
        refs.into_iter().flatten().map(String::as_str)
    }

    /// The edges whose objects [`edge_targets`] and [`semantic_adjacency`] need. Quarantined ones are left out.
    #[must_use]
    pub const fn edge_refs(&self) -> &BTreeSet<String> {
        &self.edge_refs
    }
}

/// The edges that point to each ref. An edge without a valid target points nowhere.
#[must_use]
pub fn edge_targets<'a>(
    edges: impl IntoIterator<Item = (&'a str, &'a Map)>,
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let mut targets: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (edge_ref, edge) in edges {
        if let Some(to_ref) = edge.get("to_ref").and_then(as_ref) {
            targets.entry(to_ref).or_default().insert(edge_ref);
        }
    }
    targets
}

/// The semantic edges that lead away from each ref, as (edge, next ref). An edge tagged `≅` leads both ways.
#[must_use]
pub fn semantic_adjacency<'a>(
    edges: impl IntoIterator<Item = (&'a str, &'a Map)>,
) -> BTreeMap<&'a str, Vec<(&'a str, &'a str)>> {
    let mut adjacency: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (edge_ref, edge) in edges {
        let text = |name| edge.get(name).and_then(Json::as_str);
        if text("edge_type") != Some("semantic") {
            continue;
        }
        let ends = (edge.get("from_ref"), edge.get("to_ref"));
        let (Some(from_ref), Some(to_ref)) = (ends.0.and_then(as_ref), ends.1.and_then(as_ref))
        else {
            continue;
        };
        adjacency
            .entry(from_ref)
            .or_default()
            .push((edge_ref, to_ref));
        if text("tag") == Some("≅") {
            adjacency
                .entry(to_ref)
                .or_default()
                .push((edge_ref, from_ref));
        }
    }
    adjacency
}
