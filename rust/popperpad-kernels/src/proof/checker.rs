//! The checker. This is the part that has to be right.
//!
//! A proof is a list of steps for a stack machine. A step puts a variable or something given on the stack, or uses a
//! rule: it takes the values of the rule's variables from the stack, fills them in, compares what the rule needs with
//! what is there, makes sure that variables which have to stay apart do, and puts the rule's conclusion back. A proof is
//! right when exactly the statement to show is left at the end.
//!
//! Filling in can double the size of an expression at every step. So work and memory are counted in symbols, and a
//! proof that needs too many is refused, on every computer at the same step.

use super::theory::{Frame, Label, Statement, Symbol, Theory, SLOT};
use popperpad_commons::value::bad;
use popperpad_core::Result;

/// Symbols that may be copied or compared for one answer. The hardest proof of set.mm needs 771,934, about a fiftieth.
pub const MOST_WORK: u64 = 40_000_000;
/// Symbols that the steps of one proof may write, of four bytes each. No proof of set.mm writes more than 277,217.
const MOST_WRITTEN: usize = 4_000_000;
/// What a step costs beside its symbols.
const STEP: u64 = 8;
/// Numbers in a compressed proof stay far below this.
const MOST_NUMBER: u32 = 10_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A variable, by its typing statement, or a rule.
    Use(Label),
    /// The n-th thing given, from 0.
    Given(u32),
    /// Remember what is on top of the stack.
    Save,
    /// Put the n-th remembered thing on the stack, from 0.
    Recall(u32),
}

/// What the statement to show may assume about its variables.
#[derive(Debug, Clone, Copy)]
pub struct Apart<'a> {
    /// Pairs of variables, the smaller first, rising.
    pub pairs: &'a [(Symbol, Symbol)],
    /// Variables that occur only inside the proof are apart from all others. That is always sound, because they could
    /// be renamed, and it saves people from listing them.
    pub inner: bool,
}

/// An expression in the store.
#[derive(Debug, Clone, Copy, Default)]
struct Piece {
    from: usize,
    len: usize,
}

/// Work and memory for checking, used again from proof to proof.
#[derive(Debug, Default)]
pub struct Checker {
    /// Symbols copied and compared so far.
    pub work: u64,
    /// The most symbols one proof has written so far.
    pub written: usize,
    store: Vec<Symbol>,
    stack: Vec<Piece>,
    saved: Vec<Piece>,
    values: Vec<Piece>,
    /// For each symbol, whether the statement to show has it.
    shown: Vec<bool>,
    /// For each symbol, the last search that met it.
    met: Vec<u32>,
    searches: u32,
}

impl Checker {
    /// Check that the steps prove the statement. `most` is the work that may be done in all.
    pub fn check(
        &mut self,
        theory: &Theory,
        claim: &Statement,
        apart: Apart,
        steps: &[Step],
        most: u64,
    ) -> Result<()> {
        self.store.clear();
        self.stack.clear();
        self.saved.clear();
        self.shown.clear();
        self.shown.resize(theory.symbols() as usize, false);
        self.met.clear();
        self.met.resize(theory.symbols() as usize, 0);
        self.searches = 0;
        for symbol in claim.given.iter().flatten().chain(&claim.show) {
            self.shown[*symbol as usize] = true;
        }
        let mut number = 0;
        for step in steps {
            if *step != Step::Save {
                number += 1;
            }
            if let Err(why) = self.step(theory, claim, apart, *step, most) {
                return bad(self.explain(theory, claim, number, *step, &why));
            }
            self.work += STEP;
            if self.work > most {
                return bad(format!(
                    "step {number}: this proof is too large to check here"
                ));
            }
        }
        self.written = self.written.max(self.store.len());
        self.finish(theory, claim)
    }

    fn finish(&self, theory: &Theory, claim: &Statement) -> Result<()> {
        match self.stack[..] {
            [] => bad("the proof is empty"),
            [one] if self.read(one) == claim.show => Ok(()),
            [one] => bad(format!(
                "the proof shows \"{}\", and it should show \"{}\"",
                theory.brief(self.read(one), 400),
                theory.brief(&claim.show, 400)
            )),
            _ => bad(format!(
                "{} things are left on the stack at the end, and there should be one: {}",
                self.stack.len(),
                self.top(theory, 4)
            )),
        }
    }

