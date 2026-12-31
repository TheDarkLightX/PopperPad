//! The settings of a proof game, its answers, and what an answer is worth.

use super::checker::{Apart, Checker, Scope, Step, MOST_WORK};
use super::grammar::Grammar;
use super::library::{self, LIBRARY};
use super::reader::{is_name, unknown, Event, Reader, Style};
use super::theory::{Label, Statement, Symbol, Taken, Theory, SLOT};
use crate::read::items;
use popperpad_commons::value::{bad, text, Fields};
use popperpad_core::{object, Json, Result};

/// The constant that begins every statement which is claimed to be true.
pub const SHOWS: &str = "|-";
/// The kind of thing that stands after it.
const FORMULA: &str = "wff";
/// The settings travel in a game line of 16 KiB.
pub const MOST_MORE: usize = 12_000;
pub const MOST_GOALS: usize = 200;
const MOST_GIVEN: usize = 64;
/// Characters of one statement. The longest in the library has about 2,000.
const MOST_STATEMENT: usize = 8_000;
const MOST_PAIRS: usize = 2_000;
/// Lemmas in an answer. The size of an answer allows about this many.
const MOST_LEMMAS: usize = 4_000;

/// Something to prove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    pub name: String,
    pub statement: Statement,
}

/// The settings, read and found to make sense.
pub struct Game {
    pub theory: Theory<'static>,
    /// What the host takes for granted beyond the library.
    pub axioms: Vec<Label>,
    pub goals: Vec<Goal>,
    pub beat: u64,
    pub upto: String,
    pub more: String,
}

/// An answer that was checked.
pub struct Judged {
    /// Which goals it proves, in the order of the answer.
    pub proved: Vec<usize>,
    pub lemmas: usize,
    pub steps: usize,
    /// Every statement its proofs use directly, each once, rising.
    pub used: Vec<Label>,
    /// Earlier goals that a piece of a plan takes from others.
    pub borrowed: Vec<Label>,
}

impl Game {
    pub fn read(params: &Json) -> Result<Self> {
        let names = ["library", "upto", "more", "goals", "beat"];
        let fields = Fields::of(params, &names, "proof game")?;
        if fields.at("library").as_str() != Some(LIBRARY) {
            return bad(format!(
                "this version has the library {LIBRARY} and no other"
            ));
        }
        let upto = text(fields.at("upto"), 0, 64)?;
        let more = text(fields.at("more"), 0, MOST_MORE)?;
        let theory = extend(start(&upto)?, &more)?;
        let axioms: Vec<Label> = theory
            .rules()
            .filter(|label| *label >= theory.first_label())
            .collect();
        let grammar = Formulas::of(&theory)?;
        for axiom in &axioms {
            grammar.axiom(&theory, *axiom)?;
        }
        let list = items(fields.at("goals"), 1..=MOST_GOALS)?;
        let mut goals: Vec<Goal> = Vec::with_capacity(list.len());
        for goal in list {
            let goal = read_goal(&theory, &grammar, &goals, goal)?;
            goals.push(goal);
        }
        let beat = fields.uint("beat")?;
        if beat >= goals.len() as u64 {
            return bad(
                "nobody can prove more goals than there are, so the number to beat is below that",
            );
        }
        Ok(Self {
            theory,
            axioms,
            goals,
            beat,
            upto,
            more,
        })
    }

    /// Whether the second goal says that the first is wrong, or the other way round.
    pub fn is_claim_and_denial(&self) -> bool {
        let [claim, denial] = &self.goals[..] else {
            return false;
        };
        let (claim, denial) = (&claim.statement, &denial.statement);
        let denies = |a: &Statement, b: &Statement| {
            let rest = b.show.get(1..).unwrap_or_default();
            let not = rest.first().map(|s| self.theory.symbol_name(*s));
            not == Some("-.") && rest[1..] == a.show[1..]
        };
        claim.given == denial.given
            && claim.apart == denial.apart
            && (denies(claim, denial) || denies(denial, claim))
    }

