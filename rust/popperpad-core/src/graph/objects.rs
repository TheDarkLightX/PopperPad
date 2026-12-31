//! The snapshots of [`crate::graph`] read from stored JSON objects. Objects of another shape are passed over.

use super::{
    derive_status, find_transfer_paths as find_paths, path_limit, EvidenceRecord, Obligation,
    RecipeRecord, SemanticEdge, Side, StatusResult, StatusSnapshot, TransferPath, TransferSnapshot,
    TruthEdge,
};
use crate::error::{require, Result};
use crate::json::{Json, Map};
use crate::provenance::{derive_provenance, ProvenanceResult};
use crate::pyrepr::to_str;
use crate::refs::{as_ref, is_ref};
use crate::schemas::{SCHEMA_EDGE_V1, SCHEMA_EVIDENCE_V1, SCHEMA_RECIPE_V1};
use std::collections::BTreeSet;

fn has_schema(raw: &Map, schema: &str) -> bool {
    raw.get("schema").and_then(Json::as_str) == Some(schema)
}

fn ref_field<'a>(raw: &'a Map, name: &str) -> Option<&'a str> {
    raw.get(name).and_then(as_ref)
}

/// `Some(None)` when there is no context, and nothing when it is not a ref.
fn context_field(raw: &Map) -> Option<Option<&str>> {
    match raw.get("context_ref") {
        None | Some(Json::Null) => Some(None),
        Some(value) => as_ref(value).map(Some),
    }
}

/// The items of a list. Any empty value stands for an empty list, and any other value is no list.
fn list_field<'a>(raw: &'a Map, name: &str) -> Option<&'a [Json]> {
    match raw.get(name) {
        Some(value) if value.is_truthy() => value.as_array(),
        _ => Some(&[]),
    }
}

fn refs_field(raw: &Map, name: &str) -> Option<Vec<String>> {
    let refs = list_field(raw, name)?.iter().filter_map(as_ref);
    Some(refs.map(str::to_owned).collect())
}

fn text_field(raw: &Map, name: &str, default: &str) -> String {
    raw.get(name).map_or_else(|| default.to_owned(), to_str)
}

fn parse_evidence(reference: &str, raw: &Map) -> Result<Option<EvidenceRecord>> {
    if !has_schema(raw, SCHEMA_EVIDENCE_V1) {
        return Ok(None);
    }
    let (Some(recipe_ref), Some(context_ref), Some(subject_refs), Some(result)) = (
        ref_field(raw, "recipe_ref"),
        context_field(raw),
        refs_field(raw, "subject_refs"),
        raw.get("result").and_then(Json::as_object),
    ) else {
        return Ok(None);
    };
    let status = text_field(result, "status", "");
    EvidenceRecord::new(reference, recipe_ref, context_ref, subject_refs, &status).map(Some)
}

fn parse_recipe(reference: &str, raw: &Map) -> Result<Option<RecipeRecord>> {
    if !has_schema(raw, SCHEMA_RECIPE_V1) {
        return Ok(None);
    }
    let verdict_on_pass = text_field(raw, "verdict_on_pass", "support");
    RecipeRecord::new(reference, &verdict_on_pass).map(Some)
}

fn parse_truth_edge(reference: &str, raw: &Map) -> Result<Option<TruthEdge>> {
    if !has_schema(raw, SCHEMA_EDGE_V1) {
        return Ok(None);
    }
    let kind = raw.get("edge_type").and_then(Json::as_str);
    let (Some(kind), Some(from_ref), Some(to_ref), Some(context_ref), Some(evidence_refs)) = (
        kind.and_then(Side::parse),
        ref_field(raw, "from_ref"),
        ref_field(raw, "to_ref"),
        context_field(raw),
        refs_field(raw, "evidence_refs"),
    ) else {
        return Ok(None);
    };
    TruthEdge::new(
        reference,
        kind,
        from_ref,
        to_ref,
        context_ref,
        evidence_refs,
    )
    .map(Some)
}

fn parse_semantic_edge(reference: &str, raw: &Map) -> Result<Option<SemanticEdge>> {
    if raw.get("edge_type").and_then(Json::as_str) != Some("semantic") {
        return Ok(None);
    }
    let (Some(from_ref), Some(to_ref)) = (ref_field(raw, "from_ref"), ref_field(raw, "to_ref"))
    else {
        return Ok(None);
    };
    let obligations = list_field(raw, "obligations")
        .unwrap_or_default()
        .iter()
        .filter_map(Json::as_object)
        .filter_map(|value| Some((value, ref_field(value, "recipe_ref")?)))
        .map(|(value, recipe_ref)| {
            Obligation::new(&text_field(value, "obligation_id", ""), recipe_ref)
        })
        .collect::<Result<_>>()?;
    let evidence_refs = refs_field(raw, "evidence_refs").unwrap_or_default();
    let tag = text_field(raw, "tag", "");
    SemanticEdge::new(
        reference,
        from_ref,
        to_ref,
        &tag,
        obligations,
        evidence_refs,
    )
    .map(Some)
}

