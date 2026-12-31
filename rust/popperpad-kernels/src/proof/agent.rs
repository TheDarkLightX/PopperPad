//! For programs that look for proofs: the goals as ordinary Metamath text, Metamath text back into an answer, and a way
//! to search the library.

use super::checker::{Apart, Checker, Scope, MOST_WORK};
use super::game::{self, write_statement, Game, Goal};
use super::library::{is_axiom, LIBRARY};
use super::reader::{Event, Reader, Style, Theorem};
use super::theory::{Label, Statement, Symbol, Theory};
use super::weave::Weave;
use popperpad_commons::value::{bad, Fields};
use popperpad_core::{object, Json, Result};

/// Text of a program. An answer is at most 256 KiB, and the long way of writing a proof takes more.
const MOST_TEXT: usize = 8 << 20;

/// The goals as Metamath text to start from. For a piece of a plan, the goals before it stand there as axioms.
pub fn to_mm(params: &Json, shard: Option<u64>) -> Result<String> {
    let game = Game::read(params)?;
    let mut out = format!(
        "$( Goals to prove. This text goes on after the statements of {LIBRARY}{}.\n   Put a proof in the place of every \
         question mark you can. Lemmas of your own go before the goal that\n   needs them, with new names. New axioms, \
         symbols and variables are not accepted. A goal that keeps\n   its question mark counts as not proved. $)\n",
        if game.upto.is_empty() {
            String::new()
        } else {
            format!(",\n   and nothing after {} can be used", game.upto)
        }
    );
    if !game.more.is_empty() {
        out += &format!(
            "\n$( The host takes this for granted beyond the library. $)\n{}\n",
            game.more.trim_end()
        );
    }
    let piece = piece(&game, shard)?;
    for (number, goal) in game.goals.iter().enumerate() {
        let (remark, end) = match piece {
            Some(piece) if number > piece => break,
            Some(piece) if number < piece => (
                "This is the piece of somebody else. Use it as if it were proved.".to_owned(),
                "$a",
            ),
            _ => (
                format!("Goal {number} of {}, from 0.", game.goals.len()),
                "$p",
            ),
        };
        out += &format!("\n$( {remark} $)\n");
        out += &block(&game.theory, &goal.name, &goal.statement, &[], end);
    }
    Ok(out)
}

fn piece(game: &Game, shard: Option<u64>) -> Result<Option<usize>> {
    match shard.map(usize::try_from) {
        None => Ok(None),
        Some(Ok(piece)) if piece < game.goals.len() => Ok(Some(piece)),
        Some(_) => bad("there is no such piece"),
    }
}

/// A statement as Metamath text. `labels` are the names of what is given, if they are known.
fn block(
    theory: &Theory,
    name: &str,
    statement: &Statement,
    labels: &[Label],
    kind: &str,
) -> String {
    let mut inner = String::new();
    for (a, b) in &statement.apart {
        let (a, b) = (theory.symbol_name(*a), theory.symbol_name(*b));
        inner += &format!("  $d {a} {b} $.\n");
    }
    for (i, given) in statement.given.iter().enumerate() {
        let label = labels.get(i).map(|label| theory.label_name(*label));
        let label = label.map_or_else(|| format!("{name}.{}", i + 1), str::to_owned);
        inner += &format!("  {label} $e {} $.\n", theory.write(given));
    }
    let end = if kind == "$p" { "$= ? $." } else { "$." };
    let show = format!("{name} {kind} {} {end}\n", theory.write(&statement.show));
    if inner.is_empty() {
        show
    } else {
        format!("${{\n{inner}  {show}$}}\n")
    }
}

/// Turn Metamath text with proofs into an answer. Statements with the name of a goal prove that goal, all others are
/// lemmas. Proofs may be written the long or the short way. The answer is checked before it is returned.
pub fn from_mm(params: &Json, shard: Option<u64>, text: &str) -> Result<Json> {
    if text.len() > MOST_TEXT || !text.is_ascii() {
        return bad("this text is too long or has letters that Metamath does not know");
    }
    let mut game = Game::read(params)?;
    let piece = piece(&game, shard)?;
    for goal in &game.goals[..piece.unwrap_or(0)] {
        game.theory
            .add_rule(&goal.name, &goal.statement, &[], false);
    }
    let mut writer = Writer {
        goals: &game.goals,
        piece,
        checker: Checker::default(),
        lemmas: Vec::new(),
        proofs: Vec::new(),
    };
    let mut reader = Reader::new(game.theory.clone(), text, Style::Proofs);
    while let Some(event) = reader.next_event()? {
        if let Event::Theorem(theorem) = event {
            let done = writer.theorem(&reader, &theorem);
            if done.or_else(|error| reader.wrong(format!("{}: {error}", theorem.name)))? {
                reader.add(&theorem);
            }
        }
    }
    if writer.proofs.is_empty() {
        return bad(format!(
            "this text proves no goal. The goals are called {}",
            names(&game.goals)
        ));
    }
    let answer = object! {"lemmas" => writer.lemmas, "proofs" => writer.proofs};
    let raw = crate::write_answer(&answer)?;
    Game::read(params)?.judge(piece, &answer)?;
    crate::read_answer(&raw)
}

