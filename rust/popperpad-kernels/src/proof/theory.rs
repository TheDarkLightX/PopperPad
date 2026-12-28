//! What is known at some point: symbols, typed variables, axioms and theorems, without their proofs.
//!
//! A theory has two layers. The lower one is the library, which every game shares. The upper one is small and has what
//! the host of a game adds, and the lemmas of an answer. Numbers of symbols and statements go on from the lower layer to
//! the upper one, so a larger number always means "said later".

use super::names::Names;

/// The number of a symbol, a constant or a variable.
pub type Symbol = u32;
/// The number of a labelled statement.
pub type Label = u32;

/// In the stored form of a rule, a place to fill in: the number of the variable among the variables of the rule.
pub const SLOT: u32 = 1 << 31;
const NONE: u32 = u32::MAX;

/// A part of the store of a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Span {
    from: u32,
    len: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Meaning {
    variable: bool,
    /// How many labels there were when the symbol was declared.
    born: Label,
    /// The statement that gives a variable its type for the rest of the text, if there is one.
    typed: Label,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// "This variable stands for something of this kind."
    Typing {
        kind: Symbol,
        variable: Symbol,
    },
    /// Something given, for the rule it belongs to.
    Given(Span),
    Rule(Rule),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rule {
    /// Whether it came with a proof. An axiom, a definition and a rule of grammar do not.
    proved: bool,
    variables: Span,
    /// Three numbers for each: its label, and its part of the store.
    given: Span,
    show: Span,
    apart: Span,
}

/// Everything about one rule, with places to fill in where it has variables.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    store: &'a [u32],
    rule: &'a Rule,
}

impl<'a> Frame<'a> {
    fn part(&self, span: Span) -> &'a [u32] {
        &self.store[span.from as usize..(span.from + span.len) as usize]
    }

    /// The typing statements of its variables, in the order a proof has to give their values.
    pub fn variables(&self) -> &'a [Label] {
        self.part(self.rule.variables)
    }

    pub fn given_labels(&self) -> impl Iterator<Item = Label> + 'a {
        self.part(self.rule.given).chunks_exact(3).map(|one| one[0])
    }

    pub fn given(&self) -> impl ExactSizeIterator<Item = &'a [u32]> + 'a {
        let this = *self;
        let parts = self.part(self.rule.given).chunks_exact(3);
        parts.map(move |one| {
            this.part(Span {
                from: one[1],
                len: one[2],
            })
        })
    }

    pub fn show(&self) -> &'a [u32] {
        self.part(self.rule.show)
    }

    /// Pairs of its variables whose values may share no variable.
    pub fn apart(&self) -> impl ExactSizeIterator<Item = (u32, u32)> + 'a {
        let pairs = self.part(self.rule.apart).chunks_exact(2);
        pairs.map(|pair| (pair[0], pair[1]))
    }

    pub fn proved(&self) -> bool {
        self.rule.proved
    }

    /// How many things a proof has to put on the stack before it uses this rule.
    pub fn needs(&self) -> usize {
        (self.rule.variables.len + self.rule.given.len / 3) as usize
    }
}

/// A statement to add, in symbols.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Statement {
    /// The typing statements of all its variables, rising.
    pub variables: Vec<Label>,
    pub given: Vec<Vec<Symbol>>,
    pub show: Vec<Symbol>,
    /// Pairs of variables, the smaller first, rising.
    pub apart: Vec<(Symbol, Symbol)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Layer {
    symbols: Names,
    meanings: Vec<Meaning>,
    labels: Names,
    entries: Vec<Entry>,
    store: Vec<u32>,
}

impl Layer {
    fn keep(&mut self, items: impl IntoIterator<Item = u32>) -> Span {
        let from = self.store.len() as u32;
        self.store.extend(items);
        Span {
            from,
            len: self.store.len() as u32 - from,
        }
    }

    /// Bytes held, about.
    pub fn size(&self) -> usize {
        self.store.len() * 4
            + self.entries.len() * std::mem::size_of::<Entry>()
            + self.meanings.len() * std::mem::size_of::<Meaning>()
            + (self.labels.len() as usize) * 32
    }

    pub fn rules(&self) -> usize {
        let rule = |entry: &&Entry| matches!(entry, Entry::Rule(_));
        self.entries.iter().filter(rule).count()
    }
}

/// See the top of this file.
#[derive(Debug, Clone, Default)]
pub struct Theory<'a> {
    base: Option<&'a Layer>,
    /// Statements of the library with a number below this can be used.
    seen: Label,
    own: Layer,
}

/// Why a name cannot be used, or that it can.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    No,
    Visible,
    /// In the part of the library that this game hides.
    Hidden,
}

impl<'a> Theory<'a> {
    pub fn on(base: &'a Layer) -> Self {
        Self {
            base: Some(base),
            seen: base.labels.len(),
            own: Layer::default(),
        }
    }