    /// Check an answer. For a piece of a plan, the goals before it can be used without proof: they are the pieces of
    /// others.
    pub fn judge(&mut self, piece: Option<usize>, answer: &Json) -> Result<Judged> {
        let fields = Fields::of(answer, &["lemmas", "proofs"], "answer")?;
        let mut borrowed = Vec::new();
        if let Some(piece) = piece {
            if piece >= self.goals.len() {
                return bad("there is no such piece");
            }
            for goal in &self.goals[..piece] {
                borrowed.push(
                    self.theory
                        .add_rule(&goal.name, &goal.statement, &[], false),
                );
            }
        }
        let mut judge = Judge {
            checker: Checker::default(),
            used: vec![false; self.theory.labels() as usize],
            steps: 0,
        };
        let lemmas = items(fields.at("lemmas"), 0..=MOST_LEMMAS)?;
        for lemma in lemmas {
            self.lemma(&mut judge, lemma)?;
        }
        let proofs = items(fields.at("proofs"), 1..=self.goals.len())?;
        let mut proved = Vec::with_capacity(proofs.len());
        for proof in proofs {
            let [number, proof] = items(proof, 2..=2)? else {
                return bad("a proof of a goal is its number and the proof");
            };
            let number = number.as_u64().and_then(|n| usize::try_from(n).ok());
            let Some(number) = number.filter(|n| *n < self.goals.len()) else {
                return bad("a proof names a goal by its number, from 0");
            };
            if proved.contains(&number) {
                return bad(format!("goal {number} is proved twice in this answer"));
            }
            if piece.is_some_and(|piece| piece != number) {
                return bad("this answer proves the goal of another piece");
            }
            let Goal { name, statement } = &self.goals[number];
            judge.prove(&self.theory, name, statement, proof)?;
            self.theory.add_rule(name, statement, &[], true);
            proved.push(number);
        }
        let used = (0_u32..).zip(judge.used).filter(|(_, used)| *used);
        Ok(Judged {
            proved,
            lemmas: lemmas.len(),
            steps: judge.steps,
            used: used.map(|(label, _)| label).collect(),
            borrowed,
        })
    }

    fn lemma(&mut self, judge: &mut Judge, lemma: &Json) -> Result<()> {
        let names = ["name", "given", "show", "apart", "proof"];
        let fields = Fields::of(lemma, &names, "lemma")?;
        let name = new_name(&self.theory, &self.goals, fields.at("name"))?;
        let statement = read_statement(
            &self.theory,
            fields.at("given"),
            fields.at("show"),
            fields.at("apart"),
        )
        .or_else(|error| bad(format!("lemma {name}: {error}")))?;
        judge.prove(&self.theory, &name, &statement, fields.at("proof"))?;
        self.theory.add_rule(&name, &statement, &[], true);
        Ok(())
    }
}

/// The library, as far as it can be used.
pub fn start(upto: &str) -> Result<Theory<'static>> {
    let mut theory = Theory::on(library::layer());
    if !upto.is_empty() {
        match theory.label(upto) {
            Some(label) if theory.frame(label).is_some() => theory.hide_after(label),
            _ => return bad(format!("the library has no axiom or theorem called {upto}")),
        }
    }
    Ok(theory)
}

/// Add what the host takes for granted.
pub fn extend<'b>(theory: Theory<'b>, more: &str) -> Result<Theory<'b>> {
    let mut reader = Reader::new(theory, more, Style::Axioms);
    loop {
        match reader.next_event() {
            Ok(None) => return Ok(reader.theory),
            Ok(Some(Event::Rule(_))) => {}
            Ok(Some(Event::Theorem(_))) => return bad("only axioms can be added"),
            Err(error) => return bad(format!("in what the host adds, {error}")),
        }
    }
}

/// The grammar of a theory with the two words it needs.
pub struct Formulas {
    pub grammar: Grammar,
    pub shows: Symbol,
    pub formula: Symbol,
}

impl Formulas {
    pub fn of(theory: &Theory) -> Result<Self> {
        let (Some(shows), Some(formula)) = (theory.symbol(SHOWS), theory.symbol(FORMULA)) else {
            return bad("this part of the library has no formulas yet");
        };
        Ok(Self {
            grammar: Grammar::of(theory, shows),
            shows,
            formula,
        })
    }

    /// The parts of a statement after `|-`.
    pub fn parse(
        &self,
        theory: &Theory,
        symbols: &[Symbol],
    ) -> Result<std::sync::Arc<super::grammar::Tree>> {
        match symbols {
            [first, rest @ ..] if *first == self.shows => {
                self.grammar.parse(theory, self.formula, rest)
            }
            _ => bad(format!("a statement begins with {SHOWS}")),
        }
    }

