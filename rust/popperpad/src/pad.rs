//! A pad: a folder with a store of objects and a log that says which of them count.

use crate::cas::{parse_json, Store};
use crate::clock;
use crate::doctor::{self, DoctorReport};
use crate::files;
use crate::log::Log;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::commit::{
    plan_commit, plan_prevalidated_commit, CommitBundle, CommitHeader, Payload,
};
use popperpad_core::error::require;
use popperpad_core::experiment_plan::{
    plan_experiments, CandidateCheck, ExperimentPlan, ExperimentRequest,
};
use popperpad_core::graph::objects::{
    compute_provenance, compute_status, find_transfer_paths, object_refs_by_schema,
    transfer_evidence_refs,
};
use popperpad_core::graph::{StatusResult, TransferPath};
use popperpad_core::index::{edge_targets, semantic_adjacency, PadIndex};
use popperpad_core::json::loads_utf8;
use popperpad_core::log::mapping;
use popperpad_core::provenance::ProvenanceResult;
use popperpad_core::pyrepr::to_str;
use popperpad_core::refs::{as_ref, is_ref, ClaimState};
use popperpad_core::result::Reject;
use popperpad_core::schemas::{LOG_SCHEMA_V1, SCHEMA_CHECKPOINT_V1, SCHEMA_HYPOTHESIS_V1};
use popperpad_core::validate::validate_object;
use popperpad_core::{object, BigInt, Error, Json, Map, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Tells the time in UTC, as `2026-01-31T12:00:00Z`.
pub type Clock = Box<dyn Fn() -> String>;

pub struct Pad {
    root: PathBuf,
    pub store: Store,
    pub log: Log,
    now: Clock,
    /// Read from the log by the first question about edges.
    edges: Option<Edges>,
}

/// An object or blob that was added, and the log record that says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub reference: String,
    pub record_hash: String,
}

/// What a commit adds.
#[derive(Debug, Clone)]
pub struct Commit {
    pub objects: Vec<Json>,
    pub blobs: Vec<Payload>,
    pub outbox: Vec<(String, Json)>,
    pub evidence_root: String,
    pub policy_version: String,
    pub core_version: String,
    /// Empty for the current time.
    pub created_at: String,
    /// The head of the log that the objects depend on. The commit fails if the log has moved since.
    pub expected_head: Option<String>,
}