    /// Hide everything in the library after this label.
    pub fn hide_after(&mut self, label: Label) {
        self.seen = self.seen.min(label + 1);
    }

    pub fn into_layer(self) -> Layer {
        self.own
    }

    pub fn own(&self) -> &Layer {
        &self.own
    }

    /// The first number of a symbol in the upper layer.
    pub fn first_symbol(&self) -> Symbol {
        self.base.map_or(0, |base| base.symbols.len())
    }

    /// The first number of a statement in the upper layer.
    pub fn first_label(&self) -> Label {
        self.base.map_or(0, |base| base.labels.len())
    }

    /// One more than the largest number of a symbol.
    pub fn symbols(&self) -> u32 {
        self.first_symbol() + self.own.symbols.len()
    }

    /// One more than the largest number of a statement.
    pub fn labels(&self) -> Label {
        self.first_label() + self.own.labels.len()
    }

    fn meaning(&self, symbol: Symbol) -> &Meaning {
        let base = self.first_symbol();
        match self.base {
            Some(layer) if symbol < base => &layer.meanings[symbol as usize],
            _ => &self.own.meanings[(symbol - base) as usize],
        }
    }

    fn entry(&self, label: Label) -> (&Layer, &Entry) {
        let base = self.first_label();
        let (layer, at) = match self.base {
            Some(layer) if label < base => (layer, label),
            _ => (&self.own, label - base),
        };
        (layer, &layer.entries[at as usize])
    }

    pub fn symbol_name(&self, symbol: Symbol) -> &str {
        let base = self.first_symbol();
        match self.base {
            Some(layer) if symbol < base => layer.symbols.name(symbol),
            _ => self.own.symbols.name(symbol - base),
        }
    }

    pub fn label_name(&self, label: Label) -> &str {
        let base = self.first_label();
        match self.base {
            Some(layer) if label < base => layer.labels.name(label),
            _ => self.own.labels.name(label - base),
        }
    }

    /// Any symbol of that name, and whether it can be used here.
    pub fn look_symbol(&self, name: &str) -> Option<(Symbol, bool)> {
        if let Some(symbol) = self.base.and_then(|base| base.symbols.find(name)) {
            // Declared before the first hidden statement was.
            return Some((symbol, self.meaning(symbol).born < self.seen));
        }
        let own = self.own.symbols.find(name)?;
        Some((self.first_symbol() + own, true))
    }

    pub fn symbol(&self, name: &str) -> Option<Symbol> {
        self.look_symbol(name)
            .filter(|(_, seen)| *seen)
            .map(|(symbol, _)| symbol)
    }

    pub fn is_variable(&self, symbol: Symbol) -> bool {
        self.meaning(symbol).variable
    }

    /// The statement that gives a variable its type here.
    pub fn typing(&self, variable: Symbol) -> Option<Label> {
        let typed = self.meaning(variable).typed;
        (typed != NONE && self.usable(typed)).then_some(typed)
    }

    /// The type and the variable, for a typing statement.
    pub fn typed(&self, label: Label) -> Option<(Symbol, Symbol)> {
        match self.entry(label).1 {
            Entry::Typing { kind, variable } => Some((*kind, *variable)),
            _ => None,
        }
    }

