//! Proofs in formal logic: somebody posts a statement, people and their programs look for a proof, and every reader's
//! computer checks it in milliseconds.
//!
//! The language is Metamath, by Norman Megill: a proof is a list of steps, and every step fills in the variables of an
//! axiom, a definition or an earlier theorem. The library is the main part of its collection set.mm, see [`library`].
//!
//! Settings `{"library": "set.mm@b8eaa8cb3509", "upto": "", "more": "", "goals": [...], "beat": 0}`. `upto` is empty or
//! the name of a statement, and everything in the library after it is hidden. `more` has the host's own constants,
//! variables and axioms as Metamath text. A goal is
//! `{"name": "my-goal", "given": ["|- ph"], "show": "|- ps", "apart": [["x", "y"]]}`, where `apart` lists pairs of
//! variables whose values never share a variable.
//!
//! An answer is `{"lemmas": [{"name", "given", "show", "apart", "proof"}], "proofs": [[0, "( names ) LETTERS"]]}`. Lemmas
//! come first, each proved from what stands before it, then proofs of goals by their number from 0. Later proofs can use
//! earlier goals. A proof has Metamath's short form: letters that count the variables of the statement in the order of
//! the library, then what is given, then the names in brackets, then remembered steps. The score is the number of goals
//! proved beyond the number to beat.

mod agent;
mod checker;
mod game;
mod grammar;
pub mod library;
mod names;
mod reader;
mod tables;
mod theory;
mod weave;

pub use agent::{from_mm, lookup, to_mm, Known};
pub use library::LIBRARY;

use crate::{choice, field, grouped, written, Cut, Family, Found, Progress, Search, Use};
use game::{Formulas, Game, Judged, MOST_GOALS};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::bad;
use popperpad_core::{object, Json, Result};
use std::collections::BTreeSet;
use tables::Tables;
use theory::Label;

pub struct Proof;

/// Characters of a statement in a sentence for people.
const BRIEF: usize = 240;
/// Goals listed in a picture.
const LISTED: usize = 12;

fn place(shard: Option<u64>) -> Result<Option<usize>> {
    match shard.map(usize::try_from) {
        None => Ok(None),
        Some(Ok(piece)) => Ok(Some(piece)),
        Some(Err(_)) => bad("there is no such piece"),
    }
}

/// How far an answer goes beyond the number to beat.
fn worth(game: &Game, shard: Option<u64>, judged: &Judged) -> Result<u64> {
    let proved = judged.proved.len() as u64;
    if shard.is_some() {
        return Ok(proved);
    }
    proved.checked_sub(game.beat).map_or_else(
        || {
            bad(format!(
                "these proofs are right, but there are {proved} of them, and the number to beat is {}",
                game.beat
            ))
        },
        Ok,
    )
}