    /// An axiom of the host has to make sense. A new way to write something is free, it is what makes sense.
    fn axiom(&self, theory: &Theory, label: Label) -> Result<()> {
        let Some(statement) = theory.statement(label) else {
            return Ok(());
        };
        if statement.show.first() != Some(&self.shows) {
            return Ok(());
        }
        for one in statement.given.iter().chain([&statement.show]) {
            // Its variables may have types only inside a part of the text, which the grammar does not see.
            let lasting = |v: &Symbol| !theory.is_variable(*v) || theory.typing(*v).is_some();
            if !one.iter().all(lasting) {
                return bad(format!(
                    "{}: declare the variables of an axiom outside of ${{ and $}}",
                    theory.label_name(label)
                ));
            }
            self.parse(theory, one)
                .or_else(|error| bad(format!("{}: {error}", theory.label_name(label))))?;
        }
        Ok(())
    }
}

fn read_goal(theory: &Theory, grammar: &Formulas, before: &[Goal], goal: &Json) -> Result<Goal> {
    let fields = Fields::of(goal, &["name", "given", "show", "apart"], "goal")?;
    let name = new_name(theory, before, fields.at("name"))?;
    let read = || -> Result<Statement> {
        let statement = read_statement(
            theory,
            fields.at("given"),
            fields.at("show"),
            fields.at("apart"),
        )?;
        for one in statement.given.iter().chain([&statement.show]) {
            grammar.parse(theory, one)?;
        }
        if let Some(label) = same_rule(theory, &statement) {
            return bad(format!(
                "this is known already: it is {} of the library or of the host",
                theory.label_name(label)
            ));
        }
        Ok(statement)
    };
    let statement = read().or_else(|error| bad(format!("goal {name}: {error}")))?;
    if let Some(other) = before.iter().find(|other| other.statement == statement) {
        return bad(format!("goal {name} says the same as goal {}", other.name));
    }
    Ok(Goal { name, statement })
}

/// A name that nothing has yet, not even in the hidden part of the library.
fn new_name(theory: &Theory, goals: &[Goal], name: &Json) -> Result<String> {
    let name = text(name, 1, 64)?;
    if !is_name(&name) {
        return bad("a name has letters, digits, dots, dashes and underscores, at most 64");
    }
    if theory.taken(&name) != Taken::No || goals.iter().any(|goal| goal.name == name) {
        return bad(format!("the name {name} is in use already"));
    }
    Ok(name)
}

/// A statement of strangers: symbols that exist, with one space between them, and variables that have a type.
pub fn read_statement(
    theory: &Theory,
    given: &Json,
    show: &Json,
    apart: &Json,
) -> Result<Statement> {
    let one = |value: &Json| -> Result<Vec<Symbol>> {
        read_symbols(theory, &text(value, 1, MOST_STATEMENT)?)
    };
    let given: Vec<Vec<Symbol>> = items(given, 0..=MOST_GIVEN)?
        .iter()
        .map(one)
        .collect::<Result<_>>()?;
    let show = one(show)?;
    let mut variables: Vec<Symbol> = given
        .iter()
        .flatten()
        .chain(&show)
        .copied()
        .filter(|symbol| theory.is_variable(*symbol))
        .collect();
    variables.sort_unstable();
    variables.dedup();
    let apart = read_pairs(theory, &variables, apart)?;
    let mut typings: Vec<Label> = variables.iter().filter_map(|v| theory.typing(*v)).collect();
    typings.sort_unstable();
    Ok(Statement {
        variables: typings,
        given,
        show,
        apart,
    })
}

fn read_symbols(theory: &Theory, text: &str) -> Result<Vec<Symbol>> {
    let mut out = Vec::new();
    for word in text.split(' ') {
        let Some(symbol) = theory.symbol(word) else {
            return bad(unknown(theory, word));
        };
        if theory.is_variable(symbol) && theory.typing(symbol).is_none() {
            return bad(format!("the variable {word} has no type here"));
        }
        out.push(symbol);
    }
    if theory.symbol(SHOWS) != out.first().copied() {
        return bad(format!("a statement begins with {SHOWS}"));
    }
    Ok(out)
}

fn read_pairs(
    theory: &Theory,
    variables: &[Symbol],
    apart: &Json,
) -> Result<Vec<(Symbol, Symbol)>> {
    let mut pairs = Vec::new();
    for pair in items(apart, 0..=MOST_PAIRS)? {
        let mut both = [0; 2];
        for (place, name) in both.iter_mut().zip(items(pair, 2..=2)?) {
            let name = text(name, 1, 64)?;
            let symbol = theory.symbol(&name);
            match symbol.filter(|symbol| variables.binary_search(symbol).is_ok()) {
                Some(symbol) => *place = symbol,
                None => {
                    return bad(format!(
                        "{name} is to be kept apart, but it is no variable of the statement"
                    ))
                }
            }
        }
        if both[0] == both[1] {
            return bad("a variable cannot be kept apart from itself");
        }
        pairs.push((both[0].min(both[1]), both[0].max(both[1])));
    }
    pairs.sort_unstable();
    if pairs.windows(2).any(|two| two[0] == two[1]) {
        return bad("a pair of variables to keep apart is there twice");
    }
    Ok(pairs)
}

