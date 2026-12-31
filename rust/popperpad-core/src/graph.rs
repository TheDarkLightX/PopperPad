//! The status of a hypothesis and the paths a claim can transfer along, derived from complete snapshots.
//!
//! [`objects`] reads the snapshots from stored JSON objects.

pub mod objects;

use crate::error::{Error, Result};
use crate::json::Json;
use crate::object;
use crate::refs::{closed_text, ClaimState};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

/// The longest transfer path that can be asked for.
const MAX_PATH_EDGES: usize = 12;
/// The tag of a semantic edge that can be followed both ways.
const EQUIVALENT: &str = "≅";

closed_text!(
    /// The side of a hypothesis that a truth edge is on.
    Side { Supports = "supports", Refutes = "refutes" }
);
closed_text!(
    /// What a recipe says about its hypothesis when it passes.
    PassVerdict { Support = "support", Refute = "refute" }
);

impl PassVerdict {
    pub(crate) fn from_text(text: &str) -> Result<Self> {
        Self::parse(text).ok_or_else(|| Error::value("verdict_on_pass must be support or refute"))
    }
}

pub(crate) fn require_strings(fields: &[(&str, &str)]) -> Result<()> {
    match fields.iter().find(|(_, value)| value.is_empty()) {
        Some((name, _)) => Err(Error::wrong_type(format!(
            "{name} must be a non-empty string"
        ))),
        None => Ok(()),
    }
}