impl Family for Proof {
    fn name(&self) -> &'static str {
        "proof"
    }

    fn title(&self) -> &'static str {
        "Prove a statement of mathematics"
    }

    fn about(&self) -> &'static str {
        "A statement in the formal language Metamath, and anybody may look for a proof, by hand or with a program. Every \
         step of a proof is checked here in milliseconds, so nobody has to trust the finder. A proof can use more than \
         30,000 theorems of the public collection set.mm, which begins with the axioms of logic and set theory. If the \
         host adds axioms, a proof only shows what follows from them too. That nobody finds a proof shows nothing."
    }

    fn uses(&self) -> &'static [Use] {
        &[
            Use::Order,
            Use::Game(Play::Duel),
            Use::Game(Play::Sweep),
            Use::Game(Play::Relay),
        ]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        Game::read(params).map(|_| ())
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        let piece = place(shard)?;
        let mut game = Game::read(params)?;
        let judged = game.judge(piece, answer)?;
        worth(&game, shard, &judged)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        _seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        let piece = place(shard)?;
        let goals = params.get("goals").and_then(Json::as_array);
        let count = goals.map_or(0, <[Json]>::len);
        if count == 0 || piece.is_some_and(|piece| piece >= count) {
            return bad("there is no such piece, or nothing to prove");
        }
        Ok(Box::new(Finder {
            params: params.clone(),
            shard,
            start: start.cloned(),
            total: piece.map_or(count as u64, |_| 1),
            stage: Stage::Fresh,
        }))
    }

    fn picture(&self, params: &Json, shard: Option<u64>, answer: &Json) -> Result<Json> {
        let mut game = Game::read(params)?;
        let judged = game.judge(place(shard)?, answer)?;
        Ok(object! {"kind" => "text", "text" => summary(&game, &judged)})
    }

    fn example(&self) -> Json {
        object! {
            "library" => LIBRARY, "upto" => "", "more" => "",
            "goals" => vec![object! {
                "name" => "first-goal", "given" => Vec::<Json>::new(), "apart" => Vec::<Json>::new(),
                "show" => "|- ( ( ph -> ( ps -> ch ) ) -> ( ( ch -> th ) -> ( ps -> ( ph -> th ) ) ) )",
            }],
            "beat" => 0_u64,
        }
    }

    fn estimate(&self, _params: &Json, _shard: Option<u64>) -> u64 {
        // The search here either succeeds in a second or not at all. How long a better one takes, nobody knows.
        1
    }

    fn cut(&self, params: &Json) -> Result<Cut> {
        let game = Game::read(params)?;
        Ok(Cut {
            size: 1,
            count: game.goals.len() as u64,
        })
    }

    fn piece(&self) -> &'static str {
        "statement"
    }

    fn cause(&self) -> &'static str {
        "Checked mathematics"
    }

    fn measure(&self) -> &'static str {
        "statements proved"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        match score {
            0 => "nothing new proved".into(),
            1 => "1 statement proved".into(),
            _ => format!("{} statements proved", grouped(score)),
        }
    }

    fn describe(&self, params: &Json, shard: Option<u64>) -> String {
        let Ok(game) = Game::read(params) else {
            return self.title().to_owned();
        };
        let at = shard.and_then(|shard| usize::try_from(shard).ok());
        let Some(goal) = game.goals.get(at.unwrap_or(0)) else {
            return self.title().to_owned();
        };
        let mut out = format!("Looking for a proof of {}", in_words(&game, goal));
        match (shard, game.goals.len()) {
            (Some(0), _) | (None, 1) => {}
            (Some(1), _) => out += ". The statement before it can be used, somebody else proves it",
            (Some(before), _) => {
                out +=
                    &format!(". The {before} statements before it can be used, others prove them");
            }
            (None, count) => out += &format!(", and of {} more statements", count - 1),
        }
        if !own_axioms(&game).is_empty() {
            out += ". The host adds axioms of their own";
        }
        out
    }

    fn fits(&self, play: Play, params: &Json) -> Result<()> {
        let game = Game::read(params)?;
        match play {
            Play::Duel if game.goals.len() > 1 && !game.is_claim_and_denial() => bad(
                "a duel has one statement, or a statement and its denial: the same with -. in front, and the same given",
            ),
            Play::Duel | Play::Sweep if game.beat > 0 => {
                bad("only a relay has a number of proofs to beat, so it is 0 here")
            }
            _ => Ok(()),
        }
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            choice(
                "library",
                "Library",
                &[(LIBRARY, "set.mm, logic and set theory")],
            ),
            written(
                "goals",
                "What to prove",
                "json",
                "A list of {\"name\", \"given\", \"show\", \"apart\"}. Statements are written as in set.mm, with spaces \
                 between all symbols.",
            ),
            written(
                "upto",
                "Hide the library after",
                "text",
                "The name of a theorem, to ask for a proof that uses nothing later. Empty for the whole library.",
            ),
            written(
                "more",
                "Your own axioms",
                "long",
                "In Metamath text. Proofs can use them, and everybody sees that they are yours. Empty for none.",
            ),
            field(
                "beat",
                "Proofs to beat",
                0,
                MOST_GOALS as u64 - 1,
                "How many of the statements are proved already. 0 for a new game.",
            ),
        ])
    }
}

/// A goal with what is given, cut short if it is long.
fn in_words(game: &Game, goal: &game::Goal) -> String {
    let show = game.theory.brief(&goal.statement.show, BRIEF);
    if goal.statement.given.is_empty() {
        return show;
    }
    let given = goal.statement.given.iter().take(LISTED);
    let given: Vec<String> = given.map(|one| game.theory.brief(one, BRIEF)).collect();
    format!("{show} from {}", given.join(" and "))
}

/// What an answer proves and what it rests on, for people.
fn summary(game: &Game, judged: &Judged) -> String {
    let named = |labels: &[Label]| -> Vec<String> {
        let used = labels.iter().filter(|label| judged.used.contains(label));
        used.map(|label| game.theory.label_name(*label).to_owned())
            .collect()
    };
    let proved = judged.proved.iter().take(LISTED);
    let mut lines: Vec<String> = proved
        .map(|number| format!("Proved: {}", in_words(game, &game.goals[*number])))
        .collect();
    if judged.proved.len() > LISTED {
        lines.push(format!("And {} more.", judged.proved.len() - LISTED));
    }
    lines.push(format!(
        "Steps: {}. Lemmas: {}. All of them are checked here.",
        grouped(judged.steps as u64),
        judged.lemmas
    ));
    lines.push(foundation(game, &judged.used));
    let host = named(&own_axioms(game));
    if !host.is_empty() {
        lines.push(format!(
            "It also takes for granted what the host added: {}.",
            host.join(", ")
        ));
    }
    let borrowed = named(&judged.borrowed);
    if !borrowed.is_empty() {
        lines.push(format!(
            "It uses statements that are the pieces of others, and holds once they are proved: {}.",
            borrowed.join(", ")
        ));
    }
    lines.join("\n")
}

/// Statements of the host that claim something, not only new ways to write.
fn own_axioms(game: &Game) -> Vec<Label> {
    let claims = |label: &Label| {
        let frame = game.theory.frame(*label);
        let show = frame.and_then(|frame| frame.show().first().copied());
        show.is_some_and(|symbol| game.theory.symbol_name(symbol) == game::SHOWS)
    };
    game.axioms.iter().copied().filter(claims).collect()
}

