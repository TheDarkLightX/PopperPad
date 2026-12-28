//! A proof as a net of steps in which nothing is done twice, and writing it down in the short form.

use super::checker::Step;
use super::theory::{Label, Statement, Theory};
use popperpad_commons::value::bad;
use popperpad_core::Result;
use std::collections::BTreeMap;

/// A step with the steps that give it what it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Use(Label),
    Given(u32),
}

type Node = (Kind, Vec<u32>);

#[derive(Debug, Default)]
pub struct Weave {
    nodes: Vec<Node>,
    known: BTreeMap<Node, u32>,
}

impl Weave {
    fn node(&mut self, node: Node) -> u32 {
        if let Some(number) = self.known.get(&node) {
            return *number;
        }
        let number = self.nodes.len() as u32;
        self.nodes.push(node.clone());
        self.known.insert(node, number);
        number
    }

    pub fn using(&mut self, label: Label, parts: Vec<u32>) -> u32 {
        self.node((Kind::Use(label), parts))
    }

    pub fn given(&mut self, at: u32) -> u32 {
        self.node((Kind::Given(at), Vec::new()))
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// The steps of a proof that leaves one thing on the stack. Whether it proves anything is for the checker.
    pub fn read(&mut self, theory: &Theory, steps: &[Step]) -> Result<u32> {
        let (mut stack, mut saved) = (Vec::new(), Vec::new());
        for step in steps {
            let node = match step {
                Step::Save => {
                    saved.extend(stack.last().copied());
                    continue;
                }
                Step::Recall(at) => saved.get(*at as usize).copied(),
                Step::Given(at) => Some(self.given(*at)),
                Step::Use(label) => {
                    let needs = theory.frame(*label).map_or(0, |frame| frame.needs());
                    let from = stack.len().checked_sub(needs);
                    from.map(|from| {
                        let parts = stack.split_off(from);
                        self.using(*label, parts)
                    })
                }
            };
            match node {
                Some(node) => stack.push(node),
                None => return bad("a step of this proof needs more than the stack has"),
            }
        }
        match stack[..] {
            [root] => Ok(root),
            _ => bad("a proof leaves exactly one thing on the stack"),
        }
    }

    /// The proof that ends in this node, as `( names ) LETTERS`.
    pub fn write(&self, theory: &Theory, claim: &Statement, root: u32) -> String {
        let order = self.order(root);
        let mut own: Vec<Kind> = claim.variables.iter().map(|v| Kind::Use(*v)).collect();
        own.extend((0..claim.given.len() as u32).map(Kind::Given));
        let names = names(&order, &self.nodes, &own);
        let mut numbers: BTreeMap<Kind, u32> = BTreeMap::new();
        for (kind, number) in own.iter().chain(&names).zip(0..) {
            numbers.entry(*kind).or_insert(number);
        }
        let first = (own.len() + names.len()) as u32;
        let mut letters = String::new();
        // How often a node is met decides whether it is worth remembering.
        let mut met: BTreeMap<u32, u32> = BTreeMap::new();
        for visit in &order {
            *met.entry(visit.node).or_default() += 1;
        }
        let mut saved: BTreeMap<u32, u32> = BTreeMap::new();
        for visit in &order {
            if let Some(number) = saved.get(&visit.node) {
                write_number(first + number, &mut letters);
                continue;
            }
            let (kind, parts) = &self.nodes[visit.node as usize];
            write_number(numbers[kind], &mut letters);
            if met[&visit.node] > 1 && !parts.is_empty() {
                letters.push('Z');
                saved.insert(visit.node, saved.len() as u32);
            }
        }
        let mut out = "( ".to_owned();
        for kind in &names {
            if let Kind::Use(label) = kind {
                out.push_str(theory.label_name(*label));
                out.push(' ');
            }
        }
        out + ") " + &letters
    }

    /// The nodes in the order a stack machine meets them. A node with parts that was met before is not opened again.
    fn order(&self, root: u32) -> Vec<Visit> {
        let mut out = Vec::new();
        let mut opened = vec![false; self.nodes.len()];
        let mut stack = vec![(root, false)];
        while let Some((node, closing)) = stack.pop() {
            let parts = &self.nodes[node as usize].1;
            if closing || opened[node as usize] || parts.is_empty() {
                out.push(Visit { node });
                continue;
            }
            opened[node as usize] = true;
            stack.push((node, true));
            stack.extend(parts.iter().rev().map(|part| (*part, false)));
        }
        out
    }
}

struct Visit {
    node: u32,
}

/// What the proof has to name, the most used first, so that it gets the short numbers.
fn names(order: &[Visit], nodes: &[Node], own: &[Kind]) -> Vec<Kind> {
    let mut count: BTreeMap<Kind, u32> = BTreeMap::new();
    let mut opened = vec![false; nodes.len()];
    for visit in order {
        let (kind, parts) = &nodes[visit.node as usize];
        if !own.contains(kind) && (parts.is_empty() || !opened[visit.node as usize]) {
            *count.entry(*kind).or_default() += 1;
        }
        opened[visit.node as usize] = true;
    }
    let mut names: Vec<Kind> = count.keys().copied().collect();
    names.sort_by_key(|kind| (std::cmp::Reverse(count[kind]), *kind));
    names
}

/// The last letter is one of A to T, the ones before count in fives with U to Y.
fn write_number(number: u32, out: &mut String) {
    let mut letters = vec![b'A' + (number % 20) as u8];
    let mut rest = number / 20;
    while rest > 0 {
        rest -= 1;
        letters.push(b'U' + (rest % 5) as u8);
        rest /= 5;
    }
    out.extend(letters.iter().rev().map(|letter| char::from(*letter)));
}