struct Judge {
    checker: Checker,
    used: Vec<bool>,
    steps: usize,
}

impl Judge {
    fn prove(
        &mut self,
        theory: &Theory,
        name: &str,
        claim: &Statement,
        proof: &Json,
    ) -> Result<()> {
        let Some(proof) = proof.as_str() else {
            return bad(format!("{name}: a proof is text"));
        };
        let steps = read_proof(theory, claim, proof)
            .or_else(|error| bad(format!("the proof of {name}: {error}")))?;
        let apart = Apart {
            pairs: &claim.apart,
            inner: true,
        };
        self.checker
            .check(theory, claim, apart, &steps, MOST_WORK)
            .or_else(|error| bad(format!("the proof of {name}: {error}")))?;
        self.used.resize(theory.labels() as usize, false);
        for step in &steps {
            if let Step::Use(label) = step {
                self.used[*label as usize] |= theory.frame(*label).is_some();
            }
        }
        self.steps += steps.iter().filter(|step| **step != Step::Save).count();
        Ok(())
    }
}

/// A proof in the one form of answers: `( names ) LETTERS` with one space between the parts.
fn read_proof(theory: &Theory, claim: &Statement, proof: &str) -> Result<Vec<Step>> {
    let parts: Vec<&str> = proof.split(' ').collect();
    let ["(", names @ .., ")", letters] = &parts[..] else {
        return bad("a proof is written as \"( names ) LETTERS\", with single spaces");
    };
    let scope = Scope {
        theory,
        local: &[],
        given: &[],
    };
    scope.compressed(claim, names, &[letters])
}

/// A rule that says the same, up to the names of variables, from no more than what is given here.
fn same_rule(theory: &Theory, goal: &Statement) -> Option<Label> {
    let kinds: Vec<(Symbol, Symbol)> = goal
        .variables
        .iter()
        .filter_map(|typing| theory.typed(*typing))
        .collect();
    let kind_of = |variable: Symbol| kinds.iter().find(|(_, v)| *v == variable).map(|k| k.0);
    theory.rules().find(|label| {
        let Some(frame) = theory.frame(*label) else {
            return false;
        };
        if frame.show().len() != goal.show.len() || frame.given().len() > goal.given.len() {
            return false;
        }
        let mut names: Vec<Option<Symbol>> = vec![None; frame.variables().len()];
        let mut fits = |code: &[u32], symbols: &[Symbol]| {
            code.len() == symbols.len()
                && code.iter().zip(symbols).all(|(code, symbol)| {
                    if code & SLOT == 0 {
                        return code == symbol;
                    }
                    let at = (code & !SLOT) as usize;
                    let kind = theory.typed(frame.variables()[at]).map(|(kind, _)| kind);
                    match names[at] {
                        Some(name) => name == *symbol,
                        None if kind == kind_of(*symbol) && !names.contains(&Some(*symbol)) => {
                            names[at] = Some(*symbol);
                            true
                        }
                        None => false,
                    }
                })
        };
        if !fits(frame.show(), &goal.show) {
            return false;
        }
        // The first way to match what is given is good enough: this only spares people a needless game.
        let given = frame
            .given()
            .all(|code| goal.given.iter().any(|one| fits(code, one)));
        given
            && frame
                .apart()
                .all(|(a, b)| match (names[a as usize], names[b as usize]) {
                    (Some(a), Some(b)) => goal.apart.contains(&(a.min(b), a.max(b))),
                    _ => true,
                })
    })
}

/// A statement as the settings and answers write it.
pub fn write_statement(theory: &Theory, name: &str, statement: &Statement) -> Json {
    let given: Vec<Json> = statement
        .given
        .iter()
        .map(|one| Json::from(theory.write(one)))
        .collect();
    let pair = |(a, b): &(Symbol, Symbol)| {
        Json::Array(vec![
            Json::from(theory.symbol_name(*a)),
            Json::from(theory.symbol_name(*b)),
        ])
    };
    object! {
        "name" => name, "given" => given, "show" => theory.write(&statement.show),
        "apart" => statement.apart.iter().map(pair).collect::<Vec<Json>>(),
    }
}