/// The axioms of the library under the statements that a proof uses.
fn foundation(game: &Game, used: &[Label]) -> String {
    let theory = &game.theory;
    let mut axioms: BTreeSet<Label> = BTreeSet::new();
    let library = used.iter().filter(|label| **label < theory.first_label());
    for label in library {
        if library::is_axiom(theory, *label) {
            axioms.insert(*label);
        }
        let below = library::rests().below(*label);
        axioms.extend(below.filter_map(|name| theory.look_label(name).map(|(label, _)| label)));
    }
    if axioms.is_empty() {
        return "It rests on no axiom of the library.".to_owned();
    }
    let names: Vec<&str> = axioms
        .iter()
        .map(|label| theory.label_name(*label))
        .collect();
    format!(
        "It rests on these axioms of the library: {}.",
        names.join(", ")
    )
}

/// Tries truth tables on one goal at a time, see [`tables`].
struct Finder {
    params: Json,
    shard: Option<u64>,
    start: Option<Json>,
    total: u64,
    stage: Stage,
}

enum Stage {
    /// Nothing was done yet, not even reading the library.
    Fresh,
    Reported,
    Ready(Box<Attempts>),
    /// The settings make no sense.
    Refused,
}

/// The search once the settings are read.
struct Attempts {
    params: Json,
    shard: Option<u64>,
    game: Game,
    /// The goals that had no proof at the start.
    open: Vec<usize>,
    next: usize,
    answer: Json,
    best: Option<Found>,
}

impl Attempts {
    fn new(params: &Json, shard: Option<u64>, start: Option<&Json>) -> Result<Self> {
        let piece = place(shard)?;
        let game = Game::read(params)?;
        // An answer that does not hold is no start.
        let start = start.and_then(|answer| {
            let judged = Game::read(params).ok()?.judge(piece, answer).ok()?;
            Some((answer.clone(), judged.proved))
        });
        let (answer, proved) = start.unwrap_or_else(|| {
            let empty = object! {"lemmas" => Vec::<Json>::new(), "proofs" => Vec::<Json>::new()};
            (empty, Vec::new())
        });
        let mut goals = piece.map_or(0..game.goals.len(), |piece| piece..piece + 1);
        Ok(Self {
            params: params.clone(),
            shard,
            open: goals
                .by_ref()
                .filter(|goal| !proved.contains(goal))
                .collect(),
            game,
            answer,
            next: 0,
            best: None,
        })
    }

    /// The answer so far with a proof of one more goal.
    fn attempt(&self, number: usize) -> Option<Json> {
        let mut theory = self.game.theory.clone();
        let mut facts: Vec<Label> = own_axioms(&self.game);
        // A piece of a plan can use the goals before it.
        let before = self.shard.map_or(0, |_| number);
        for goal in &self.game.goals[..before] {
            facts.push(theory.add_rule(&goal.name, &goal.statement, &[], false));
        }
        facts.retain(|label| {
            let frame = theory.frame(*label);
            frame.is_some_and(|frame| frame.given().len() == 0)
        });
        let formulas = Formulas::of(&theory).ok()?;
        let tables = Tables::new(&theory, &formulas)?;
        let proof = tables.prove(&self.game.goals[number], &facts).ok()?;
        let mut answer = self.answer.clone();
        let Json::Object(fields) = &mut answer else {
            return None;
        };
        let Some(Json::Array(proofs)) = fields.get_mut("proofs") else {
            return None;
        };
        proofs.push(Json::Array(vec![
            Json::from(number as u64),
            Json::from(proof),
        ]));
        crate::write_answer(&answer).ok().map(|_| answer)
    }
}

impl Search for Finder {
    /// The first step only says that the search is there, because reading the library takes a moment the first time.
    /// After that one goal is one step, however much work is asked for. It takes well under a second.
    fn step(&mut self, _work: u64) -> Progress {
        let nothing = |over| Progress {
            total: self.total,
            over,
            ..Progress::default()
        };
        match &mut self.stage {
            Stage::Ready(attempts) => attempts.step(),
            Stage::Refused => nothing(true),
            Stage::Fresh => {
                self.stage = Stage::Reported;
                nothing(false)
            }
            Stage::Reported => match Attempts::new(&self.params, self.shard, self.start.as_ref()) {
                Ok(attempts) => {
                    self.stage = Stage::Ready(Box::new(attempts));
                    nothing(false)
                }
                Err(_) => {
                    self.stage = Stage::Refused;
                    nothing(true)
                }
            },
        }
    }
}

impl Attempts {
    fn step(&mut self) -> Progress {
        if let Some(number) = self.open.get(self.next).copied() {
            self.next += 1;
            if let Some(answer) = self.attempt(number) {
                self.answer = answer.clone();
                // Below the number to beat an answer has no score yet.
                if let Ok(score) = Proof.check(&self.params, self.shard, &answer, None) {
                    self.best = Some(Found { answer, score });
                }
            }
        }
        Progress {
            done: self.next as u64,
            total: self.open.len() as u64,
            best: self.best.clone(),
            over: self.next >= self.open.len(),
        }
    }
}