    fn read(&self, piece: Piece) -> &[Symbol] {
        &self.store[piece.from..piece.from + piece.len]
    }

    fn step(
        &mut self,
        theory: &Theory,
        claim: &Statement,
        apart: Apart,
        step: Step,
        most: u64,
    ) -> std::result::Result<(), String> {
        match step {
            Step::Save => {
                let Some(top) = self.stack.last() else {
                    return Err("there is nothing to remember yet".into());
                };
                self.saved.push(*top);
            }
            Step::Recall(at) => {
                let Some(piece) = self.saved.get(at as usize) else {
                    return Err("that many steps are not remembered yet".into());
                };
                self.stack.push(*piece);
            }
            Step::Given(at) => {
                let given = &claim.given[at as usize];
                self.put(given)?;
            }
            Step::Use(label) => {
                if let Some((kind, variable)) = theory.typed(label) {
                    self.put(&[kind, variable])?;
                } else if let Some(frame) = theory.frame(label) {
                    self.apply(theory, frame, apart, most)?;
                } else {
                    return Err("this cannot be a step".into());
                }
            }
        }
        Ok(())
    }

    fn put(&mut self, symbols: &[Symbol]) -> std::result::Result<(), String> {
        self.room(symbols.len())?;
        self.stack.push(Piece {
            from: self.store.len(),
            len: symbols.len(),
        });
        self.store.extend_from_slice(symbols);
        self.work += symbols.len() as u64;
        Ok(())
    }

    fn room(&self, more: usize) -> std::result::Result<(), String> {
        if self.store.len().saturating_add(more) > MOST_WRITTEN {
            return Err("this proof is too large to check here".into());
        }
        Ok(())
    }

    fn apply(
        &mut self,
        theory: &Theory,
        frame: Frame,
        apart: Apart,
        most: u64,
    ) -> std::result::Result<(), String> {
        let Some(bottom) = self.stack.len().checked_sub(frame.needs()) else {
            return Err(format!(
                "it needs {} things on the stack, and there are only {}",
                frame.needs(),
                self.stack.len()
            ));
        };
        self.values.clear();
        for (i, label) in frame.variables().iter().enumerate() {
            let piece = self.stack[bottom + i];
            let (kind, variable) = theory.typed(*label).unwrap_or_default();
            if self.store[piece.from] != kind {
                return Err(format!(
                    "a {} is expected for {}, and the stack has \"{}\"",
                    theory.symbol_name(kind),
                    theory.symbol_name(variable),
                    theory.brief(self.read(piece), 200)
                ));
            }
            self.values.push(Piece {
                from: piece.from + 1,
                len: piece.len - 1,
            });
        }
        let first = bottom + self.values.len();
        for (i, wanted) in frame.given().enumerate() {
            let piece = self.stack[first + i];
            self.work += (wanted.len() + piece.len) as u64;
            if self.work > most {
                return Err("this proof is too large to check here".into());
            }
            if !self.same(wanted, piece) {
                return Err(format!(
                    "it needs \"{}\" as number {} of what is given, and the stack has \"{}\"",
                    self.filled(theory, wanted, 400),
                    i + 1,
                    theory.brief(self.read(piece), 400)
                ));
            }
        }
        for (a, b) in frame.apart() {
            self.separate(theory, frame, apart, (a, b), most)?;
        }
        let result = self.fill(frame.show(), most)?;
        self.stack.truncate(bottom);
        self.stack.push(result);
        Ok(())
    }

    /// Whether a part of a rule with its values filled in is this expression.
    fn same(&self, wanted: &[u32], piece: Piece) -> bool {
        let mut rest = self.read(piece);
        for code in wanted {
            let filled = if code & SLOT == 0 {
                std::slice::from_ref(code)
            } else {
                self.read(self.values[(code & !SLOT) as usize])
            };
            let Some(after) = rest.strip_prefix(filled) else {
                return false;
            };
            rest = after;
        }
        rest.is_empty()
    }

