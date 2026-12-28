//! Reading Metamath text: the library, what a host adds, and what somebody's program wrote.
//!
//! The language is small. `$c` and `$v` declare constants and variables, `$f` gives a variable its type, `$e` is
//! something given, `$a` an axiom or definition, `$p` a theorem, `$d` keeps variables apart, `${` and `$}` close off a
//! part, and `$( ... $)` is a remark. Including other files is refused.

use super::theory::{Label, Statement, Symbol, Taken, Theory};
use popperpad_commons::value::bad;
use popperpad_core::Result;
use std::collections::BTreeSet;
use std::str::SplitAsciiWhitespace;

/// Labels and symbols longer than this are refused. The longest in the library has 31 characters.
pub const LONGEST_NAME: usize = 64;

/// What a text may contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Everything, with a proof for every theorem.
    Whole,
    /// Everything, and theorems stand there without proofs.
    Statements,
    /// Declarations and axioms. No theorems.
    Axioms,
    /// Theorems with proofs. Declarations and axioms only if they repeat what is known already.
    Proofs,
}

/// A theorem that was read with its proof and is not part of the theory yet.
#[derive(Debug)]
pub struct Theorem<'t> {
    pub name: &'t str,
    pub statement: Statement,
    /// The names of what is given.
    pub labels: Vec<Label>,
    pub proof: Vec<&'t str>,
}

#[derive(Debug)]
pub enum Event<'t> {
    /// Added to the theory already.
    Rule(Label),
    /// Look at the proof, then [`Reader::add`] it.
    Theorem(Theorem<'t>),
}

pub struct Reader<'t, 'b> {
    pub theory: Theory<'b>,
    style: Style,
    text: &'t str,
    tokens: SplitAsciiWhitespace<'t>,
    last: &'t str,
    /// Variables of the text that are declared at this point.
    active: BTreeSet<Symbol>,
    /// The same, in order, so that the end of a part can drop its own.
    declared: Vec<Symbol>,
    /// Types that hold only inside a part.
    local: Vec<(Symbol, Label)>,
    given: Vec<Label>,
    apart: Vec<(Symbol, Symbol)>,
    /// How long the four lists above were where each open part began.
    parts: Vec<[usize; 4]>,
    /// Which symbols are variables of the statement at hand. All false between statements.
    marked: Vec<bool>,
}

impl<'t, 'b> Reader<'t, 'b> {
    pub fn new(theory: Theory<'b>, text: &'t str, style: Style) -> Self {
        Self {
            theory,
            style,
            text,
            tokens: text.split_ascii_whitespace(),
            last: "",
            active: BTreeSet::new(),
            declared: Vec::new(),
            local: Vec::new(),
            given: Vec::new(),
            apart: Vec::new(),
            parts: Vec::new(),
            marked: Vec::new(),
        }
    }

    /// Types that hold only here.
    pub fn local(&self) -> &[(Symbol, Label)] {
        &self.local
    }

    /// All pairs of variables kept apart at this point.
    pub fn apart(&self) -> &[(Symbol, Symbol)] {
        &self.apart
    }

    /// An error that says where in the text it is.
    pub fn wrong<T>(&self, why: impl AsRef<str>) -> Result<T> {
        let at = self.last.as_ptr() as usize - self.text.as_ptr() as usize;
        let before = self.text.as_bytes().get(..at).unwrap_or_default();
        let line = 1 + before.iter().filter(|byte| **byte == b'\n').count();
        bad(format!("line {line}: {}", why.as_ref()))
    }

