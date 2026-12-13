//! Read-only next-check decisions on a validated pad projection.
//! The caller owns log and CAS validation, recipe parsing and IO.

mod policy;
mod select;

pub use crate::check::Mode;
use crate::check::Verdict;
pub use policy::{Disposition, State};
pub use select::{choose, Prices, Selection, Upgrade, MAX_LIMIT};

use policy::{classify, Group};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

#[derive(Debug, Deserialize, Serialize, Eq, PartialEq, Ord, PartialOrd)]
#[serde(try_from = "String")]
pub struct Ref(String);

impl AsRef<str> for Ref {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Ref {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty() || !super::valid_ref_or_empty(&value) {
            return Err("invalid object reference");
        }
        Ok(Self(value))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    verdict_on_pass: Verdict,
    // Explicit null records a recipe rejected by the execution planner.
    timeout_ms: Option<NonZeroU64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hypothesis {
    context_ref: Option<Ref>,
    check_recipe_refs: Vec<Ref>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    recipe_ref: Ref,
    context_ref: Option<Ref>,
    subject_refs: BTreeSet<Ref>,
    status: String,
    evidence_kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    to_ref: Ref,
    context_ref: Option<Ref>,
    edge_type: String,
    evidence_refs: BTreeSet<Ref>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    schema: String,
    head: String,
    limit: usize,
    budget_ms: Option<u128>,
    challenge: bool,
    context_ref: Option<Ref>,
    contexts: BTreeSet<Ref>,
    hypotheses: BTreeMap<Ref, Hypothesis>,
    recipes: BTreeMap<Ref, Recipe>,
    evidence: BTreeMap<Ref, Evidence>,
    edges: BTreeMap<Ref, Edge>,
    /// Objects whose only publications are quarantined imports.
    quarantined: BTreeSet<Ref>,
}

#[derive(Serialize)]
pub struct Attempt<'a> {
    #[serde(rename = "ref")]
    pub evidence_ref: &'a Ref,
    pub status: &'a str,
}

#[derive(Serialize)]
pub struct Command<'a> {
    pub mode: Mode,
    pub disposition: Disposition,
    pub timeout_ms: Option<u128>,
    pub recipe_refs: Vec<&'a Ref>,
    pub previous: Vec<Attempt<'a>>,
}

impl Command<'_> {
    fn price(&self) -> Option<u128> {
        match self.disposition {
            Disposition::Candidate | Disposition::OverBudget => self.timeout_ms,
            _ => None,
        }
    }
}

#[derive(Serialize)]
pub struct Claim<'a> {
    pub hypothesis_ref: &'a Ref,
    pub context_ref: Option<&'a Ref>,
    pub state: State,
    pub supports: Vec<&'a Ref>,
    pub refutes: Vec<&'a Ref>,
    pub groups: [Command<'a>; 2],
}

#[derive(Serialize)]
pub struct Report<'a> {
    pub schema: &'static str,
    pub head: &'a str,
    pub outside_context: usize,
    pub quarantined_count: usize,
    pub claims: Vec<Claim<'a>>,
    pub selection: Selection,
}

type Scope<'a> = (&'a Ref, Option<&'a Ref>);

#[derive(Default)]
struct Index<'a> {
    edges: BTreeMap<Scope<'a>, Vec<(&'a Ref, &'a Edge)>>,
    checks: BTreeMap<(Scope<'a>, &'a Ref), Vec<(&'a Ref, &'a Evidence)>>,
}