    /// Write the conclusion of a rule with its values filled in.
    fn fill(&mut self, code: &[u32], most: u64) -> std::result::Result<Piece, String> {
        let size = |code: &u32| match code & SLOT {
            0 => 1,
            _ => self.values[(code & !SLOT) as usize].len,
        };
        // A rule has at most a few thousand places, and a value at most as many symbols as the store.
        let len: usize = code.iter().map(size).sum();
        self.room(len)?;
        self.work += (code.len() + len) as u64;
        if self.work > most {
            return Err("this proof is too large to check here".into());
        }
        let from = self.store.len();
        for one in code {
            if one & SLOT == 0 {
                self.store.push(*one);
            } else {
                let value = self.values[(one & !SLOT) as usize];
                self.store
                    .extend_from_within(value.from..value.from + value.len);
            }
        }
        Ok(Piece { from, len })
    }

    /// The values of two variables of a rule may share no variable, and every pair between them has to be apart.
    fn separate(
        &mut self,
        theory: &Theory,
        frame: Frame,
        apart: Apart,
        pair: (u32, u32),
        most: u64,
    ) -> std::result::Result<(), String> {
        let left = self.variables(theory, self.values[pair.0 as usize]);
        let right = self.variables(theory, self.values[pair.1 as usize]);
        self.work += (left.len() * right.len()) as u64;
        if self.work > most {
            return Err("this proof is too large to check here".into());
        }
        for a in &left {
            for b in &right {
                if a != b && self.are_apart(apart, *a, *b) {
                    continue;
                }
                let name = |at: u32| {
                    let label = frame.variables()[at as usize];
                    let (_, variable) = theory.typed(label).unwrap_or_default();
                    theory.symbol_name(variable).to_owned()
                };
                let (x, y) = (name(pair.0), name(pair.1));
                let (a, b) = (theory.symbol_name(*a), theory.symbol_name(*b));
                return Err(if a == b {
                    format!("the values of its variables {x} and {y} may share no variable, and both have {a}")
                } else {
                    format!(
                        "the values of its variables {x} and {y} have to be apart, and nothing here says that {a} and \
                         {b} are"
                    )
                });
            }
        }
        Ok(())
    }

    fn are_apart(&self, apart: Apart, a: Symbol, b: Symbol) -> bool {
        let inner = !self.shown[a as usize] || !self.shown[b as usize];
        (apart.inner && inner) || apart.pairs.binary_search(&(a.min(b), a.max(b))).is_ok()
    }

    /// The variables of an expression, each once.
    fn variables(&mut self, theory: &Theory, piece: Piece) -> Vec<Symbol> {
        self.searches += 1;
        self.work += piece.len as u64;
        let mut out = Vec::new();
        for symbol in &self.store[piece.from..piece.from + piece.len] {
            let met = &mut self.met[*symbol as usize];
            if *met != self.searches && theory.is_variable(*symbol) {
                *met = self.searches;
                out.push(*symbol);
            }
        }
        out
    }

    // The rest is for messages.

    fn filled(&self, theory: &Theory, code: &[u32], most: usize) -> String {
        let mut out: Vec<Symbol> = Vec::new();
        for one in code {
            if one & SLOT == 0 {
                out.push(*one);
            } else {
                let value = self.values[(one & !SLOT) as usize];
                // More than this is cut off anyway.
                out.extend(self.read(value).iter().take(most));
            }
        }
        theory.brief(&out, most)
    }

    fn top(&self, theory: &Theory, count: usize) -> String {
        let from = self.stack.len().saturating_sub(count);
        let shown = self.stack[from..].iter().enumerate();
        let lines: Vec<String> = shown
            .map(|(i, piece)| {
                format!(
                    "{}. \"{}\"",
                    from + i + 1,
                    theory.brief(self.read(*piece), 160)
                )
            })
            .collect();
        lines.join("; ")
    }

    fn explain(
        &self,
        theory: &Theory,
        claim: &Statement,
        number: usize,
        step: Step,
        why: &str,
    ) -> String {
        let name = match step {
            Step::Use(label) => theory.label_name(label).to_owned(),
            Step::Given(at) => format!("number {} of what is given", at + 1),
            Step::Save => "remembering a step".to_owned(),
            Step::Recall(at) => format!("remembered step {}", at + 1),
        };
        let stack = if self.stack.is_empty() {
            "The stack is empty.".to_owned()
        } else {
            format!("Top of the stack: {}.", self.top(theory, 6))
        };
        let goal = theory.brief(&claim.show, 200);
        format!("step {number}, {name}: {why}. {stack} The proof is for \"{goal}\".")
    }
}

