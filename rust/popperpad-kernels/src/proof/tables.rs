//! A small search that needs no artificial intelligence: truth tables, written out as a proof.
//!
//! It proves every goal that follows from what is given by the meaning of "not", "and", "or", "if" and "exactly if"
//! alone. Every other formula, such as `x = y` or `A. x ph`, counts as something that is either true or false and is
//! not looked into. So it settles small puzzles of plain logic, and it cannot do anything about sets, numbers, "for
//! all" or "there is", unless what is given already says enough.
//!
//! The proof goes through the cases one at a time. In a case where the values known so far make the goal true, or
//! something given false, the case is done. Otherwise it splits on one more formula.

use super::game::{Formulas, Goal};
use super::grammar::Tree;
use super::theory::{Label, Symbol, Theory};
use super::weave::Weave;
use popperpad_commons::value::bad;
use popperpad_core::Result;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Cases for one goal, and steps of its proof before the same ones are put together. A goal beyond this is given up.
const MOST_CASES: usize = 4_096;
const MOST_NODES: usize = 300_000;

/// Theorems that say what a connective means in terms of simpler ones: `( ( ph \/ ps ) <-> ( -. ph -> ps ) )`.
const MEANINGS: [&str; 8] = [
    "df-an", "dfbi2", "df-or", "df-3an", "df-3or", "df-nan", "df-xor", "df-fal",
];

/// A connective in other words.
struct Meaning {
    /// The variables of the theorem, in the order of the connective's parts.
    variables: Vec<Label>,
    words: Arc<Tree>,
    by: Label,
}

/// The theorems the proofs are made of, each with its variables ph, ps and ch in this order.
#[derive(Clone, Copy)]
struct Rules {
    imp: Label,
    not: Label,
    and: Label,
    /// The formula that is always true, and the theorem that says so.
    yes: Option<(Label, Label)>,
    /// `( ph -> ph )`
    id: Label,
    /// `( ( ph /\ ps ) -> ps )`
    simpr: Label,
    /// From `( ph -> ps )`, `( ( ph /\ ch ) -> ps )`.
    adantr: Label,
    /// From `( ph -> ps )` and `( -. ph -> ps )`, `ps`.
    split_first: Label,
    /// From `( ( ph /\ ps ) -> ch )` and `( ( ph /\ -. ps ) -> ch )`, `( ph -> ch )`.
    split: Label,
    /// From `( ph -> ps )`, `( ph -> ( ch -> ps ) )`.
    then: Label,
    /// From `( ph -> -. ps )`, `( ph -> ( ps -> ch ) )`.
    unless: Label,
    /// From `( ph -> ps )` and `( ph -> -. ch )`, `( ph -> -. ( ps -> ch ) )`.
    fails: Label,
    /// From `( ph -> ps )`, `( ph -> -. -. ps )`.
    twice: Label,
    /// From `( ph -> ps )` and `( ch <-> ps )`, `( ph -> ch )`, and the same with both denied.
    same: Label,
    same_not: Label,
    /// From `ph`, `( ps -> ph )`.
    always: Label,
    /// From `( ph -> ps )` and `( ph -> -. ps )`, `( ph -> ch )`.
    absurd: Label,
}

pub struct Tables<'a, 'b> {
    theory: &'a Theory<'b>,
    formulas: &'a Formulas,
    rules: Rules,
    meanings: BTreeMap<Label, Meaning>,
}