    pub fn frame(&self, label: Label) -> Option<Frame<'_>> {
        match self.entry(label) {
            (layer, Entry::Rule(rule)) => Some(Frame {
                store: &layer.store,
                rule,
            }),
            _ => None,
        }
    }

    /// Something given, in symbols.
    pub fn given(&self, label: Label) -> Option<&[Symbol]> {
        match self.entry(label) {
            (layer, Entry::Given(span)) => {
                Some(&layer.store[span.from as usize..(span.from + span.len) as usize])
            }
            _ => None,
        }
    }

    fn usable(&self, label: Label) -> bool {
        label < self.seen || label >= self.first_label()
    }

    /// Any statement of that name, and whether it can be used here.
    pub fn look_label(&self, name: &str) -> Option<(Label, bool)> {
        if let Some(label) = self.base.and_then(|base| base.labels.find(name)) {
            return Some((label, self.usable(label)));
        }
        let own = self.own.labels.find(name)?;
        Some((self.first_label() + own, true))
    }

    pub fn label(&self, name: &str) -> Option<Label> {
        self.look_label(name)
            .filter(|(_, seen)| *seen)
            .map(|(label, _)| label)
    }

    /// Whether a new statement or symbol could have this name.
    pub fn taken(&self, name: &str) -> Taken {
        match self.look_label(name).or_else(|| self.look_symbol(name)) {
            None => Taken::No,
            Some((_, true)) => Taken::Visible,
            Some((_, false)) => Taken::Hidden,
        }
    }

    /// The numbers of all rules that can be used here, in the order they were said.
    pub fn rules(&self) -> impl DoubleEndedIterator<Item = Label> + '_ {
        let all = (0..self.seen).chain(self.first_label()..self.labels());
        all.filter(|label| matches!(self.entry(*label).1, Entry::Rule(_)))
    }

    // From here on, statements are added to the upper layer.

    /// The caller has checked the name. A variable that was declared in an earlier, closed part keeps its number.
    pub fn add_symbol(&mut self, name: &str, variable: bool) -> Symbol {
        let number = self.own.symbols.add(name);
        if number as usize == self.own.meanings.len() {
            self.own.meanings.push(Meaning {
                variable,
                born: self.own.labels.len(),
                typed: NONE,
            });
        }
        self.first_symbol() + number
    }

    fn add(&mut self, name: &str, entry: Entry) -> Label {
        let number = self.own.labels.add(name);
        debug_assert_eq!(number as usize, self.own.entries.len());
        self.own.entries.push(entry);
        self.first_label() + number
    }

    /// `lasting` when the type holds for the rest of the text.
    pub fn add_typing(
        &mut self,
        name: &str,
        kind: Symbol,
        variable: Symbol,
        lasting: bool,
    ) -> Label {
        let label = self.add(name, Entry::Typing { kind, variable });
        let base = self.first_symbol();
        if lasting && variable >= base {
            self.own.meanings[(variable - base) as usize].typed = label;
        }
        label
    }

    pub fn add_given(&mut self, name: &str, show: &[Symbol]) -> Label {
        let span = self.own.keep(show.iter().copied());
        self.add(name, Entry::Given(span))
    }

    /// `labels` are the names of what is given, if they have any.
    pub fn add_rule(
        &mut self,
        name: &str,
        statement: &Statement,
        labels: &[Label],
        proved: bool,
    ) -> Label {
        let slots = self.slots(&statement.variables);
        let fill = |symbol: &Symbol| match slots.binary_search_by_key(symbol, |slot| slot.0) {
            Ok(at) => SLOT | slots[at].1,
            Err(_) => *symbol,
        };
        let variables = self.own.keep(statement.variables.iter().copied());
        let mut given = Vec::with_capacity(statement.given.len() * 3);
        for (i, one) in statement.given.iter().enumerate() {
            let span = self.own.keep(one.iter().map(fill));
            given.extend([labels.get(i).copied().unwrap_or(NONE), span.from, span.len]);
        }
        let given = self.own.keep(given);
        let show = self.own.keep(statement.show.iter().map(fill));
        let mut apart: Vec<[u32; 2]> = statement
            .apart
            .iter()
            .map(|(a, b)| (fill(a) & !SLOT, fill(b) & !SLOT))
            .map(|(a, b)| [a.min(b), a.max(b)])
            .collect();
        apart.sort_unstable();
        apart.dedup();
        let apart = self.own.keep(apart.into_iter().flatten());
        self.add(
            name,
            Entry::Rule(Rule {
                proved,
                variables,
                given,
                show,
                apart,
            }),
        )
    }

    /// The variables of these typing statements with their places, sorted by variable.
    fn slots(&self, variables: &[Label]) -> Vec<(Symbol, u32)> {
        let variable = |label: &Label| self.typed(*label).map_or(NONE, |(_, variable)| variable);
        let mut slots: Vec<(Symbol, u32)> = variables.iter().map(variable).zip(0..).collect();
        slots.sort_unstable();
        slots
    }

    /// A rule as it was said, in symbols.
    pub fn statement(&self, label: Label) -> Option<Statement> {
        let frame = self.frame(label)?;
        let names: Vec<Symbol> = frame
            .variables()
            .iter()
            .filter_map(|label| self.typed(*label).map(|(_, variable)| variable))
            .collect();
        let read = |code: &[u32]| -> Vec<Symbol> {
            code.iter()
                .map(|one| {
                    if one & SLOT == 0 {
                        *one
                    } else {
                        names[(one & !SLOT) as usize]
                    }
                })
                .collect()
        };
        let mut apart: Vec<(Symbol, Symbol)> = frame
            .apart()
            .map(|(a, b)| (names[a as usize], names[b as usize]))
            .map(|(a, b)| (a.min(b), a.max(b)))
            .collect();
        apart.sort_unstable();
        Some(Statement {
            variables: frame.variables().to_vec(),
            given: frame.given().map(read).collect(),
            show: read(frame.show()),
            apart,
        })
    }

    /// Symbols as text, with one space between them.
    pub fn write(&self, symbols: &[Symbol]) -> String {
        let names: Vec<&str> = symbols.iter().map(|s| self.symbol_name(*s)).collect();
        names.join(" ")
    }

    /// At most about `most` characters, for messages.
    pub fn brief(&self, symbols: &[Symbol], most: usize) -> String {
        let mut out = String::new();
        for (i, symbol) in symbols.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            if out.len() >= most {
                out.push_str(&format!("... ({} symbols)", symbols.len()));
                break;
            }
            out.push_str(self.symbol_name(*symbol));
        }
        out
    }
}