impl Request {
    fn index(&self) -> Index<'_> {
        let mut index = Index::default();
        for (id, edge) in &self.edges {
            if !self.quarantined.contains(id) {
                index
                    .edges
                    .entry((&edge.to_ref, edge.context_ref.as_ref()))
                    .or_default()
                    .push((id, edge));
            }
        }
        for (id, e) in &self.evidence {
            if e.evidence_kind == "check" && !self.quarantined.contains(id) {
                for subject in &e.subject_refs {
                    let key = ((subject, e.context_ref.as_ref()), &e.recipe_ref);
                    index.checks.entry(key).or_default().push((id, e));
                }
            }
        }
        index
    }

    fn claim<'a>(
        &'a self,
        index: &Index<'a>,
        scope: Scope<'a>,
        hyp: &'a Hypothesis,
    ) -> Result<Claim<'a>, &'static str> {
        let (id, context) = scope;
        let mut seen = BTreeSet::new();
        let mut recipes = vec![];
        for r in &hyp.check_recipe_refs {
            if seen.insert(r) {
                recipes.push((r, self.recipes.get(r).ok_or("Missing check recipe.")?));
            }
        }
        let mut supports = vec![];
        let mut refutes = vec![];
        // Same admission rule as core.graph.admitting_evidence, restricted
        // to this exact scope. A null context here is never a wildcard.
        for &(edge_ref, edge) in index.edges.get(&scope).into_iter().flatten() {
            let (verdict, side) = match edge.edge_type.as_str() {
                "supports" => (Verdict::Support, &mut supports),
                "refutes" => (Verdict::Refute, &mut refutes),
                _ => continue,
            };
            for e in &edge.evidence_refs {
                let record = self.evidence.get(e).ok_or("Missing edge evidence.")?;
                if !self.quarantined.contains(e)
                    && !self.quarantined.contains(&record.recipe_ref)
                    && record.subject_refs.contains(id)
                    && record.context_ref.as_ref() == context
                    && record.status.eq_ignore_ascii_case("pass")
                    && seen.contains(&record.recipe_ref)
                    && self.recipes[&record.recipe_ref].verdict_on_pass == verdict
                {
                    side.push(edge_ref);
                    break;
                }
            }
        }

        let group = |mode: Mode| {
            let mut recipe_refs = vec![];
            let mut previous = vec![];
            let mut total = Some(0u128);
            for &(r, recipe) in &recipes {
                if !mode.accepts(recipe.verdict_on_pass) {
                    continue;
                }
                recipe_refs.push(r);
                // Distinct u64 prices in an addressable Vec sum within u128.
                total = match (total, recipe.timeout_ms) {
                    (Some(cost), Some(ms)) if !self.quarantined.contains(r) => {
                        Some(cost + u128::from(ms.get()))
                    }
                    _ => None,
                };
                for &(e, record) in index.checks.get(&(scope, r)).into_iter().flatten() {
                    previous.push(Attempt {
                        evidence_ref: e,
                        status: &record.status,
                    });
                }
            }
            let kind = match (recipe_refs.is_empty(), total) {
                (true, _) => Group::Absent,
                (_, None) => Group::Invalid,
                _ => Group::Valid,
            };
            let fits = total.is_some_and(|t| t <= self.budget_ms.unwrap_or(u128::MAX));
            let (state, disposition) = classify(
                !supports.is_empty(),
                !refutes.is_empty(),
                self.challenge,
                mode,
                kind,
                !previous.is_empty(),
                fits,
            );
            (
                state,
                Command {
                    mode,
                    disposition,
                    timeout_ms: total,
                    recipe_refs,
                    previous,
                },
            )
        };
        let (state, refute) = group(Mode::Refute);
        let (_, prove) = group(Mode::Prove);
        Ok(Claim {
            hypothesis_ref: id,
            context_ref: context,
            state,
            supports,
            refutes,
            groups: [refute, prove],
        })
    }

    /// Compute a proposal from one immutable request. No effects or publication.
    pub fn plan(&self) -> Result<Report<'_>, &'static str> {
        if self.schema != "popperpad/next-request/v1" || !super::valid_ref_or_empty(&self.head) {
            return Err("Invalid next-check request or log head.");
        }
        let known = |c: &Ref| self.contexts.contains(c) && !self.quarantined.contains(c);
        if self.context_ref.as_ref().is_some_and(|c| !known(c)) {
            return Err("Choose a context recorded locally in this pad.");
        }
        let index = self.index();
        let mut outside_context = 0;
        let mut claims = vec![];
        for (id, hyp) in &self.hypotheses {
            if self.quarantined.contains(id) {
                continue;
            }
            let bound = hyp.context_ref.as_ref();
            let requested = self.context_ref.as_ref();
            if bound.is_some_and(|c| !known(c) || requested.is_some_and(|r| r != c)) {
                outside_context += 1;
                continue;
            }
            claims.push(self.claim(&index, (id, requested.or(bound)), hyp)?);
        }
        let rows: Vec<_> = claims
            .iter()
            .map(|c| [c.groups[0].price(), c.groups[1].price()])
            .collect();
        Ok(Report {
            schema: "popperpad/next-report/v1",
            head: &self.head,
            outside_context,
            quarantined_count: self.quarantined.len(),
            claims,
            selection: choose(&rows, self.limit, self.budget_ms)?,
        })
    }
}
