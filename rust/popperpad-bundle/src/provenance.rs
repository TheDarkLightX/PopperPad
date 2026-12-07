//! Exact projection of a caller-supplied graph snapshot.
//! Graph status is an observation of that snapshot. It confers no replay authority.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub hypothesis_ref: String,
    pub context_ref: Option<String>,
    pub accepted_recipe_refs: BTreeSet<String>,
    pub edges: Vec<Edge>,
    pub evidence: Vec<Evidence>,
    pub recipes: Vec<Recipe>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub r#ref: String,
    pub kind: Side,
    pub from_ref: String,
    pub to_ref: String,
    pub context_ref: Option<String>,
    pub evidence_refs: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub r#ref: String,
    pub recipe_ref: String,
    pub context_ref: Option<String>,
    pub subject_refs: Vec<String>,
    pub status: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub r#ref: String,
    pub verdict_on_pass: Verdict,
}

#[derive(Clone, Copy, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Refutes,
    Supports,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Refute,
    Support,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Edge,
    Evidence,
    Recipe,
    Source,
}

const KINDS: [Kind; 4] = [Kind::Edge, Kind::Evidence, Kind::Recipe, Kind::Source];

#[derive(Serialize, Ord, PartialOrd, Eq, PartialEq)]
struct Derivation<'a> {
    edge_ref: &'a str,
    evidence_ref: &'a str,
    recipe_ref: &'a str,
    source_ref: &'a str,
}

impl<'a> Derivation<'a> {
    fn item(&self, kind: Kind) -> &'a str {
        match kind {
            Kind::Edge => self.edge_ref,
            Kind::Evidence => self.evidence_ref,
            Kind::Recipe => self.recipe_ref,
            Kind::Source => self.source_ref,
        }
    }
}

#[derive(Serialize)]
struct Cut<'a> {
    kind: Kind,
    items: BTreeSet<&'a str>,
    shared: BTreeSet<&'a str>,
}

#[derive(Serialize)]
struct SideProvenance<'a> {
    side: Side,
    derivations: BTreeSet<Derivation<'a>>,
    cuts: Vec<Cut<'a>>,
}

#[derive(Serialize)]
struct Change<'a> {
    side: Side,
    kind: Kind,
    items: BTreeSet<&'a str>,
    to_state: &'static str,
}

#[derive(Serialize)]
pub struct Provenance<'a> {
    state: &'static str,
    supports: SideProvenance<'a>,
    refutes: SideProvenance<'a>,
    changes: Vec<Change<'a>>,
}

pub fn derive_provenance(snapshot: &Snapshot) -> Provenance<'_> {
    let evidence: BTreeMap<_, _> = snapshot
        .evidence
        .iter()
        .map(|item| (&item.r#ref, item))
        .collect();
    let recipes: BTreeMap<_, _> = snapshot
        .recipes
        .iter()
        .map(|item| (&item.r#ref, item.verdict_on_pass))
        .collect();
    let side = |side, expected| {
        let mut derivations = BTreeSet::new();
        for edge in snapshot.edges.iter().filter(|edge| {
            edge.kind == side
                && edge.to_ref == snapshot.hypothesis_ref
                && (snapshot.context_ref.is_none() || edge.context_ref == snapshot.context_ref)
        }) {
            for item in edge
                .evidence_refs
                .iter()
                .filter_map(|reference| evidence.get(reference))
            {
                if item.context_ref == edge.context_ref
                    && item.subject_refs.contains(&snapshot.hypothesis_ref)
                    && item.status.eq_ignore_ascii_case("pass")
                    && snapshot.accepted_recipe_refs.contains(&item.recipe_ref)
                    && recipes.get(&item.recipe_ref) == Some(&expected)
                {
                    derivations.insert(Derivation {
                        edge_ref: &edge.r#ref,
                        evidence_ref: &item.r#ref,
                        recipe_ref: &item.recipe_ref,
                        source_ref: &edge.from_ref,
                    });
                }
            }
        }
        let cuts = KINDS
            .into_iter()
            .map(|kind| {
                let items: BTreeSet<_> = derivations.iter().map(|item| item.item(kind)).collect();
                let shared = if items.len() == 1 {
                    items.clone()
                } else {
                    BTreeSet::new()
                };
                Cut {
                    kind,
                    items,
                    shared,
                }
            })
            .collect();
        SideProvenance {
            side,
            derivations,
            cuts,
        }
    };
    let supports = side(Side::Supports, Verdict::Support);
    let refutes = side(Side::Refutes, Verdict::Refute);
    let state = classify(
        !supports.derivations.is_empty(),
        !refutes.derivations.is_empty(),
    );
    let mut changes = Vec::new();
    for current in [&supports, &refutes] {
        for cut in current.cuts.iter().filter(|cut| !cut.items.is_empty()) {
            let remaining = |other: &SideProvenance<'_>| {
                other.derivations.iter().any(|derivation| {
                    (cut.kind != Kind::Source && current.side != other.side)
                        || !cut.items.contains(derivation.item(cut.kind))
                })
            };
            changes.push(Change {
                side: current.side,
                kind: cut.kind,
                items: cut.items.clone(),
                to_state: classify(remaining(&supports), remaining(&refutes)),
            });
        }
    }
    changes.sort_by_key(|change| (change.items.len(), change.side, change.kind));
    Provenance {
        state,
        supports,
        refutes,
        changes,
    }
}

fn classify(supports: bool, refutes: bool) -> &'static str {
    match (supports, refutes) {
        (true, true) => "disputed",
        (true, false) => "supported",
        (false, true) => "falsified",
        (false, false) => "unknown",
    }
}