fn names(goals: &[Goal]) -> String {
    let names: Vec<&str> = goals.iter().map(|goal| goal.name.as_str()).collect();
    names.join(", ")
}

struct Writer<'a> {
    goals: &'a [Goal],
    piece: Option<usize>,
    checker: Checker,
    lemmas: Vec<Json>,
    proofs: Vec<Json>,
}

impl Writer<'_> {
    /// Whether the theorem is proved, so that later ones can use it.
    fn theorem(&mut self, reader: &Reader, theorem: &Theorem) -> Result<bool> {
        let theory = &reader.theory;
        let number = self.goals.iter().position(|goal| goal.name == theorem.name);
        if theorem.proof == ["?"] && number.is_some() {
            return Ok(false);
        }
        let claim = match number {
            Some(number) => {
                if self.piece.is_some_and(|piece| piece != number) {
                    return bad("this goal is not your piece");
                }
                same_goal(theory, &self.goals[number].statement, theorem)?;
                &self.goals[number].statement
            }
            None if !self.proofs.is_empty() && self.uses_goal(theorem) => {
                return bad(
                    "a lemma cannot use a goal, because the lemmas of an answer come first. Give the proof of that goal \
                     to a lemma with another name, and use the lemma in both places",
                );
            }
            None => &theorem.statement,
        };
        let scope = Scope {
            theory,
            local: reader.local(),
            given: &theorem.labels,
        };
        let steps = scope.read(&theorem.statement, &theorem.proof)?;
        let apart = Apart {
            pairs: &claim.apart,
            inner: true,
        };
        self.checker
            .check(theory, claim, apart, &steps, MOST_WORK)?;
        let mut weave = Weave::default();
        let root = weave.read(theory, &steps)?;
        let proof = weave.write(theory, claim, root);
        match number {
            Some(number) => self.proofs.push(Json::Array(vec![
                Json::from(number as u64),
                Json::from(proof),
            ])),
            None => {
                let Json::Object(mut lemma) = write_statement(theory, theorem.name, claim) else {
                    return bad("a lemma is a record");
                };
                lemma.insert("proof".into(), Json::from(proof));
                self.lemmas.push(Json::Object(lemma));
            }
        }
        Ok(true)
    }

    /// Whether a proof uses a goal that this text proves itself.
    fn uses_goal(&self, theorem: &Theorem) -> bool {
        let mut goals = self.goals.iter().skip(self.piece.unwrap_or(0));
        goals.any(|goal| theorem.proof.contains(&goal.name.as_str()))
    }
}

/// The text has to say the same about a goal as the game does. It may keep fewer variables apart.
fn same_goal(theory: &Theory, goal: &Statement, theorem: &Theorem) -> Result<()> {
    let own = &theorem.statement;
    if own.show != goal.show {
        return bad(format!(
            "the goal is \"{}\", and this text has \"{}\"",
            theory.brief(&goal.show, 600),
            theory.brief(&own.show, 600)
        ));
    }
    if own.given != goal.given {
        let given: Vec<String> = goal
            .given
            .iter()
            .map(|one| theory.brief(one, 300))
            .collect();
        return bad(format!(
            "the goal has these {} statements given, in this order: {}",
            given.len(),
            given.join(" ; ")
        ));
    }
    match own.apart.iter().find(|pair| !goal.apart.contains(pair)) {
        Some((a, b)) => bad(format!(
            "the goal does not allow you to keep {} and {} apart",
            theory.symbol_name(*a),
            theory.symbol_name(*b)
        )),
        None => Ok(()),
    }
}

/// A statement that can be used in a proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    /// `axiom`, `definition`, `grammar` or `theorem`.
    pub kind: &'static str,
    /// As Metamath text.
    pub text: String,
    /// What a proof has to put on the stack before it uses this, in this order: the values of these variables, then
    /// the proofs of what is given.
    pub needs: Vec<String>,
}