    /// Read up to the next rule. Nothing at the end of the text.
    pub fn next_event(&mut self) -> Result<Option<Event<'t>>> {
        while let Some(token) = self.token()? {
            match token {
                "$c" => self.constants()?,
                "$v" => self.variables()?,
                "$d" => self.keep_apart()?,
                "${" => self.parts.push([
                    self.declared.len(),
                    self.local.len(),
                    self.given.len(),
                    self.apart.len(),
                ]),
                "$}" => self.close()?,
                _ if token.starts_with('$') => {
                    return self.wrong(format!("{token} cannot stand here"))
                }
                name => {
                    if let Some(event) = self.labelled(name)? {
                        return Ok(Some(event));
                    }
                }
            }
        }
        if !self.parts.is_empty() {
            return self.wrong("a part that begins with ${ does not end with $}");
        }
        Ok(None)
    }

    /// Add a theorem whose proof is fine.
    pub fn add(&mut self, theorem: &Theorem) -> Label {
        self.theory
            .add_rule(theorem.name, &theorem.statement, &theorem.labels, true)
    }

    /// The next piece of text that is not in a remark.
    fn token(&mut self) -> Result<Option<&'t str>> {
        loop {
            let Some(token) = self.tokens.next() else {
                return Ok(None);
            };
            self.last = token;
            if token != "$(" {
                return Ok(Some(token));
            }
            self.remark()?;
        }
    }

    fn remark(&mut self) -> Result<()> {
        while let Some(token) = self.tokens.next() {
            if token == "$)" {
                return Ok(());
            }
            if token.contains("$(") || token.contains("$)") {
                return self.wrong("a remark that begins here contains another one");
            }
        }
        self.wrong("a remark that begins here never ends")
    }

    /// The pieces up to `end`.
    fn until(&mut self, end: &str) -> Result<Vec<&'t str>> {
        let mut out = Vec::new();
        loop {
            match self.token()? {
                Some(token) if token == end => return Ok(out),
                Some(token) if token.starts_with('$') && token.len() == 2 => {
                    return self.wrong(format!("{token} stands where {end} is expected"));
                }
                Some(token) => out.push(token),
                None => return self.wrong(format!("the text ends before {end}")),
            }
        }
    }

    fn close(&mut self) -> Result<()> {
        let Some([declared, local, given, apart]) = self.parts.pop() else {
            return self.wrong("$} without ${");
        };
        for variable in self.declared.drain(declared..) {
            self.active.remove(&variable);
        }
        self.local.truncate(local);
        self.given.truncate(given);
        self.apart.truncate(apart);
        Ok(())
    }

    fn constants(&mut self) -> Result<()> {
        let names = self.until("$.")?;
        if !self.parts.is_empty() {
            return self.wrong("constants are declared outside of ${ and $}");
        }
        for name in names {
            let known = self.theory.symbol(name);
            if self.style == Style::Proofs && known.is_some_and(|s| !self.theory.is_variable(s)) {
                continue;
            }
            self.new_symbol(name)?;
            self.theory.add_symbol(name, false);
        }
        Ok(())
    }

    fn variables(&mut self) -> Result<()> {
        for name in self.until("$.")? {
            let known = self.theory.symbol(name);
            let before = known.filter(|s| self.theory.is_variable(*s));
            if let Some(symbol) = before {
                if self.style == Style::Proofs && self.theory.typing(symbol).is_some() {
                    continue;
                }
                // A name from a part that is closed may come back.
                if self.active.contains(&symbol) || symbol < self.theory.first_symbol() {
                    return self.wrong(format!("the variable {name} is declared already"));
                }
            } else {
                self.new_symbol(name)?;
            }
            let symbol = self.theory.add_symbol(name, true);
            self.active.insert(symbol);
            self.declared.push(symbol);
        }
        Ok(())
    }

    fn new_symbol(&self, name: &str) -> Result<()> {
        if self.style == Style::Proofs {
            return self.wrong(format!(
                "an answer cannot declare new symbols, such as {name}"
            ));
        }
        let plain = |byte: u8| (0x21..=0x7e).contains(&byte) && byte != b'$';
        if name.len() > LONGEST_NAME || !name.bytes().all(plain) {
            return self.wrong("a symbol has at most 64 plain characters and no $");
        }
        self.free(name)
    }

    fn free(&self, name: &str) -> Result<()> {
        match self.theory.taken(name) {
            Taken::No => Ok(()),
            Taken::Visible => self.wrong(format!("the name {name} is in use already")),
            Taken::Hidden => self.wrong(format!(
                "the name {name} is in use in the part of the library that this problem hides"
            )),
        }
    }

    fn labelled(&mut self, name: &'t str) -> Result<Option<Event<'t>>> {
        if !is_name(name) {
            return self.wrong(format!(
                "\"{}\" is no label: letters, digits, dots, dashes and underscores, at most {LONGEST_NAME}",
                name.chars().take(24).collect::<String>()
            ));
        }
        match self.token()? {
            Some("$f") => self.typing(name).map(|()| None),
            Some("$e") => self.assume(name).map(|()| None),
            Some("$a") => self.axiom(name).map(Some),
            Some("$p") => self.theorem(name).map(Some),
            _ => self.wrong(format!("after the label {name} comes $f, $e, $a or $p")),
        }
    }

    fn typing(&mut self, name: &str) -> Result<()> {
        let words = self.until("$.")?;
        let [kind, variable] = words[..] else {
            return self.wrong("$f has a type and a variable");
        };
        let kind = self
            .theory
            .symbol(kind)
            .filter(|s| !self.theory.is_variable(*s));
        let variable = self
            .theory
            .symbol(variable)
            .filter(|s| self.theory.is_variable(*s));
        let (Some(kind), Some(variable)) = (kind, variable) else {
            return self.wrong("$f has a type and a variable that are both declared");
        };
        let known = self.type_of(variable);
        if self.style == Style::Proofs {
            let same = known.is_some_and(|label| {
                self.theory.label_name(label) == name
                    && self.theory.typed(label) == Some((kind, variable))
            });
            return if same {
                Ok(())
            } else {
                self.wrong("an answer cannot declare new variables")
            };
        }
        if known.is_some() || !self.active.contains(&variable) {
            return self.wrong("this variable has a type already, or is not declared here");
        }
        self.free(name)?;
        let lasting = self.parts.is_empty();
        let label = self.theory.add_typing(name, kind, variable, lasting);
        if !lasting {
            self.local.push((variable, label));
        }
        Ok(())
    }

    /// The statement that gives a variable its type at this point.
    pub fn type_of(&self, variable: Symbol) -> Option<Label> {
        let local = self.local.iter().find(|(symbol, _)| *symbol == variable);
        local.map_or_else(|| self.theory.typing(variable), |(_, label)| Some(*label))
    }

    fn keep_apart(&mut self) -> Result<()> {
        let mut variables = Vec::new();
        for name in self.until("$.")? {
            match self.theory.symbol(name) {
                Some(symbol) if self.theory.is_variable(symbol) => variables.push(symbol),
                _ => return self.wrong(format!("$d lists variables, and {name} is none")),
            }
        }
        for (i, a) in variables.iter().enumerate() {
            for b in &variables[i + 1..] {
                if a == b {
                    return self.wrong("$d lists a variable twice");
                }
                self.apart.push((*a.min(b), *a.max(b)));
            }
        }
        Ok(())
    }

    fn assume(&mut self, name: &str) -> Result<()> {
        let words = self.until("$.")?;
        let symbols = self.symbols(&words)?;
        self.free(name)?;
        let label = self.theory.add_given(name, &symbols);
        self.given.push(label);
        Ok(())
    }

    /// The symbols of a statement. It begins with a constant, and every variable has a type.
    fn symbols(&self, words: &[&str]) -> Result<Vec<Symbol>> {
        let mut out = Vec::with_capacity(words.len());
        for word in words {
            let Some(symbol) = self.theory.symbol(word) else {
                return self.wrong(unknown(&self.theory, word));
            };
            if self.theory.is_variable(symbol) && self.type_of(symbol).is_none() {
                return self.wrong(format!("the variable {word} has no type here"));
            }
            out.push(symbol);
        }
        match out.first() {
            Some(first) if !self.theory.is_variable(*first) => Ok(out),
            _ => self.wrong("a statement begins with a constant, such as |-"),
        }
    }

    fn axiom(&mut self, name: &'t str) -> Result<Event<'t>> {
        let words = self.until("$.")?;
        let statement = self.statement(&words)?;
        if self.style == Style::Proofs {
            let known = self.theory.label(name);
            let same = known.filter(|label| self.theory.statement(*label) == Some(statement));
            return match same {
                Some(label) => Ok(Event::Rule(label)),
                None => self.wrong(format!("an answer cannot add axioms, such as {name}")),
            };
        }
        self.free(name)?;
        let given = self.given.clone();
        let label = self.theory.add_rule(name, &statement, &given, false);
        Ok(Event::Rule(label))
    }

    fn theorem(&mut self, name: &'t str) -> Result<Event<'t>> {
        if self.style == Style::Axioms {
            return self.wrong("theorems cannot stand here, only declarations and axioms");
        }
        let bare = self.style == Style::Statements;
        let words = self.until(if bare { "$." } else { "$=" })?;
        let statement = self.statement(&words)?;
        self.free(name)?;
        let labels = self.given.clone();
        if bare {
            let label = self.theory.add_rule(name, &statement, &labels, true);
            return Ok(Event::Rule(label));
        }
        let proof = self.until("$.")?;
        Ok(Event::Theorem(Theorem {
            name,
            statement,
            labels,
            proof,
        }))
    }

    /// The conclusion with everything it needs from this point of the text.
    fn statement(&mut self, words: &[&str]) -> Result<Statement> {
        let show = self.symbols(words)?;
        let given: Vec<Vec<Symbol>> = self
            .given
            .iter()
            .filter_map(|label| self.theory.given(*label).map(<[Symbol]>::to_vec))
            .collect();
        self.marked.resize(self.theory.symbols() as usize, false);
        let mut used = Vec::new();
        for symbol in given.iter().flatten().chain(&show) {
            if !self.marked[*symbol as usize] && self.theory.is_variable(*symbol) {
                self.marked[*symbol as usize] = true;
                used.push(*symbol);
            }
        }
        let both =
            |(a, b): &&(Symbol, Symbol)| self.marked[*a as usize] && self.marked[*b as usize];
        let mut apart: Vec<(Symbol, Symbol)> = self.apart.iter().filter(both).copied().collect();
        apart.sort_unstable();
        apart.dedup();
        let mut variables: Vec<Label> = used.iter().filter_map(|v| self.type_of(*v)).collect();
        variables.sort_unstable();
        for symbol in used {
            self.marked[symbol as usize] = false;
        }
        Ok(Statement {
            variables,
            given,
            show,
            apart,
        })
    }
}

/// Whether a label is written with the allowed characters.
pub fn is_name(name: &str) -> bool {
    let fine = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_');
    (1..=LONGEST_NAME).contains(&name.len()) && name.bytes().all(fine)
}

/// Why a symbol cannot be used.
pub fn unknown(theory: &Theory, word: &str) -> String {
    let word: String = word.chars().take(40).collect();
    match theory.look_symbol(&word) {
        Some((_, false)) => {
            format!("the symbol {word} belongs to the part of the library that this problem hides")
        }
        _ => format!("there is no symbol {word}. Symbols have spaces between them"),
    }
}