impl<'a, 'b> Tables<'a, 'b> {
    /// Nothing if the visible part of the library lacks the theorems that are needed.
    pub fn new(theory: &'a Theory<'b>, formulas: &'a Formulas) -> Option<Self> {
        let find = |name: &str| theory.label(name);
        let rules = Rules {
            imp: find("wi")?,
            not: find("wn")?,
            and: find("wa")?,
            yes: find("wtru").zip(find("tru")),
            id: find("id")?,
            simpr: find("simpr")?,
            adantr: find("adantr")?,
            split_first: find("pm2.61i")?,
            split: find("pm2.61dan")?,
            then: find("a1d")?,
            unless: find("pm2.21d")?,
            fails: find("jcnd")?,
            twice: find("notnotd")?,
            same: find("sylibr")?,
            same_not: find("sylnibr")?,
            always: find("a1i")?,
            absurd: find("pm2.21dd")?,
        };
        let meanings = MEANINGS
            .iter()
            .filter_map(|name| meaning(theory, formulas, name))
            .collect();
        Some(Self {
            theory,
            formulas,
            rules,
            meanings,
        })
    }

    /// A proof in the form of answers. `facts` are rules without anything given that may be used as they stand.
    pub fn prove(&self, goal: &Goal, facts: &[Label]) -> Result<String> {
        let read = |symbols: &[Symbol]| self.formulas.parse(self.theory, symbols);
        let show = read(&goal.statement.show)?;
        let mut work = Work {
            tables: self,
            weave: Weave::default(),
            trees: BTreeMap::new(),
            known: Vec::new(),
            atoms: Vec::new(),
            cases: 0,
        };
        work.atoms_of(&show);
        for (at, given) in (0_u32..).zip(&goal.statement.given) {
            let node = work.weave.given(at);
            work.known.push((read(given)?, node));
        }
        for fact in facts {
            let Some(statement) = self.theory.statement(*fact) else {
                continue;
            };
            let parts = statement.variables.iter();
            let parts = parts.map(|v| work.weave.using(*v, Vec::new())).collect();
            let node = work.weave.using(*fact, parts);
            work.known.push((read(&statement.show)?, node));
        }
        for i in 0..work.known.len() {
            let tree = Arc::clone(&work.known[i].0);
            work.atoms_of(&tree);
        }
        let root = work.first(&show)?;
        Ok(work.weave.write(self.theory, &goal.statement, root))
    }
}

/// Read a theorem of the form `( connective <-> other words )`.
fn meaning(theory: &Theory, formulas: &Formulas, name: &str) -> Option<(Label, Meaning)> {
    let by = theory.label(name)?;
    let same = theory.label("wb")?;
    let tree = formulas.parse(theory, &theory.statement(by)?.show).ok()?;
    let [left, words] = &tree.parts[..] else {
        return None;
    };
    let simple = tree.label == same && left.parts.iter().all(|part| part.parts.is_empty());
    simple.then(|| {
        let meaning = Meaning {
            variables: left.parts.iter().map(|part| part.label).collect(),
            words: Arc::clone(words),
            by,
        };
        (left.label, meaning)
    })
}

/// Put trees in the place of variables.
fn fill(tree: &Arc<Tree>, values: &[(Label, Arc<Tree>)]) -> Arc<Tree> {
    if tree.parts.is_empty() {
        let value = values.iter().find(|(variable, _)| *variable == tree.label);
        return Arc::clone(value.map_or(tree, |(_, value)| value));
    }
    Arc::new(Tree {
        label: tree.label,
        parts: tree.parts.iter().map(|part| fill(part, values)).collect(),
    })
}

type Values = BTreeMap<Arc<Tree>, bool>;

/// What is assumed in a case.
struct Case {
    /// All of it as one formula.
    all: Arc<Tree>,
    values: Values,
    /// For every formula with a value, the proof that the assumption gives it.
    proofs: BTreeMap<Arc<Tree>, u32>,
}

struct Work<'a, 'b, 'c> {
    tables: &'c Tables<'a, 'b>,
    weave: Weave,
    trees: BTreeMap<Arc<Tree>, u32>,
    /// What is given, with its proof.
    known: Vec<(Arc<Tree>, u32)>,
    /// Formulas that are not looked into, in the order they are met.
    atoms: Vec<Arc<Tree>>,
    cases: usize,
}