/// Search the library, as far as the settings show it, with what their host adds. The query is one of these:
/// a name, `syl`; a pattern of names with stars, `*imp*`; or symbols that stand together somewhere in a conclusion,
/// `( ? -> ? ) -> ?`, where a question mark is any run of symbols and a variable is any variable of its type.
/// Returns at most `most` statements, the shortest first.
pub fn lookup(params: Option<&Json>, query: &str, most: usize) -> Result<Vec<Known>> {
    let theory = match params {
        None => game::start("")?,
        Some(params) => {
            let names = ["library", "upto", "more", "goals", "beat"];
            let fields = Fields::of(params, &names, "proof game")?;
            let upto = fields.text("upto", 0, 64)?;
            game::extend(
                game::start(&upto)?,
                &fields.text("more", 0, game::MOST_MORE)?,
            )?
        }
    };
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<Label> = match words[..] {
        [] => {
            return bad("say what to look for: a name, a pattern of names with stars, or symbols")
        }
        [name]
            if theory
                .label(name)
                .is_some_and(|l| theory.frame(l).is_some()) =>
        {
            theory.label(name).into_iter().collect()
        }
        [pattern] if pattern.contains('*') && theory.symbol(pattern).is_none() => theory
            .rules()
            .filter(|label| fits(pattern, theory.label_name(*label)))
            .collect(),
        _ => by_symbols(&theory, &words)?,
    };
    found.sort_by_key(|label| (theory.frame(*label).map_or(0, |f| f.show().len()), *label));
    found.truncate(most);
    Ok(found.iter().map(|label| known(&theory, *label)).collect())
}

fn known(theory: &Theory, label: Label) -> Known {
    let name = theory.label_name(label).to_owned();
    let statement = theory.statement(label).unwrap_or_default();
    let labels: Vec<Label> = theory
        .frame(label)
        .map(|frame| frame.given_labels().collect())
        .unwrap_or_default();
    let shows = statement.show.first().map(|s| theory.symbol_name(*s));
    let proved = theory.frame(label).is_some_and(|frame| frame.proved());
    let kind = match shows {
        _ if proved => "theorem",
        Some(game::SHOWS) if is_axiom(theory, label) => "axiom",
        Some(game::SHOWS) => "definition",
        _ => "grammar",
    };
    let needs = statement.variables.iter().chain(&labels);
    let needs = needs
        .map(|label| theory.label_name(*label).to_owned())
        .collect();
    let text = block(theory, &name, &statement, &labels, "$a");
    let text = if proved {
        text.replacen(" $a ", " $p ", 1)
    } else {
        text
    };
    Known {
        name,
        kind,
        text,
        needs,
    }
}

/// Whether a name fits a pattern in which a star is any run of letters.
fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|first| name.strip_prefix(first)) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// A piece of a pattern of symbols.
#[derive(Clone, Copy)]
enum Want {
    Symbol(Symbol),
    /// Any variable of this type.
    Variable(Symbol),
    /// Any run of symbols.
    Run,
}

fn by_symbols(theory: &Theory, words: &[&str]) -> Result<Vec<Label>> {
    let kind = |symbol: Symbol| {
        theory
            .typing(symbol)
            .and_then(|typing| theory.typed(typing))
    };
    let mut wants = vec![Want::Run];
    for word in words {
        wants.push(match theory.symbol(word) {
            _ if *word == "?" => Want::Run,
            None => return bad(super::reader::unknown(theory, word)),
            Some(symbol) => match kind(symbol) {
                Some((kind, _)) => Want::Variable(kind),
                None => Want::Symbol(symbol),
            },
        });
    }
    wants.push(Want::Run);
    let matches = |label: &Label| {
        let Some(statement) = theory.statement(*label) else {
            return false;
        };
        let kinds: Vec<(Symbol, Symbol)> = statement
            .variables
            .iter()
            .filter_map(|typing| theory.typed(*typing))
            .collect();
        contains(&statement.show, &wants, &kinds)
    };
    Ok(theory.rules().filter(matches).collect())
}

/// Whether the symbols fit the pattern, by trying a run again one symbol longer whenever what follows does not fit.
fn contains(symbols: &[Symbol], wants: &[Want], kinds: &[(Symbol, Symbol)]) -> bool {
    let (mut at, mut want, mut back) = (0, 0, None);
    while at < symbols.len() {
        let fits = match wants.get(want) {
            Some(Want::Run) => {
                back = Some((at, want));
                want += 1;
                continue;
            }
            Some(Want::Symbol(symbol)) => symbols[at] == *symbol,
            Some(Want::Variable(kind)) => kinds.contains(&(*kind, symbols[at])),
            None => false,
        };
        if fits {
            at += 1;
            want += 1;
        } else if let Some((from, run)) = back {
            at = from + 1;
            back = Some((at, run));
            want = run + 1;
        } else {
            return false;
        }
    }
    wants[want..].iter().all(|want| matches!(want, Want::Run))
}
