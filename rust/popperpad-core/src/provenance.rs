//! Every reason a hypothesis has its status, and the smallest removals that would change it.
//!
//! A *derivation* is a support or refute edge together with one evidence record that admits it. Each uses exactly one
//! edge, one evidence record, one recipe and one source (the edge's `from_ref`). So removing every distinct item of one
//! kind from a side removes all of that side's derivations, and nothing smaller does. That count is the side's *cut*
//! for the kind; a cut of one is a single point of failure.

use crate::graph::{classify_state, Side, StatusSnapshot};
use crate::refs::{closed_text, ClaimState};
use std::collections::BTreeSet;

closed_text!(
    /// What a derivation is made of.
    ItemKind { Edge = "edge", Evidence = "evidence", Recipe = "recipe", Source = "source" }
);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Derivation {
    pub edge_ref: String,
    pub evidence_ref: String,
    pub recipe_ref: String,
    pub source_ref: String,
}

impl Derivation {
    #[must_use]
    pub fn item(&self, kind: ItemKind) -> &str {
        match kind {
            ItemKind::Edge => &self.edge_ref,
            ItemKind::Evidence => &self.evidence_ref,
            ItemKind::Recipe => &self.recipe_ref,
            ItemKind::Source => &self.source_ref,
        }
    }
}

/// Every distinct item of one kind on one side. Removing them removes the side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cut {
    pub kind: ItemKind,
    pub items: Vec<String>,
}

impl Cut {
    fn of(kind: ItemKind, derivations: &BTreeSet<Derivation>) -> Self {
        let items: BTreeSet<&str> = derivations.iter().map(|one| one.item(kind)).collect();
        Self {
            kind,
            items: items.into_iter().map(str::to_owned).collect(),
        }
    }

    #[must_use]
    pub fn size(&self) -> usize {
        self.items.len()
    }

    /// The items that every derivation of the side uses.
    #[must_use]
    pub fn shared(&self) -> &[String] {
        match self.items.len() {
            1 => &self.items,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideProvenance {
    side: Side,
    derivations: Vec<Derivation>,
    cuts: Vec<Cut>,
}

impl SideProvenance {
    fn new(side: Side, derivations: BTreeSet<Derivation>) -> Self {
        let cuts = ItemKind::ALL.iter();
        Self {
            side,
            cuts: cuts.map(|kind| Cut::of(*kind, &derivations)).collect(),
            derivations: derivations.into_iter().collect(),
        }
    }

    #[must_use]
    pub const fn side(&self) -> Side {
        self.side
    }

    #[must_use]
    pub fn derivations(&self) -> &[Derivation] {
        &self.derivations
    }

    /// One cut per kind, in the order of [`ItemKind::ALL`].
    #[must_use]
    pub fn cuts(&self) -> &[Cut] {
        &self.cuts
    }

    #[must_use]
    pub fn cut(&self, kind: ItemKind) -> &Cut {
        &self.cuts[kind as usize]
    }

    pub fn single_points_of_failure(&self) -> impl Iterator<Item = &Cut> {
        self.cuts.iter().filter(|cut| cut.size() == 1)
    }
}

/// Removing `items` from the derivations of `side` changes the state to `to_state`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateChange {
    pub side: Side,
    pub kind: ItemKind,
    pub items: Vec<String>,
    pub to_state: ClaimState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvenanceResult {
    pub state: ClaimState,
    pub supports: SideProvenance,
    pub refutes: SideProvenance,
    /// Smallest removals first.
    pub changes: Vec<StateChange>,
}

impl ProvenanceResult {
    #[must_use]
    pub fn smallest_change(&self) -> Option<usize> {
        self.changes.first().map(|change| change.items.len())
    }
}

/// Every derivation of the hypothesis's status, its cuts, and the removals that change it.
#[must_use]
pub fn derive_provenance(snapshot: &StatusSnapshot) -> ProvenanceResult {
    let (mut supports, mut refutes) = (BTreeSet::new(), BTreeSet::new());
    for (edge, admitting) in snapshot.admitted_edges() {
        let side = match edge.kind() {
            Side::Supports => &mut supports,
            Side::Refutes => &mut refutes,
        };
        side.extend(admitting.into_iter().map(|evidence| Derivation {
            edge_ref: edge.reference().to_owned(),
            evidence_ref: evidence.reference().to_owned(),
            recipe_ref: evidence.recipe_ref().to_owned(),
            source_ref: edge.from_ref().to_owned(),
        }));
    }
    let supports = SideProvenance::new(Side::Supports, supports);
    let refutes = SideProvenance::new(Side::Refutes, refutes);
    ProvenanceResult {
        state: classify_state(
            !supports.derivations.is_empty(),
            !refutes.derivations.is_empty(),
        ),
        changes: changes(&supports, &refutes),
        supports,
        refutes,
    }
}

fn changes(supports: &SideProvenance, refutes: &SideProvenance) -> Vec<StateChange> {
    let mut changes: Vec<StateChange> = [supports, refutes]
        .into_iter()
        .filter(|side| !side.derivations.is_empty())
        .flat_map(|side| side.cuts.iter().map(move |cut| (side.side, cut)))
        .map(|(side, cut)| StateChange {
            side,
            kind: cut.kind,
            items: cut.items.clone(),
            to_state: classify_state(outlasts(supports, side, cut), outlasts(refutes, side, cut)),
        })
        .collect();
    changes.sort_by_key(|change| (change.items.len(), change.side.as_str(), change.kind));
    changes
}

/// Whether any derivation of `one` is left when the cut of `side` is removed.
fn outlasts(one: &SideProvenance, side: Side, cut: &Cut) -> bool {
    // A source may stand on both sides, and removing it removes its derivations there too.
    if cut.kind == ItemKind::Source {
        one.cut(ItemKind::Source)
            .items
            .iter()
            .any(|source| !cut.items.contains(source))
    } else {
        one.side != side && !one.derivations.is_empty()
    }
}
