//! Reading a statement as a formula: whether it makes sense, and how it is put together.
//!
//! The rules of grammar are the `$a` statements that begin with something other than `|-`, for example
//! `wi $a wff ( ph -> ps ) $.`: between brackets with an arrow go two formulas. A tree of such rules is also the proof
//! that the statement is well formed, and a proof has to contain one for every value it fills in.

use super::theory::{Label, Symbol, Theory, SLOT};
use popperpad_commons::value::bad;
use popperpad_core::Result;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Brackets in brackets. The deepest statement of the library has 27.
const DEEPEST: usize = 200;
/// Steps for one statement.
const MOST_STEPS: usize = 2_000_000;

/// What a rule of grammar expects next.
#[derive(Debug, Clone, Copy)]
enum Item {
    Symbol(Symbol),
    Part { kind: Symbol, slot: u32 },
}

#[derive(Debug)]
struct Rule {
    label: Label,
    slots: usize,
    items: Vec<Item>,
}

/// A formula as a tree. The parts are in the order in which a proof gives them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tree {
    /// A rule of grammar or the typing statement of a variable.
    pub label: Label,
    pub parts: Vec<Arc<Tree>>,
}

pub struct Grammar {
    rules: Vec<Rule>,
    /// Rules that make something of a kind and begin with a certain constant.
    by_symbol: BTreeMap<(Symbol, Symbol), Vec<usize>>,
    /// Rules of a kind that begin with a part.
    by_kind: BTreeMap<Symbol, Vec<usize>>,
}

impl Grammar {
    /// All rules of grammar that can be used in a theory. `shows` is the constant that begins a statement which is
    /// true, `|-`.
    pub fn of(theory: &Theory, shows: Symbol) -> Self {
        let mut grammar = Self {
            rules: Vec::new(),
            by_symbol: BTreeMap::new(),
            by_kind: BTreeMap::new(),
        };
        for label in theory.rules() {
            grammar.add(theory, shows, label);
        }
        grammar
    }

    fn add(&mut self, theory: &Theory, shows: Symbol, label: Label) {
        let Some(frame) = theory.frame(label) else {
            return;
        };
        let [kind, code @ ..] = frame.show() else {
            return;
        };
        if frame.proved() || *kind == shows || frame.given().len() > 0 {
            return;
        }
        let kinds: Vec<Symbol> = frame
            .variables()
            .iter()
            .map(|typing| theory.typed(*typing).unwrap_or_default().0)
            .collect();
        let items: Vec<Item> = code
            .iter()
            .map(|one| match one & SLOT {
                0 => Item::Symbol(*one),
                _ => Item::Part {
                    kind: kinds[(one & !SLOT) as usize],
                    slot: one & !SLOT,
                },
            })
            .collect();
        let number = self.rules.len();
        match items.first() {
            // An empty formula fits everywhere and would make the search endless.
            None => return,
            Some(Item::Symbol(first)) => self.by_symbol.entry((*kind, *first)).or_default(),
            Some(Item::Part { .. }) => self.by_kind.entry(*kind).or_default(),
        }
        .push(number);
        self.rules.push(Rule {
            label,
            slots: kinds.len(),
            items,
        });
    }

    /// The tree of a formula of this kind.
    pub fn parse(&self, theory: &Theory, kind: Symbol, symbols: &[Symbol]) -> Result<Arc<Tree>> {
        let mut parser = Parser {
            grammar: self,
            theory,
            symbols,
            known: BTreeMap::new(),
            steps: 0,
            furthest: 0,
            depth: 0,
        };
        let ends = parser.parse(kind, 0)?;
        match ends.into_iter().find(|(end, _)| *end == symbols.len()) {
            Some((_, tree)) => Ok(tree),
            None => bad(format!(
                "\"{}\" is not a {}: it stops making sense {}",
                theory.brief(symbols, 300),
                theory.symbol_name(kind),
                match symbols.get(parser.furthest) {
                    Some(symbol) => format!(
                        "at symbol {}, {}",
                        parser.furthest + 1,
                        theory.symbol_name(*symbol)
                    ),
                    None => "at its end".to_owned(),
                }
            )),
        }
    }
}

/// Where a formula can end, with its tree. Each end is there once.
type Ends = Vec<(usize, Arc<Tree>)>;

struct Parser<'a, 'b> {
    grammar: &'a Grammar,
    theory: &'a Theory<'b>,
    symbols: &'a [Symbol],
    /// What was found before. Nothing yet while the search is on, so that a rule which begins with its own kind ends.
    known: BTreeMap<(Symbol, usize), Ends>,
    steps: usize,
    furthest: usize,
    depth: usize,
}

impl Parser<'_, '_> {
    fn parse(&mut self, kind: Symbol, at: usize) -> Result<Ends> {
        if let Some(ends) = self.known.get(&(kind, at)) {
            return Ok(ends.clone());
        }
        let Some(first) = self.symbols.get(at).copied() else {
            self.furthest = self.symbols.len();
            return Ok(Vec::new());
        };
        self.known.insert((kind, at), Vec::new());
        self.depth += 1;
        if self.depth > DEEPEST {
            return bad("a statement has too many brackets in brackets");
        }
        let mut ends = Vec::new();
        if let Some(typing) = self.typing(first, kind) {
            self.furthest = self.furthest.max(at + 1);
            let leaf = Tree {
                label: typing,
                parts: Vec::new(),
            };
            ends.push((at + 1, Arc::new(leaf)));
        }
        let grammar = self.grammar;
        let direct = grammar.by_symbol.get(&(kind, first)).into_iter().flatten();
        let others = grammar.by_kind.get(&kind).into_iter().flatten();
        for number in direct.chain(others) {
            self.apply(&grammar.rules[*number], at, &mut ends)?;
        }
        self.depth -= 1;
        self.known.insert((kind, at), ends.clone());
        Ok(ends)
    }

    fn typing(&self, symbol: Symbol, kind: Symbol) -> Option<Label> {
        if !self.theory.is_variable(symbol) {
            return None;
        }
        let typing = self.theory.typing(symbol)?;
        (self.theory.typed(typing)?.0 == kind).then_some(typing)
    }

    /// Try one rule, with every way its parts can end.
    fn apply(&mut self, rule: &Rule, at: usize, ends: &mut Ends) -> Result<()> {
        let mut open: Vec<(usize, Vec<Option<Arc<Tree>>>)> = vec![(at, vec![None; rule.slots])];
        for item in &rule.items {
            let mut next: Vec<(usize, Vec<Option<Arc<Tree>>>)> = Vec::new();
            for (place, parts) in open {
                self.steps += 1;
                if self.steps > MOST_STEPS {
                    return bad("a statement is too hard to read as a formula");
                }
                match item {
                    Item::Symbol(symbol) => {
                        if self.symbols.get(place) == Some(symbol) {
                            next.push((place + 1, parts));
                        } else {
                            self.furthest = self.furthest.max(place);
                        }
                    }
                    Item::Part { kind, slot } => {
                        for (end, tree) in self.parse(*kind, place)? {
                            if next.iter().any(|(other, _)| *other == end) {
                                continue;
                            }
                            let mut parts = parts.clone();
                            parts[*slot as usize] = Some(tree);
                            next.push((end, parts));
                        }
                    }
                }
            }
            open = next;
            if open.is_empty() {
                return Ok(());
            }
        }
        for (end, parts) in open {
            if ends.iter().all(|(other, _)| *other != end) {
                let tree = Tree {
                    label: rule.label,
                    parts: parts.into_iter().flatten().collect(),
                };
                ends.push((end, Arc::new(tree)));
            }
        }
        Ok(())
    }
}