fn require_context(context_ref: Option<&str>) -> Result<()> {
    if context_ref == Some("") {
        return Err(Error::wrong_type(
            "context_ref must be null or a non-empty string",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeRecord {
    reference: String,
    verdict_on_pass: PassVerdict,
}

impl RecipeRecord {
    pub fn new(reference: &str, verdict_on_pass: &str) -> Result<Self> {
        require_strings(&[("ref", reference), ("verdict_on_pass", verdict_on_pass)])?;
        Ok(Self {
            reference: reference.to_owned(),
            verdict_on_pass: PassVerdict::from_text(verdict_on_pass)?,
        })
    }

    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    #[must_use]
    pub const fn verdict_on_pass(&self) -> PassVerdict {
        self.verdict_on_pass
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceRecord {
    reference: String,
    recipe_ref: String,
    context_ref: Option<String>,
    subject_refs: Vec<String>,
    status: String,
}

impl EvidenceRecord {
    pub fn new(
        reference: &str,
        recipe_ref: &str,
        context_ref: Option<&str>,
        subject_refs: Vec<String>,
        status: &str,
    ) -> Result<Self> {
        require_strings(&[
            ("ref", reference),
            ("recipe_ref", recipe_ref),
            ("status", status),
        ])?;
        require_context(context_ref)?;
        Ok(Self {
            reference: reference.to_owned(),
            recipe_ref: recipe_ref.to_owned(),
            context_ref: context_ref.map(str::to_owned),
            subject_refs,
            status: status.to_owned(),
        })
    }

    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    #[must_use]
    pub fn recipe_ref(&self) -> &str {
        &self.recipe_ref
    }

    #[must_use]
    pub fn context_ref(&self) -> Option<&str> {
        self.context_ref.as_deref()
    }

    #[must_use]
    pub fn subject_refs(&self) -> &[String] {
        &self.subject_refs
    }

    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    fn passed(&self) -> bool {
        self.status.eq_ignore_ascii_case("pass")
    }
}

/// The records by ref. The last of several with one ref counts.
fn evidence_by_ref(evidence: &[EvidenceRecord]) -> BTreeMap<&str, &EvidenceRecord> {
    evidence
        .iter()
        .map(|record| (record.reference(), record))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruthEdge {
    reference: String,
    kind: Side,
    from_ref: String,
    to_ref: String,
    context_ref: Option<String>,
    evidence_refs: Vec<String>,
}

impl TruthEdge {
    pub fn new(
        reference: &str,
        kind: Side,
        from_ref: &str,
        to_ref: &str,
        context_ref: Option<&str>,
        evidence_refs: Vec<String>,
    ) -> Result<Self> {
        require_strings(&[
            ("ref", reference),
            ("from_ref", from_ref),
            ("to_ref", to_ref),
        ])?;
        require_context(context_ref)?;
        Ok(Self {
            reference: reference.to_owned(),
            kind,
            from_ref: from_ref.to_owned(),
            to_ref: to_ref.to_owned(),
            context_ref: context_ref.map(str::to_owned),
            evidence_refs,
        })
    }

    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    #[must_use]
    pub const fn kind(&self) -> Side {
        self.kind
    }

    #[must_use]
    pub fn from_ref(&self) -> &str {
        &self.from_ref
    }

    #[must_use]
    pub fn to_ref(&self) -> &str {
        &self.to_ref
    }

    #[must_use]
    pub fn context_ref(&self) -> Option<&str> {
        self.context_ref.as_deref()
    }

    #[must_use]
    pub fn evidence_refs(&self) -> &[String] {
        &self.evidence_refs
    }
}

/// Everything that decides one hypothesis's status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSnapshot {
    hypothesis_ref: String,
    context_ref: Option<String>,
    accepted_recipe_refs: BTreeSet<String>,
    edges: Vec<TruthEdge>,
    evidence: Vec<EvidenceRecord>,
    recipes: Vec<RecipeRecord>,
}

impl StatusSnapshot {
    pub fn new(
        hypothesis_ref: &str,
        context_ref: Option<&str>,
        accepted_recipe_refs: BTreeSet<String>,
        edges: Vec<TruthEdge>,
        evidence: Vec<EvidenceRecord>,
        recipes: Vec<RecipeRecord>,
    ) -> Result<Self> {
        require_strings(&[("hypothesis_ref", hypothesis_ref)])?;
        require_context(context_ref)?;
        Ok(Self {
            hypothesis_ref: hypothesis_ref.to_owned(),
            context_ref: context_ref.map(str::to_owned),
            accepted_recipe_refs,
            edges,
            evidence,
            recipes,
        })
    }

    #[must_use]
    pub fn hypothesis_ref(&self) -> &str {
        &self.hypothesis_ref
    }

    #[must_use]
    pub fn context_ref(&self) -> Option<&str> {
        self.context_ref.as_deref()
    }

    #[must_use]
    pub const fn accepted_recipe_refs(&self) -> &BTreeSet<String> {
        &self.accepted_recipe_refs
    }

    #[must_use]
    pub fn edges(&self) -> &[TruthEdge] {
        &self.edges
    }

    #[must_use]
    pub fn evidence(&self) -> &[EvidenceRecord] {
        &self.evidence
    }

    #[must_use]
    pub fn recipes(&self) -> &[RecipeRecord] {
        &self.recipes
    }

    /// The edges that count toward the hypothesis's status, by ref, each with every evidence record that makes it
    /// count. Each record is a separate reason, which is what [`crate::provenance`] counts.
    pub(crate) fn admitted_edges(&self) -> Vec<(&TruthEdge, Vec<&EvidenceRecord>)> {
        let evidence = evidence_by_ref(&self.evidence);
        let recipes: BTreeMap<_, _> = self
            .recipes
            .iter()
            .map(|recipe| (recipe.reference(), recipe.verdict_on_pass))
            .collect();
        let mut admitted: Vec<_> = self
            .edges
            .iter()
            .filter(|edge| self.concerns(edge))
            .map(|edge| (edge, self.admitting_evidence(edge, &evidence, &recipes)))
            .filter(|(_, reasons)| !reasons.is_empty())
            .collect();
        admitted.sort_by_key(|(edge, _)| edge.reference());
        admitted
    }

    fn concerns(&self, edge: &TruthEdge) -> bool {
        edge.to_ref == self.hypothesis_ref
            && (self.context_ref.is_none() || edge.context_ref == self.context_ref)
    }

    fn admitting_evidence<'a>(
        &self,
        edge: &TruthEdge,
        evidence: &BTreeMap<&str, &'a EvidenceRecord>,
        recipes: &BTreeMap<&str, PassVerdict>,
    ) -> Vec<&'a EvidenceRecord> {
        let expected = match edge.kind {
            Side::Supports => PassVerdict::Support,
            Side::Refutes => PassVerdict::Refute,
        };
        let cited: BTreeSet<&str> = edge.evidence_refs.iter().map(String::as_str).collect();
        cited
            .into_iter()
            .filter_map(|reference| evidence.get(reference).copied())
            .filter(|record| {
                record.subject_refs.contains(&self.hypothesis_ref)
                    && record.context_ref == edge.context_ref
                    && record.passed()
                    && self.accepted_recipe_refs.contains(&record.recipe_ref)
                    && recipes.get(record.recipe_ref()) == Some(&expected)
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusResult {
    pub state: ClaimState,
    pub supports: Vec<String>,
    pub refutes: Vec<String>,
}

/// The status that one complete snapshot gives its hypothesis.
#[must_use]
pub fn derive_status(snapshot: &StatusSnapshot) -> StatusResult {
    let (mut supports, mut refutes) = (Vec::new(), Vec::new());
    for (edge, _) in snapshot.admitted_edges() {
        let side = match edge.kind {
            Side::Supports => &mut supports,
            Side::Refutes => &mut refutes,
        };
        side.push(edge.reference.clone());
    }
    StatusResult {
        state: classify_state(!supports.is_empty(), !refutes.is_empty()),
        supports,
        refutes,
    }
}

/// The derived state from whether any support and any refutation counts.
#[must_use]
pub const fn classify_state(has_supports: bool, has_refutes: bool) -> ClaimState {
    match (has_supports, has_refutes) {
        (true, true) => ClaimState::Disputed,
        (false, true) => ClaimState::Falsified,
        (true, false) => ClaimState::Supported,
        (false, false) => ClaimState::Unknown,
    }
}

/// A check that has to pass before a claim may cross a semantic edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obligation {
    obligation_id: String,
    recipe_ref: String,
}

impl Obligation {
    pub fn new(obligation_id: &str, recipe_ref: &str) -> Result<Self> {
        require_strings(&[("obligation_id", obligation_id), ("recipe_ref", recipe_ref)])?;
        Ok(Self {
            obligation_id: obligation_id.to_owned(),
            recipe_ref: recipe_ref.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticEdge {
    reference: String,
    from_ref: String,
    to_ref: String,
    tag: String,
    obligations: Vec<Obligation>,
    evidence_refs: Vec<String>,
}

impl SemanticEdge {
    pub fn new(
        reference: &str,
        from_ref: &str,
        to_ref: &str,
        tag: &str,
        obligations: Vec<Obligation>,
        evidence_refs: Vec<String>,
    ) -> Result<Self> {
        require_strings(&[
            ("ref", reference),
            ("from_ref", from_ref),
            ("to_ref", to_ref),
            ("tag", tag),
        ])?;
        Ok(Self {
            reference: reference.to_owned(),
            from_ref: from_ref.to_owned(),
            to_ref: to_ref.to_owned(),
            tag: tag.to_owned(),
            obligations,
            evidence_refs,
        })
    }

    #[must_use]
    pub fn evidence_refs(&self) -> &[String] {
        &self.evidence_refs
    }

    /// The directions this edge can be followed in, as (from, to).
    fn ways(&self) -> impl Iterator<Item = (&str, &str)> {
        let back = (self.tag == EQUIVALENT).then_some((&*self.to_ref, &*self.from_ref));
        std::iter::once((&*self.from_ref, &*self.to_ref)).chain(back)
    }

    fn open_obligations(&self, evidence: &BTreeMap<&str, &EvidenceRecord>) -> Vec<OpenObligation> {
        let is_met = |obligation: &Obligation| {
            self.evidence_refs
                .iter()
                .filter_map(|reference| evidence.get(reference.as_str()))
                .any(|record| record.recipe_ref == obligation.recipe_ref && record.passed())
        };
        self.obligations
            .iter()
            .filter(|obligation| !is_met(obligation))
            .map(|obligation| OpenObligation {
                edge_ref: self.reference.clone(),
                obligation_id: obligation.obligation_id.clone(),
                recipe_ref: obligation.recipe_ref.clone(),
            })
            .collect()
    }
}

/// The semantic edges, and the evidence they cite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferSnapshot {
    pub edges: Vec<SemanticEdge>,
    pub evidence: Vec<EvidenceRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenObligation {
    pub edge_ref: String,
    pub obligation_id: String,
    pub recipe_ref: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferPath {
    pub edge_refs: Vec<String>,
    pub obligations_open: Vec<OpenObligation>,
}

impl From<TransferPath> for Json {
    fn from(path: TransferPath) -> Self {
        let open: Vec<Json> = path
            .obligations_open
            .into_iter()
            .map(|open| {
                object! {
                    "edge_ref" => open.edge_ref,
                    "obligation_id" => open.obligation_id,
                    "recipe_ref" => open.recipe_ref,
                }
            })
            .collect();
        object! {"path" => path.edge_refs, "obligations_open" => open}
    }
}

/// Every path of at most `max_depth` edges that visits no ref twice, in the order of the edge refs.
///
/// A partial path is dropped once even the shortest way on to the target is too long.
pub fn find_transfer_paths(
    snapshot: &TransferSnapshot,
    from_ref: &str,
    to_ref: &str,
    max_depth: i64,
    require_validated: bool,
) -> Result<Vec<TransferPath>> {
    let max_depth = path_limit(max_depth).ok_or_else(|| Error::value("max_depth out of bounds"))?;
    let evidence = evidence_by_ref(&snapshot.evidence);
    let mut open_obligations = BTreeMap::new();
    let mut outgoing: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    let mut incoming: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in &snapshot.edges {
        // The last of several edges with one ref decides what is open.
        open_obligations.insert(&*edge.reference, edge.open_obligations(&evidence));
        for (near, far) in edge.ways() {
            outgoing
                .entry(near)
                .or_default()
                .push((&edge.reference, far));
            incoming.entry(far).or_default().push(near);
        }
    }

    let steps_left = steps_to_target(&incoming, to_ref, max_depth);
    let mut found: Vec<Vec<&str>> = Vec::new();
    let mut partial: Vec<(&str, Vec<&str>, Vec<&str>)> = vec![(from_ref, vec![], vec![from_ref])];
    while let Some((node, path, visited)) = partial.pop() {
        if node == to_ref {
            found.push(path);
            continue;
        }
        for &(edge, next) in outgoing.get(node).into_iter().flatten() {
            let rest = steps_left.get(next).copied().unwrap_or(max_depth);
            if visited.contains(&next)
                || path.len() + rest >= max_depth
                || (require_validated && !open_obligations[edge].is_empty())
            {
                continue;
            }
            partial.push((next, extended(&path, edge), extended(&visited, next)));
        }
    }

    found.sort_unstable();
    Ok(found
        .into_iter()
        .map(|path| TransferPath {
            obligations_open: path
                .iter()
                .flat_map(|edge| open_obligations[edge].iter().cloned())
                .collect(),
            edge_refs: path.into_iter().map(str::to_owned).collect(),
        })
        .collect())
}

fn extended<'a>(refs: &[&'a str], next: &'a str) -> Vec<&'a str> {
    refs.iter().copied().chain([next]).collect()
}

fn path_limit(max_depth: i64) -> Option<usize> {
    usize::try_from(max_depth)
        .ok()
        .filter(|depth| (1..=MAX_PATH_EDGES).contains(depth))
}

/// Fewest edges from each node to the target. Nodes `max_depth` or more away are left out.
fn steps_to_target<'a>(
    incoming: &BTreeMap<&'a str, Vec<&'a str>>,
    to_ref: &'a str,
    max_depth: usize,
) -> BTreeMap<&'a str, usize> {
    let mut steps_left = BTreeMap::from([(to_ref, 0)]);
    let mut frontier = vec![to_ref];
    for steps in 1..max_depth {
        let mut farther = Vec::new();
        for node in frontier {
            for &previous in incoming.get(node).into_iter().flatten() {
                if let Entry::Vacant(unseen) = steps_left.entry(previous) {
                    unseen.insert(steps);
                    farther.push(previous);
                }
            }
        }
        frontier = farther;
    }
    steps_left
}