impl Default for Commit {
    fn default() -> Self {
        let header = CommitHeader::new("", "");
        Self {
            objects: Vec::new(),
            blobs: Vec::new(),
            outbox: Vec::new(),
            evidence_root: header.evidence_root,
            policy_version: header.policy_version,
            core_version: header.core_version,
            created_at: header.created_at,
            expected_head: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub commit_root: String,
    pub record_hash: String,
    pub object_refs: Vec<String>,
    pub blob_refs: Vec<String>,
    pub effect_ids: Vec<String>,
}

/// The pending hypotheses, and a plan for them unless there are none.
pub type CheckPlan = (Vec<String>, Option<Result<ExperimentPlan, Reject>>);

impl Pad {
    pub fn open(root: &Path) -> Result<Self> {
        Self::with_clock(root, Box::new(clock::utc_now))
    }

    pub fn with_clock(root: &Path, now: Clock) -> Result<Self> {
        let root = files::resolve(root)?;
        Ok(Self {
            store: Store::new(&root.join("cas"))?,
            log: Log::new(&root.join("log.jsonl"))?,
            root,
            now,
            edges: None,
        })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn now(&self) -> String {
        (self.now)()
    }

    /// Make the pad's folder and an empty log, unless they are there.
    pub fn init(&self) -> Result<()> {
        self.log.init()
    }

    /// Check, plan and publish one commit.
    ///
    /// The bytes are stored before the log record is written, and that record alone makes them count. A crash or a
    /// conflict can leave bytes that no record names, but never a part of a commit.
    pub fn commit(&mut self, commit: Commit) -> Result<Published> {
        commit.objects.iter().try_for_each(validate_object)?;
        let expected_head = commit.expected_head.map_or_else(|| self.log.head(), Ok)?;
        let header = CommitHeader {
            expected_head,
            created_at: self.time_or_now(commit.created_at),
            evidence_root: commit.evidence_root,
            policy_version: commit.policy_version,
            core_version: commit.core_version,
        };
        let planned = plan_commit(&header, &commit.objects, commit.blobs, &commit.outbox);
        self.publish(&planned.map_err(refused)?)
    }

    /// Publish exact bytes of objects, which may be of the first format, after checking them in full. `header` has
    /// the versions, and its head is not used.
    pub fn commit_prevalidated(
        &mut self,
        header: CommitHeader,
        objects: Vec<Payload>,
        blobs: Vec<Payload>,
    ) -> Result<Published> {
        objects.iter().try_for_each(check_prevalidated)?;
        let header = CommitHeader {
            expected_head: self.log.head()?,
            created_at: self.time_or_now(header.created_at),
            ..header
        };
        let planned = plan_prevalidated_commit(&header, objects, blobs);
        self.publish(&planned.map_err(refused)?)
    }

    fn time_or_now(&self, time: String) -> String {
        if time.is_empty() {
            self.now()
        } else {
            time
        }
    }

    fn publish(&mut self, planned: &CommitBundle) -> Result<Published> {
        self.store_payloads(planned)?;
        let record_hash = self.log.append_prepared(planned, planned.expected_head())?;
        if let Some(edges) = &mut self.edges {
            for record in planned.logical_records()? {
                edges.insert(mapping(&record)?);
            }
        }
        let object_refs = planned.objects().iter().map(|item| item.reference());
        let blob_refs = planned.blobs().iter().map(|item| item.reference());
        let effect_ids = planned.outbox().iter().map(|effect| effect.effect_id());
        Ok(Published {
            commit_root: planned.commit_root().to_owned(),
            record_hash,
            object_refs: object_refs.map(str::to_owned).collect(),
            blob_refs: blob_refs.map(str::to_owned).collect(),
            effect_ids: effect_ids.map(str::to_owned).collect(),
        })
    }

    /// They must be durable before the log names them, so the batch ends here.
    fn store_payloads(&mut self, planned: &CommitBundle) -> Result<()> {
        let mut batch = self.store.batch();
        for item in planned.objects() {
            let is_planned = batch.put(item.payload())?.reference == item.reference();
            require(is_planned, "planned object ref differs from staged CAS ref")?;
        }
        for item in planned.blobs() {
            let is_planned = batch.put(item.payload())?.reference == item.reference();
            require(is_planned, "planned blob ref differs from staged CAS ref")?;
        }
        Ok(())
    }

    pub fn put_object(&mut self, value: &Json) -> Result<Added> {
        if has_float(value) {
            return self.put_object_with_floats(value);
        }
        let published = self.commit(Commit {
            objects: vec![value.clone()],
            ..Commit::default()
        })?;
        Ok(added(published.object_refs, published.record_hash))
    }

    /// Commits refuse fractions. The first format of the log has them.
    fn put_object_with_floats(&mut self, value: &Json) -> Result<Added> {
        validate_object(value)?;
        let reference = self.store.put_json(value)?.reference;
        let record = object! {
            "schema" => LOG_SCHEMA_V1,
            "op" => "add_object",
            "created_at" => self.now(),
            "obj_ref" => reference.as_str(),
            "obj_schema" => value.get("schema").map_or_else(|| "None".to_owned(), to_str),
        };
        let record = mapping(&record)?;
        let record_hash = self.log.append(record)?;
        if let Some(edges) = &mut self.edges {
            edges.insert(record);
        }
        Ok(added(vec![reference], record_hash))
    }

    pub fn put_blob(&mut self, data: Vec<u8>, media_type: &str) -> Result<Added> {
        let published = self.commit(Commit {
            blobs: vec![(data, media_type.to_owned())],
            ..Commit::default()
        })?;
        Ok(added(published.blob_refs, published.record_hash))
    }

    pub fn get_object(&self, reference: &str) -> Result<Json> {
        require(is_ref(reference), "invalid ref")?;
        self.store.get_json(reference)
    }

    pub fn get_blob(&self, reference: &str) -> Result<Vec<u8>> {
        require(is_ref(reference), "invalid ref")?;
        self.store.get(reference)
    }

    /// The objects that the log lists under a schema, with their refs, in the order of the log.
    pub fn objects_by_schema(&self, schema: &str) -> Result<Vec<(String, Json)>> {
        let mut found = Vec::new();
        for record in self.log.read()?.records() {
            let record = record?;
            for reference in object_refs_by_schema(record.as_object(), schema) {
                let value = self.get_object(reference)?;
                if value.as_object().is_some() {
                    found.push((reference.to_owned(), value));
                }
            }
        }
        Ok(found)
    }

    pub fn status(&mut self, hyp_ref: &str, context_ref: Option<&str>) -> Result<StatusResult> {
        let read = self.read_claim(hyp_ref, false)?;
        compute_status(
            &read.edges(),
            hyp_ref,
            context_ref,
            &read.objects,
            &read.accepted_recipe_refs,
        )
    }

    /// Every derivation of the hypothesis's status, its cuts, and the removals that change it.
    ///
    /// Several edges can cite one receipt. With `coalesce_receipt_reads` it is read once, and not once for each edge.
    pub fn provenance(
        &mut self,
        hyp_ref: &str,
        context_ref: Option<&str>,
        coalesce_receipt_reads: bool,
    ) -> Result<ProvenanceResult> {
        let read = self.read_claim(hyp_ref, coalesce_receipt_reads)?;
        compute_provenance(
            &read.edges(),
            hyp_ref,
            context_ref,
            &read.objects,
            &read.accepted_recipe_refs,
        )
    }

    /// Plan the next checks for the hypotheses whose status is still unknown. Nothing is run.
    ///
    /// A check is one accepted recipe of one pending hypothesis. Its cost is that in `costs`, or else the recipe's
    /// time limit in whole seconds.
    pub fn plan_checks(
        &mut self,
        hyp_refs: &[&str],
        context_ref: Option<&str>,
        pending_cost: BigInt,
        regret_budget: BigInt,
        costs: &BTreeMap<String, BigInt>,
    ) -> Result<CheckPlan> {
        let (mut pending, mut checks) = (Vec::new(), Vec::new());
        for &hyp_ref in hyp_refs {
            let read = self.read_claim(hyp_ref, false)?;
            let status = compute_status(
                &read.edges(),
                hyp_ref,
                context_ref,
                &read.objects,
                &read.accepted_recipe_refs,
            )?;
            if status.state != ClaimState::Unknown {
                continue;
            }
            pending.push(hyp_ref.to_owned());
            for recipe_ref in &read.accepted_recipe_refs {
                let recipe = self.get_object(recipe_ref)?;
                let Some(recipe) = recipe.as_object() else {
                    continue;
                };
                let verdict = recipe.get("verdict_on_pass");
                let verdict = verdict.map_or_else(|| "support".to_owned(), to_str);
                if verdict == "neutral" {
                    continue;
                }
                let cost = costs.get(recipe_ref).cloned();
                let cost = cost.unwrap_or_else(|| seconds_allowed(recipe));
                checks.push(CandidateCheck::new(hyp_ref, recipe_ref, &verdict, &cost)?);
            }
        }
        if pending.is_empty() {
            return Ok((pending, None));
        }
        let request = ExperimentRequest {
            hypotheses: pending.clone(),
            checks,
            pending_cost,
            regret_budget,
        };
        Ok((pending, Some(plan_experiments(&request))))
    }

    /// What the log and the store say about one hypothesis.
    fn read_claim(&mut self, hyp_ref: &str, coalesce_receipt_reads: bool) -> Result<Claim> {
        let hypothesis = self.get_object(hyp_ref)?;
        let schema = hypothesis.get("schema").and_then(Json::as_str);
        require(
            schema == Some(SCHEMA_HYPOTHESIS_V1),
            "ref is not a hypothesis",
        )?;
        let accepted_recipe_refs = refs_in(hypothesis.get("check_recipe_refs"))?;
        let (edges, store) = self.edges()?;
        let edges = edges.pointing_to(hyp_ref, store)?;
        Ok(Claim {
            accepted_recipe_refs,
            objects: self.cited_objects(&edges, coalesce_receipt_reads),
            edges,
        })
    }

    /// The evidence that edges cite and the recipes of that evidence. What cannot be read is left out, and tried again
    /// for the next edge that cites it, also when a receipt that was read in full is not read again.
    fn cited_objects(&self, edges: &[(String, Json)], coalesce_receipt_reads: bool) -> Map {
        let mut objects = Map::new();
        let mut resolved = BTreeSet::new();
        for (_, edge) in edges {
            let cited = edge.get("evidence_refs").and_then(Json::as_array);
            for evidence_ref in cited.unwrap_or_default().iter().filter_map(as_ref) {
                if resolved.contains(evidence_ref) {
                    continue;
                }
                let Ok(evidence) = self.get_object(evidence_ref) else {
                    continue;
                };
                let recipe_ref = evidence.get("recipe_ref").and_then(as_ref);
                let recipe_ref = recipe_ref.map(str::to_owned);
                objects.insert(evidence_ref.to_owned(), evidence);
                let Some(recipe_ref) = recipe_ref else {
                    continue;
                };
                if !objects.contains_key(&recipe_ref) {
                    let Ok(recipe) = self.get_object(&recipe_ref) else {
                        continue;
                    };
                    objects.insert(recipe_ref, recipe);
                }
                if coalesce_receipt_reads {
                    resolved.insert(evidence_ref);
                }
            }
        }
        objects
    }

    fn edges(&mut self) -> Result<(&mut Edges, &Store)> {
        if self.edges.is_none() {
            let mut edges = Edges::default();
            for record in self.log.read()?.records() {
                edges.insert(mapping(&record?)?);
            }
            self.edges = Some(edges);
        }
        Ok((self.edges.as_mut().expect("just set"), &self.store))
    }

    pub fn transfer_paths(
        &mut self,
        from_ref: &str,
        to_ref: &str,
        max_depth: i64,
        require_validated: bool,
    ) -> Result<Vec<TransferPath>> {
        let (edges, store) = self.edges()?;
        let edges = edges.semantic(store)?;
        let edges = as_maps(&edges);
        let mut evidence = Map::new();
        for reference in transfer_evidence_refs(&edges)? {
            match self.get_object(&reference) {
                Ok(value) => _ = evidence.insert(reference, value),
                Err(error) if error.class == "RecursionError" => return Err(error),
                Err(_) => {}
            }
        }
        find_transfer_paths(
            &edges,
            from_ref,
            to_ref,
            max_depth,
            require_validated,
            &evidence,
        )
    }

    /// Add an object that names the log's head and length.
    pub fn checkpoint(&mut self) -> Result<Added> {
        let tip = self.log.read()?.stats()?;
        self.put_object(&object! {
            "schema" => SCHEMA_CHECKPOINT_V1,
            "created_at" => self.now(),
            "log_head" => tip.head,
            "event_count" => tip.count,
        })
    }

    /// What is wrong with the pad, and how much is in it.
    #[must_use]
    pub fn doctor(&self) -> DoctorReport {
        doctor::check(&self.store, &self.log)
    }
}

fn refused(reject: Reject) -> Error {
    Error::validation(reject.to_string())
}

fn added(references: Vec<String>, record_hash: String) -> Added {
    let reference = references.into_iter().next();
    Added {
        reference: reference.expect("a commit of one value"),
        record_hash,
    }
}

fn has_float(value: &Json) -> bool {
    match value {
        Json::Float(_) => true,
        Json::Array(items) => items.iter().any(has_float),
        Json::Object(map) => map.values().any(has_float),
        _ => false,
    }
}

fn check_prevalidated((payload, schema): &Payload) -> Result<()> {
    require(!schema.is_empty(), "object schema must be non-empty")?;
    let parsed = loads_utf8(payload)?;
    require(
        parsed.as_object().is_some(),
        "prevalidated object must decode to a mapping",
    )?;
    validate_object(&parsed)?;
    require(
        parsed.get("schema").and_then(Json::as_str) == Some(schema),
        "object schema differs from validated payload",
    )?;
    require(
        canonical_json_bytes(&parsed)? == *payload,
        "object payload is not legacy canonical JSON",
    )
}

/// The recipe's time limit in seconds, rounded up.
fn seconds_allowed(recipe: &Map) -> BigInt {
    let milliseconds = recipe.get("timeout_ms").and_then(Json::as_int);
    milliseconds
        .filter(|milliseconds| **milliseconds > BigInt::ZERO)
        .map_or_else(
            || BigInt::from(30),
            |milliseconds| (milliseconds + 999) / 1_000,
        )
}

/// The refs that Python's `for ref in value` visits. A stored hypothesis that no pad has checked can hold any value.
fn refs_in(value: Option<&Json>) -> Result<BTreeSet<String>> {
    let refs = |found: Option<&str>| found.map(str::to_owned);
    match value {
        None | Some(Json::Str(_)) => Ok(BTreeSet::new()),
        Some(Json::Array(items)) => {
            Ok(items.iter().filter_map(|item| refs(as_ref(item))).collect())
        }
        Some(Json::Object(map)) => Ok(map.keys().filter(|key| is_ref(key)).cloned().collect()),
        Some(other) => Err(Error::wrong_type(format!(
            "'{}' object is not iterable",
            other.type_name()
        ))),
    }
}

struct Claim {
    accepted_recipe_refs: BTreeSet<String>,
    edges: Vec<(String, Json)>,
    /// The cited evidence, and its recipes.
    objects: Map,
}

impl Claim {
    fn edges(&self) -> Vec<(&str, &Map)> {
        as_maps(&self.edges)
    }
}

fn as_maps(edges: &[(String, Json)]) -> Vec<(&str, &Map)> {
    edges
        .iter()
        .filter_map(|(reference, edge)| Some((reference.as_str(), edge.as_object()?)))
        .collect()
}

/// The log's index, and what its edges connect.
///
/// The first question after a new edge reads every edge, so that it reports one that is missing or damaged.
#[derive(Default)]
struct Edges {
    index: PadIndex,
    /// Bytes that have been verified, and their JSON.
    known: BTreeMap<String, (Vec<u8>, Json)>,
    /// The edges that point to each ref.
    targets: Option<BTreeMap<String, BTreeSet<String>>>,
    /// The edges that a transfer path may use.
    semantic: Option<BTreeSet<String>>,
}

impl Edges {
    fn insert(&mut self, record: &Map) {
        if self.index.insert(record) {
            self.targets = None;
            self.semantic = None;
        }
    }

    /// An edge's object. Its file is read every time, but the same bytes are not verified twice.
    fn read(&mut self, reference: &str, store: &Store) -> Result<Json> {
        if let Some((data, edge)) = self.known.get(reference) {
            if store.holds(reference, data) {
                return Ok(edge.clone());
            }
        }
        let data = store.get(reference)?;
        let edge = parse_json(&data)?;
        self.known
            .insert(reference.to_owned(), (data, edge.clone()));
        Ok(edge)
    }

    fn read_all(&mut self, refs: BTreeSet<String>, store: &Store) -> Result<Vec<(String, Json)>> {
        refs.into_iter()
            .map(|reference| {
                let edge = self.read(&reference, store)?;
                if !edge.is_null() {
                    mapping(&edge)?;
                }
                Ok((reference, edge))
            })
            .collect()
    }

    fn pointing_to(&mut self, target: &str, store: &Store) -> Result<Vec<(String, Json)>> {
        if self.targets.is_none() {
            let edges = self.read_all(self.index.edge_refs().clone(), store)?;
            let targets = edge_targets(as_maps(&edges)).into_iter();
            let owned = targets.map(|(target, refs)| {
                let refs = refs.into_iter().map(str::to_owned).collect();
                (target.to_owned(), refs)
            });
            self.targets = Some(owned.collect());
        }
        let refs = self.targets.as_ref().and_then(|all| all.get(target));
        self.read_all(refs.cloned().unwrap_or_default(), store)
    }

    fn semantic(&mut self, store: &Store) -> Result<Vec<(String, Json)>> {
        if self.semantic.is_none() {
            let edges = self.read_all(self.index.edge_refs().clone(), store)?;
            let adjacency = semantic_adjacency(as_maps(&edges));
            let refs = adjacency.values().flatten().map(|(edge, _)| *edge);
            self.semantic = Some(refs.map(str::to_owned).collect());
        }
        self.read_all(self.semantic.clone().unwrap_or_default(), store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::READ;
    use std::fs;

    fn put(pad: &mut Pad, value: Json) -> String {
        pad.put_object(&value).expect("a sound object").reference
    }

    /// A pad with a claim, and two edges that cite the one receipt for it.
    fn pad_with_a_shared_receipt(folder: &Path) -> (Pad, String, String) {
        let mut pad = Pad::open(folder).expect("a pad");
        let recipe = put(
            &mut pad,
            object! {"schema" => "popperpad/recipe/v1", "recipe_id" => "yes", "argv" => vec!["true"]},
        );
        let claim = put(
            &mut pad,
            object! {
                "schema" => SCHEMA_HYPOTHESIS_V1,
                "hypothesis_id" => "h",
                "title" => "t",
                "kind" => "other",
                "statement" => object! {"lang" => "en", "body" => "b"},
                "tags" => Vec::<Json>::new(),
                "check_recipe_refs" => vec![&recipe],
            },
        );
        let receipt = put(
            &mut pad,
            object! {
                "schema" => "popperpad/evidence/v1",
                "evidence_kind" => "check",
                "recipe_ref" => &recipe,
                "subject_refs" => vec![&claim],
                "result" => object! {"status" => "pass", "exit_code" => 0},
            },
        );
        for cited in [vec![&receipt], vec![&receipt, &receipt]] {
            let edge = object! {
                "schema" => "popperpad/edge/v1",
                "edge_type" => "supports",
                "from_ref" => &receipt,
                "to_ref" => &claim,
                "evidence_refs" => cited,
            };
            put(&mut pad, edge);
        }
        (pad, claim, receipt)
    }

    #[test]
    fn a_shared_receipt_is_read_once_only_if_asked() {
        let folder = tempfile::tempdir().expect("a folder");
        let (mut pad, claim, receipt) = pad_with_a_shared_receipt(folder.path());
        let mut reads_with = |coalesce| {
            READ.take();
            let found = pad.provenance(&claim, None, coalesce).expect("an answer");
            let reads = READ.take();
            let of_receipt = |path: &&PathBuf| path.ends_with(&receipt["sha256:".len() + 2..]);
            (found, reads.iter().filter(of_receipt).count())
        };
        let (usual, often) = reads_with(false);
        let (coalesced, once) = reads_with(true);
        assert_eq!((often, once), (3, 1));
        assert_eq!(usual, coalesced);
        assert_eq!(usual.state, ClaimState::Supported);
    }

    #[test]
    fn a_receipt_whose_recipe_is_missing_is_tried_again() {
        let folder = tempfile::tempdir().expect("a folder");
        let (mut pad, claim, receipt) = pad_with_a_shared_receipt(folder.path());
        let evidence = pad.get_object(&receipt).expect("the receipt");
        let recipe = evidence.get("recipe_ref").and_then(Json::as_str);
        let digits = &recipe.expect("a ref")["sha256:".len()..];
        let objects = folder.path().join("cas/objects/sha256");
        fs::remove_file(objects.join(&digits[..2]).join(&digits[2..])).expect("the recipe");
        READ.take();
        let found = pad.provenance(&claim, None, true).expect("an answer");
        let reads = READ.take();
        assert_eq!(found.state, ClaimState::Unknown);
        let of_recipe = reads.iter().filter(|path| path.ends_with(&digits[2..]));
        assert_eq!(of_recipe.count(), 3);
    }
}