impl Work<'_, '_, '_> {
    fn atoms_of(&mut self, tree: &Arc<Tree>) {
        let rules = self.tables.rules;
        let open = [rules.imp, rules.not].contains(&tree.label)
            || self.tables.meanings.contains_key(&tree.label);
        if open {
            for part in &tree.parts {
                self.atoms_of(part);
            }
        } else if !self.is_yes(tree) && !self.atoms.contains(tree) {
            self.atoms.push(Arc::clone(tree));
        }
    }

    fn is_yes(&self, tree: &Tree) -> bool {
        let yes = self.tables.rules.yes;
        yes.is_some_and(|(yes, _)| yes == tree.label)
    }

    /// The same formula in simpler words, and the theorem that says so.
    fn simpler(&self, tree: &Arc<Tree>) -> Option<(Arc<Tree>, Label)> {
        let meaning = self.tables.meanings.get(&tree.label)?;
        let variables = meaning.variables.iter().copied();
        let values: Vec<(Label, Arc<Tree>)> = variables.zip(tree.parts.iter().cloned()).collect();
        Some((fill(&meaning.words, &values), meaning.by))
    }

    /// Whether a formula is true, as far as the values say.
    fn value(&self, tree: &Arc<Tree>, values: &Values) -> Option<bool> {
        let rules = self.tables.rules;
        if let Some(value) = values.get(tree) {
            return Some(*value);
        }
        if tree.label == rules.not {
            return self.value(&tree.parts[0], values).map(|value| !value);
        }
        if tree.label == rules.imp {
            let first = self.value(&tree.parts[0], values);
            let second = self.value(&tree.parts[1], values);
            return match (first, second) {
                (Some(false), _) | (_, Some(true)) => Some(true),
                (Some(true), Some(false)) => Some(false),
                _ => None,
            };
        }
        if self.is_yes(tree) {
            return Some(true);
        }
        let (words, _) = self.simpler(tree)?;
        self.value(&words, values)
    }

    /// The proof that a formula is well formed.
    fn tree(&mut self, tree: &Arc<Tree>) -> u32 {
        if let Some(node) = self.trees.get(tree) {
            return *node;
        }
        let parts = tree.parts.iter().map(|part| self.tree(part)).collect();
        let node = self.weave.using(tree.label, parts);
        self.trees.insert(Arc::clone(tree), node);
        node
    }

    fn rule(&mut self, rule: Label, values: &[&Arc<Tree>], proofs: &[u32]) -> u32 {
        let mut parts: Vec<u32> = values.iter().map(|tree| self.tree(tree)).collect();
        parts.extend(proofs);
        self.weave.using(rule, parts)
    }

    /// The formula, or its denial.
    fn stated(&self, tree: &Arc<Tree>, value: bool) -> Arc<Tree> {
        if value {
            return Arc::clone(tree);
        }
        Arc::new(Tree {
            label: self.tables.rules.not,
            parts: vec![Arc::clone(tree)],
        })
    }

    /// Split on the first formula, then on others as far as needed.
    fn first(&mut self, show: &Arc<Tree>) -> Result<u32> {
        let rules = self.tables.rules;
        let Some(atom) = self.atoms.first().cloned() else {
            return bad("there is nothing to split on");
        };
        let mut both = [0; 2];
        for (proof, value) in both.iter_mut().zip([true, false]) {
            let all = self.stated(&atom, value);
            let id = self.rule(rules.id, &[&all], &[]);
            let case = Case {
                values: BTreeMap::from([(Arc::clone(&atom), value)]),
                proofs: BTreeMap::from([(Arc::clone(&atom), id)]),
                all,
            };
            *proof = self.case(show, &case)?;
        }
        Ok(self.rule(rules.split_first, &[&atom, show], &both))
    }

    /// A proof that the assumptions of this case give the goal.
    fn case(&mut self, show: &Arc<Tree>, case: &Case) -> Result<u32> {
        self.cases += 1;
        if self.cases > MOST_CASES || self.weave.len() > MOST_NODES {
            return bad("this has too many cases for truth tables");
        }
        let rules = self.tables.rules;
        if self.value(show, &case.values) == Some(true) {
            return Ok(self.holds(show, true, case));
        }
        for i in 0..self.known.len() {
            let (known, node) = self.known[i].clone();
            if self.value(&known, &case.values) == Some(false) {
                let yes = self.rule(rules.always, &[&known, &case.all], &[node]);
                let no = self.holds(&known, false, case);
                return Ok(self.rule(rules.absurd, &[&case.all, &known, show], &[yes, no]));
            }
        }
        let open = |atom: &&Arc<Tree>| !case.values.contains_key(*atom);
        let Some(atom) = self.atoms.iter().find(open).cloned() else {
            return bad("truth tables do not decide this: there is a case in which it fails");
        };
        let mut both = [0; 2];
        for (proof, value) in both.iter_mut().zip([true, false]) {
            let next = self.narrower(case, &atom, value);
            *proof = self.case(show, &next)?;
        }
        Ok(self.rule(rules.split, &[&case.all, &atom, show], &both))
    }

    fn narrower(&mut self, case: &Case, atom: &Arc<Tree>, value: bool) -> Case {
        let rules = self.tables.rules;
        let more = self.stated(atom, value);
        let mut proofs = BTreeMap::new();
        for (tree, proof) in &case.proofs {
            let stated = self.stated(tree, case.values[tree]);
            let proof = self.rule(rules.adantr, &[&case.all, &stated, &more], &[*proof]);
            proofs.insert(Arc::clone(tree), proof);
        }
        let last = self.rule(rules.simpr, &[&case.all, &more], &[]);
        proofs.insert(Arc::clone(atom), last);
        let mut values = case.values.clone();
        values.insert(Arc::clone(atom), value);
        let all = Arc::new(Tree {
            label: rules.and,
            parts: vec![Arc::clone(&case.all), more],
        });
        Case {
            all,
            values,
            proofs,
        }
    }

    /// A proof that the case gives a formula, or that it gives the opposite. The caller knows that it does.
    fn holds(&mut self, tree: &Arc<Tree>, value: bool, case: &Case) -> u32 {
        if let Some(proof) = case.proofs.get(tree) {
            return *proof;
        }
        let rules = self.tables.rules;
        let all = &case.all;
        if tree.label == rules.not {
            let inner = self.holds(&tree.parts[0], !value, case);
            return if value {
                inner
            } else {
                self.rule(rules.twice, &[all, &tree.parts[0]], &[inner])
            };
        }
        if tree.label == rules.imp {
            let (first, second) = (&tree.parts[0], &tree.parts[1]);
            if !value {
                let both = [
                    self.holds(first, true, case),
                    self.holds(second, false, case),
                ];
                return self.rule(rules.fails, &[all, first, second], &both);
            }
            if self.value(second, &case.values) == Some(true) {
                let proof = self.holds(second, true, case);
                return self.rule(rules.then, &[all, second, first], &[proof]);
            }
            let proof = self.holds(first, false, case);
            return self.rule(rules.unless, &[all, first, second], &[proof]);
        }
        let Some((words, by)) = self.simpler(tree) else {
            // Only the formula that is always true is left.
            let proof = rules
                .yes
                .map_or(0, |(_, tru)| self.weave.using(tru, vec![]));
            return self.rule(rules.always, &[tree, all], &[proof]);
        };
        let proof = self.holds(&words, value, case);
        // The variables of these theorems stand in the order of the connective's parts.
        let parts: Vec<&Arc<Tree>> = tree.parts.iter().collect();
        let same = self.rule(by, &parts, &[]);
        let rule = if value { rules.same } else { rules.same_not };
        self.rule(rule, &[all, &words, tree], &[proof, same])
    }
}