/// Which steps a proof can take at some point of a text.
#[derive(Clone, Copy)]
pub struct Scope<'a, 'b> {
    pub theory: &'a Theory<'b>,
    /// Types that hold only here.
    pub local: &'a [(Symbol, Label)],
    /// The names of what is given, if it has names.
    pub given: &'a [Label],
}

impl Scope<'_, '_> {
    /// The step that a name stands for.
    pub fn step(&self, name: &str) -> Result<Step> {
        let theory = self.theory;
        let Some((label, seen)) = theory.look_label(name) else {
            let name: String = name.chars().take(64).collect();
            if name.contains('?') {
                return bad("this proof is not finished: it has a ? in it");
            }
            return bad(format!("nothing before this proof is called {name}"));
        };
        if !seen {
            return bad(format!(
                "{name} is in the part of the library that this problem hides"
            ));
        }
        if let Some((_, variable)) = theory.typed(label) {
            let local = self.local.iter().find(|(symbol, _)| *symbol == variable);
            let active = local.map_or_else(|| theory.typing(variable), |(_, typing)| Some(*typing));
            if active == Some(label) {
                return Ok(Step::Use(label));
            }
        } else if theory.frame(label).is_some() {
            return Ok(Step::Use(label));
        } else if let Some(at) = self.given.iter().position(|one| *one == label) {
            return Ok(Step::Given(at as u32));
        }
        bad(format!("{name} belongs to another statement"))
    }

    /// A proof written as `( names ) LETTERS`.
    pub fn compressed(
        &self,
        claim: &Statement,
        names: &[&str],
        letters: &[&str],
    ) -> Result<Vec<Step>> {
        let mut steps: Vec<Step> = claim.variables.iter().map(|v| Step::Use(*v)).collect();
        steps.extend((0..claim.given.len() as u32).map(Step::Given));
        let own = steps.len();
        for name in names {
            let step = self.step(name)?;
            if steps[..own].contains(&step) {
                return bad(format!(
                    "{name} is in the list of names, but it belongs to the statement and has its number already"
                ));
            }
            steps.push(step);
        }
        let mut out = Vec::new();
        let (mut number, mut open, mut saved) = (0_u32, false, 0_u32);
        for letter in letters.iter().flat_map(|part| part.bytes()) {
            match letter {
                b'A'..=b'T' => {
                    let at = number * 20 + u32::from(letter - b'A');
                    (number, open) = (0, false);
                    out.push(match steps.get(at as usize) {
                        Some(step) => *step,
                        None if at - (steps.len() as u32) < saved => {
                            Step::Recall(at - steps.len() as u32)
                        }
                        None => {
                            return bad(format!(
                                "step {} has the number {at}, and there are only {} names and {saved} remembered steps \
                                 at that point",
                                out.len() + 1,
                                steps.len()
                            ))
                        }
                    });
                }
                b'U'..=b'Y' => {
                    number = number * 5 + u32::from(letter - b'T');
                    open = true;
                    if number > MOST_NUMBER {
                        return bad("a number in the letters of this proof is far too large");
                    }
                }
                b'Z' if !open => {
                    out.push(Step::Save);
                    saved += 1;
                }
                b'?' => return bad("this proof is not finished: it has a ? in it"),
                b'Z' => return bad("the letters of this proof have a Z inside a number"),
                _ => return bad("the steps of this proof are written with the letters A to Z"),
            }
        }
        if open {
            return bad("the letters of this proof end inside a number");
        }
        Ok(out)
    }

    /// A proof in either form, in pieces.
    pub fn read(&self, claim: &Statement, proof: &[&str]) -> Result<Vec<Step>> {
        if proof.first() != Some(&"(") {
            return proof.iter().map(|name| self.step(name)).collect();
        }
        let Some(end) = proof.iter().position(|part| *part == ")") else {
            return bad("the list of names in this proof has no closing bracket");
        };
        self.compressed(claim, &proof[1..end], &proof[end + 1..])
    }
}