/// The records of the wanted refs that `objects` holds, in the order of the refs.
fn read_objects<Record>(
    refs: &BTreeSet<String>,
    objects: &Map,
    parse: impl Fn(&str, &Map) -> Result<Option<Record>>,
) -> Result<Vec<Record>> {
    refs.iter()
        .filter_map(|reference| Some((reference, objects.get(reference)?.as_object()?)))
        .filter_map(|(reference, raw)| parse(reference, raw).transpose())
        .collect()
}

/// Derives a hypothesis's status from its edges and the evidence and recipe objects by ref.
pub fn compute_status(
    edges: &[(&str, &Map)],
    hyp_ref: &str,
    context_ref: Option<&str>,
    objects: &Map,
    accepted_recipe_refs: &BTreeSet<String>,
) -> Result<StatusResult> {
    status_snapshot(edges, hyp_ref, context_ref, objects, accepted_recipe_refs)
        .map(|snapshot| derive_status(&snapshot))
}

/// The same snapshot as [`compute_status`], with every derivation kept.
pub fn compute_provenance(
    edges: &[(&str, &Map)],
    hyp_ref: &str,
    context_ref: Option<&str>,
    objects: &Map,
    accepted_recipe_refs: &BTreeSet<String>,
) -> Result<ProvenanceResult> {
    status_snapshot(edges, hyp_ref, context_ref, objects, accepted_recipe_refs)
        .map(|snapshot| derive_provenance(&snapshot))
}

pub fn status_snapshot(
    edges: &[(&str, &Map)],
    hyp_ref: &str,
    context_ref: Option<&str>,
    objects: &Map,
    accepted_recipe_refs: &BTreeSet<String>,
) -> Result<StatusSnapshot> {
    require(is_ref(hyp_ref), "invalid hypothesis ref")?;
    require(context_ref.is_none_or(is_ref), "invalid context ref")?;
    let edges: Vec<TruthEdge> = edges
        .iter()
        .filter_map(|(reference, raw)| parse_truth_edge(reference, raw).transpose())
        .collect::<Result<_>>()?;
    let cited = edges.iter().flat_map(|edge| edge.evidence_refs().to_vec());
    let evidence = read_objects(&cited.collect(), objects, parse_evidence)?;
    let recipes = read_objects(accepted_recipe_refs, objects, parse_recipe)?;
    StatusSnapshot::new(
        hyp_ref,
        context_ref,
        accepted_recipe_refs.clone(),
        edges,
        evidence,
        recipes,
    )
}

fn semantic_edges(edges: &[(&str, &Map)]) -> Result<Vec<SemanticEdge>> {
    edges
        .iter()
        .filter_map(|(reference, raw)| parse_semantic_edge(reference, raw).transpose())
        .collect()
}

fn cited_by(edges: &[SemanticEdge]) -> BTreeSet<String> {
    edges
        .iter()
        .flat_map(|edge| edge.evidence_refs().to_vec())
        .collect()
}

/// The evidence that [`find_transfer_paths`] needs for these edges.
pub fn transfer_evidence_refs(edges: &[(&str, &Map)]) -> Result<BTreeSet<String>> {
    Ok(cited_by(&semantic_edges(edges)?))
}

/// Finds the transfer paths over semantic edges. `evidence` holds the objects of [`transfer_evidence_refs`] that
/// could be read. The others count as missing.
pub fn find_transfer_paths(
    edges: &[(&str, &Map)],
    from_ref: &str,
    to_ref: &str,
    max_depth: i64,
    require_validated: bool,
    evidence: &Map,
) -> Result<Vec<TransferPath>> {
    require(is_ref(from_ref) && is_ref(to_ref), "invalid from/to ref")?;
    require(path_limit(max_depth).is_some(), "max_depth out of bounds")?;
    let edges = semantic_edges(edges)?;
    let evidence = read_objects(&cited_by(&edges), evidence, parse_evidence)?;
    let snapshot = TransferSnapshot { edges, evidence };
    find_paths(&snapshot, from_ref, to_ref, max_depth, require_validated)
}

/// The refs that log records add under a schema, in the order of the log.
pub fn object_refs_by_schema<'a>(
    records: impl IntoIterator<Item = &'a Map>,
    schema: &'a str,
) -> impl Iterator<Item = &'a str> {
    records
        .into_iter()
        .filter(move |record| {
            record.get("op").and_then(Json::as_str) == Some("add_object")
                && record.get("obj_schema").and_then(Json::as_str) == Some(schema)
        })
        .filter_map(|record| ref_field(record, "obj_ref"))
}
