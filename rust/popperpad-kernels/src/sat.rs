//! "No assignment meets all of these conditions": settled by an assignment that does, or by a refutation that anybody
//! can check step by step.
//!
//! Settings `{"cnf": "p cnf 3 4\n1 2 0\n..."}` in the DIMACS form that solvers read: each condition is a list of
//! literals ending in 0, where 3 means "variable 3 is true" and −3 "it is false", and a condition holds when one of its
//! literals does. An answer is `{"assignment": [1, -2, 3]}`, or `{"proof": "..."}` in the LRAT form (Cruz-Filipe and
//! others, 2017): lines `id literals 0 hints 0` that add a clause, and `id d ids 0` that drop some. Every added clause has
//! to follow by unit propagation from the clauses its hints name, in their order, and the last one added is the empty
//! clause. Steps that need more than unit propagation (RAT) are refused, which errs on the safe side.

use crate::read::no_shard;
use crate::rng::Rng;
use crate::{written, Family, Found, Progress, Search, Use, MAX_ANSWER};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, text, Fields};
use popperpad_core::{object, Json, Result};
use std::collections::BTreeMap;

/// The conditions travel in a game line of 16 KiB.
const MOST_CNF: usize = 12_000;
const MOST_VARIABLES: u32 = 10_000;
/// Literals looked at while checking a proof. Each costs a few nanoseconds, so this is about a second.
const MOST_VISITS: u64 = 200_000_000;

pub struct Sat;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cnf {
    variables: u32,
    clauses: Vec<Vec<i32>>,
}

/// A whole number written plainly: an optional minus, digits, no leading zero.
fn number(token: &str) -> Result<i64> {
    let digits = token.strip_prefix('-').unwrap_or(token);
    let plain = !digits.is_empty()
        && digits.len() <= 12
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && !(token.starts_with('-') && digits == "0");
    match digits.parse::<i64>() {
        Ok(n) if plain => Ok(if token.starts_with('-') { -n } else { n }),
        _ => bad(format!(
            "\"{}\" is not a plain whole number",
            token.chars().take(16).collect::<String>()
        )),
    }
}

pub fn cnf(source: &str) -> Result<Cnf> {
    if source.len() > MOST_CNF {
        return bad("the conditions are too long for a game");
    }
    let mut header: Option<(u32, usize)> = None;
    let (mut clauses, mut open) = (Vec::new(), Vec::new());
    for line in source.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('p') {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            let [kind, variables, count] = parts[..] else {
                return bad("the header is \"p cnf variables clauses\"");
            };
            let (variables, count) = (number(variables)?, number(count)?);
            if kind != "cnf"
                || header.is_some()
                || !(1..=i64::from(MOST_VARIABLES)).contains(&variables)
                || count < 0
            {
                return bad(
                    "the header is \"p cnf variables clauses\", once, with up to 10,000 variables",
                );
            }
            header = Some((variables as u32, count as usize));
            continue;
        }
        let Some((variables, _)) = header else {
            return bad("a condition comes before the header");
        };
        for token in line.split_whitespace() {
            let literal = number(token)?;
            if literal == 0 {
                clauses.push(std::mem::take(&mut open));
            } else if literal.unsigned_abs() > u64::from(variables) {
                return bad("a literal names a variable the header does not have");
            } else {
                open.push(literal as i32);
            }
        }
    }
    match header {
        Some((variables, count)) if open.is_empty() && clauses.len() == count => Ok(Cnf { variables, clauses }),
        _ => bad("the number of conditions is not the one in the header, or the last one does not end in 0"),
    }
}

fn read(params: &Json) -> Result<Cnf> {
    let fields = Fields::of(params, &["cnf"], "list of conditions")?;
    cnf(&text(fields.at("cnf"), 1, MOST_CNF)?)
}

/// Whether an assignment meets every condition. A variable it does not name may be either.
fn meets(cnf: &Cnf, literals: &[Json]) -> Result<()> {
    let mut value = vec![0_i8; cnf.variables as usize + 1];
    for literal in literals {
        let literal = literal
            .as_int()
            .and_then(|x| i32::try_from(x).ok())
            .filter(|x| *x != 0);
        let Some(literal) = literal.filter(|x| x.unsigned_abs() <= cnf.variables) else {
            return bad("an assignment is a list of literals of the variables");
        };
        let (at, sign) = (
            literal.unsigned_abs() as usize,
            if literal > 0 { 1 } else { -1 },
        );
        if value[at] == -sign {
            return bad(format!("variable {at} is set both ways"));
        }
        value[at] = sign;
    }
    let holds = |literal: &i32| value[literal.unsigned_abs() as usize] == literal.signum() as i8;
    match cnf
        .clauses
        .iter()
        .position(|clause| !clause.iter().any(holds))
    {
        Some(at) => bad(format!("condition {} is not met", at + 1)),
        None => Ok(()),
    }
}

/// Check a refutation. Every step is unit propagation from its hints.
fn refutes(cnf: &Cnf, proof: &str) -> Result<()> {
    let mut known: BTreeMap<i64, Vec<i32>> = (1..).zip(cnf.clauses.iter().cloned()).collect();
    let mut last = cnf.clauses.len() as i64;
    let mut value = vec![0_i8; cnf.variables as usize + 1];
    let mut visits = 0_u64;
    for line in proof.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let id = number(tokens.next().unwrap_or_default())?;
        let rest: Vec<&str> = tokens.collect();
        if rest.first() == Some(&"d") {
            let ids = rest[1..]
                .iter()
                .map(|t| number(t))
                .collect::<Result<Vec<_>>>()?;
            if ids.last() != Some(&0) {
                return bad("a line that drops clauses ends in 0");
            }
            for drop in &ids[..ids.len() - 1] {
                if known.remove(drop).is_none() {
                    return bad(format!("clause {drop} is dropped but not there"));
                }
            }
            continue;
        }
        let numbers = rest.iter().map(|t| number(t)).collect::<Result<Vec<_>>>()?;
        let Some(split) = numbers.iter().position(|n| *n == 0) else {
            return bad("a step is \"id literals 0 hints 0\"");
        };
        let (literals, hints) = (&numbers[..split], &numbers[split + 1..]);
        if hints.last() != Some(&0) || hints[..hints.len() - 1].contains(&0) {
            return bad("a step is \"id literals 0 hints 0\"");
        }
        if id <= last {
            return bad("the ids of new clauses have to go up");
        }
        if literals
            .iter()
            .any(|l| l.unsigned_abs() > u64::from(cnf.variables))
        {
            return bad("a step names a variable the conditions do not have");
        }
        if hints.iter().any(|h| *h < 0) {
            return bad("steps that need more than unit propagation are not accepted here");
        }
        let clause: Vec<i32> = literals.iter().map(|l| *l as i32).collect();
        visits += (clause.len() + hints.len()) as u64;
        match unit(
            &clause,
            &hints[..hints.len() - 1],
            &known,
            &mut value,
            &mut visits,
        ) {
            None => return bad("this proof is too long to check here"),
            Some(false) => return bad(format!("step {id} does not follow from its hints")),
            Some(true) => {}
        }
        if clause.is_empty() {
            return Ok(());
        }
        known.insert(id, clause);
        last = id;
    }
    bad("the proof never reaches the empty clause")
}

/// Assume every literal of `clause` false, then each hint must leave one literal to set, and the last none. Nothing
/// if the visits run over their budget.
fn unit(
    clause: &[i32],
    hints: &[i64],
    known: &BTreeMap<i64, Vec<i32>>,
    value: &mut [i8],
    visits: &mut u64,
) -> Option<bool> {
    let mut set: Vec<usize> = Vec::new();
    let mut result = Some(false);
    let assign = |literal: i32, value: &mut [i8], set: &mut Vec<usize>| -> bool {
        let at = literal.unsigned_abs() as usize;
        let sign = literal.signum() as i8;
        if value[at] == -sign {
            return false;
        }
        if value[at] == 0 {
            value[at] = sign;
            set.push(at);
        }
        true
    };
    'check: {
        for literal in clause {
            if !assign(-literal, value, &mut set) {
                // The clause has a literal and its negation, so it always holds.
                result = Some(true);
                break 'check;
            }
        }
        for (i, hint) in hints.iter().enumerate() {
            let Some(other) = known.get(hint) else {
                break 'check;
            };
            *visits += other.len() as u64;
            if *visits > MOST_VISITS {
                result = None;
                break 'check;
            }
            let mut open = None;
            for literal in other {
                match value[literal.unsigned_abs() as usize] * literal.signum() as i8 {
                    1 => break 'check,
                    // A literal written twice is still one.
                    0 if open == Some(*literal) => {}
                    0 if open.is_some() => break 'check,
                    0 => open = Some(*literal),
                    _ => {}
                }
            }
            match open {
                // A conflict ends the step, and it has to be the last hint.
                None => {
                    result = Some(i + 1 == hints.len());
                    break 'check;
                }
                Some(literal) => {
                    assign(literal, value, &mut set);
                }
            }
        }
    }
    for at in set {
        value[at] = 0;
    }
    result
}

impl Family for Sat {
    fn name(&self) -> &'static str {
        "sat"
    }

    fn title(&self) -> &'static str {
        "Can all these conditions hold at once?"
    }

    fn about(&self) -> &'static str {
        "A list of yes-or-no conditions. Scheduling, chip design and many puzzles come down to such lists. The claim is \
         that no assignment meets them all. One assignment that does breaks it, and a refutation proves it. A refutation \
         may be long, but every step is checked here."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Duel), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        read(params).map(|_| ())
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        no_shard(shard)?;
        let cnf = read(params)?;
        if let Ok(fields) = Fields::of(answer, &["assignment"], "assignment") {
            let literals = crate::read::items(fields.at("assignment"), 0..=cnf.variables as usize)?;
            meets(&cnf, literals)?;
            return Ok(1);
        }
        let fields = Fields::of(answer, &["proof"], "answer")?;
        let proof = fields
            .at("proof")
            .as_str()
            .map_or_else(|| bad("a proof is text"), Ok)?;
        refutes(&cnf, proof)?;
        Ok(1)
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        _start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        no_shard(shard)?;
        Ok(Box::new(Solver::new(read(params)?, seed)))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let cnf = read(params)?;
        if let Some(literals) = answer.get("assignment").and_then(Json::as_array) {
            let yes = literals
                .iter()
                .filter(|l| l.as_u64().is_some_and(|l| l > 0))
                .count();
            let note = format!(
                "{} of {} variables true, all {} conditions met",
                yes,
                cnf.variables,
                cnf.clauses.len()
            );
            return Ok(object! {"kind" => "text", "text" => note});
        }
        let steps = answer
            .get("proof")
            .and_then(Json::as_str)
            .map_or(0, |proof| {
                proof.lines().filter(|l| !l.trim().is_empty()).count()
            });
        let note = format!("A refutation in {steps} steps, each checked here.");
        Ok(object! {"kind" => "text", "text" => note})
    }

    fn example(&self) -> Json {
        // Three pigeons do not fit into two holes, one to a hole.
        object! {"cnf" => "p cnf 6 9\n1 2 0\n3 4 0\n5 6 0\n-1 -3 0\n-1 -5 0\n-3 -5 0\n-2 -4 0\n-2 -6 0\n-4 -6 0\n"}
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        // Small lists take moments. Hard ones grow fast with the number of variables.
        read(params).map_or(0, |cnf| 1_u64 << (cnf.variables / 10).min(40))
    }

    fn piece(&self) -> &'static str {
        "case"
    }

    fn cause(&self) -> &'static str {
        "Sound reasoning"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        read(params).map_or_else(
            |_| self.title().to_owned(),
            |cnf| {
                format!(
                    "Deciding whether {} conditions on {} variables can all hold",
                    cnf.clauses.len(),
                    cnf.variables
                )
            },
        )
    }

    fn measure(&self) -> &'static str {
        "settled"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        if score > 0 {
            "settled".into()
        } else {
            "open".into()
        }
    }

    fn fields(&self) -> Json {
        Json::Array(vec![written(
            "cnf",
            "Conditions",
            "long",
            "In the DIMACS form that solvers read.",
        )])
    }
}

/// Plain DPLL with two watched literals. A refuted branch adds the clause "not all of these choices", whose hints are
/// the reasons that the propagation used, so the whole search is a refutation that [`refutes`] accepts.
struct Solver {
    cnf: Cnf,
    clauses: Vec<Vec<i32>>,
    /// Clauses that watch a literal: index 2v for v, 2v + 1 for −v.
    watches: Vec<Vec<u32>>,
    value: Vec<i8>,
    reason: Vec<u32>,
    trail: Vec<i32>,
    /// Where each choice is in the trail, and the choice.
    choices: Vec<(usize, i32)>,
    order: Vec<u32>,
    proof: String,
    head: usize,
    result: Option<Json>,
    over: bool,
    done: u64,
}

const NO_REASON: u32 = u32::MAX;

fn slot(literal: i32) -> usize {
    2 * literal.unsigned_abs() as usize + usize::from(literal < 0)
}

impl Solver {
    fn new(cnf: Cnf, seed: u64) -> Self {
        let n = cnf.variables as usize;
        let mut order: Vec<u32> = (1..=cnf.variables).collect();
        Rng::new(seed).shuffle(&mut order);
        let mut solver = Self {
            clauses: Vec::new(),
            watches: vec![Vec::new(); 2 * n + 2],
            value: vec![0; n + 1],
            reason: vec![NO_REASON; n + 1],
            trail: Vec::new(),
            choices: Vec::new(),
            order,
            proof: String::new(),
            head: 0,
            result: None,
            over: false,
            done: 0,
            cnf,
        };
        for clause in solver.cnf.clauses.clone() {
            solver.add(clause);
        }
        solver
    }

    fn is(&self, literal: i32) -> i8 {
        self.value[literal.unsigned_abs() as usize] * literal.signum() as i8
    }

    /// A clause, with an empty one standing for a conflict at once. A clause with one literal sets it at once.
    fn add(&mut self, mut clause: Vec<i32>) -> u32 {
        clause.sort_unstable();
        clause.dedup();
        let id = self.clauses.len() as u32;
        if clause.len() >= 2 {
            // Watch two literals that are not false, if there are two.
            clause.sort_by_key(|l| -self.is(*l));
            self.watches[slot(clause[0])].push(id);
            self.watches[slot(clause[1])].push(id);
        }
        self.clauses.push(clause);
        id
    }

    fn set(&mut self, literal: i32, reason: u32) {
        let at = literal.unsigned_abs() as usize;
        self.value[at] = literal.signum() as i8;
        self.reason[at] = reason;
        self.trail.push(literal);
    }

    /// Unit propagation. The clause that is false, if one is. Counts its work in `done`.
    fn propagate(&mut self) -> Option<u32> {
        while self.head < self.trail.len() {
            let falsified = -self.trail[self.head];
            self.head += 1;
            let mut watching = std::mem::take(&mut self.watches[slot(falsified)]);
            let mut i = 0;
            while i < watching.len() {
                let id = watching[i];
                self.done += 1;
                let clause = &mut self.clauses[id as usize];
                if clause[0] == falsified {
                    clause.swap(0, 1);
                }
                let other = clause[0];
                let value = |l: i32, v: &[i8]| v[l.unsigned_abs() as usize] * l.signum() as i8;
                if value(other, &self.value) == 1 {
                    i += 1;
                    continue;
                }
                if let Some(k) = (2..clause.len()).find(|k| value(clause[*k], &self.value) != -1) {
                    clause.swap(1, k);
                    let new = clause[1];
                    self.done += k as u64;
                    self.watches[slot(new)].push(id);
                    watching.swap_remove(i);
                    continue;
                }
                i += 1;
                if value(other, &self.value) == -1 {
                    self.watches[slot(falsified)] = watching;
                    return Some(id);
                }
                self.set(other, id);
            }
            self.watches[slot(falsified)] = watching;
        }
        None
    }

    /// The reasons that lead to a conflict, in the order they were used, and the conflict last.
    fn hints(&self, conflict: u32) -> Vec<u32> {
        let mut needed = vec![false; self.value.len()];
        for literal in &self.clauses[conflict as usize] {
            needed[literal.unsigned_abs() as usize] = true;
        }
        let mut out = vec![conflict];
        for literal in self.trail.iter().rev() {
            let at = literal.unsigned_abs() as usize;
            if !needed[at] || self.reason[at] == NO_REASON {
                continue;
            }
            let reason = self.reason[at];
            out.push(reason);
            for other in &self.clauses[reason as usize] {
                needed[other.unsigned_abs() as usize] = true;
            }
        }
        out.reverse();
        out
    }

    /// Learn "not all of the choices so far", go back one choice, and set it the other way.
    fn learn(&mut self, conflict: u32) {
        let hints = self.hints(conflict);
        let clause: Vec<i32> = self.choices.iter().map(|(_, choice)| -choice).collect();
        let id = self.clauses.len() + 1;
        let mut line = format!("{id} ");
        for literal in &clause {
            line += &format!("{literal} ");
        }
        line += "0 ";
        for hint in hints {
            line += &format!("{} ", hint + 1);
        }
        line += "0\n";
        self.proof += &line;
        if self.proof.len() > MAX_ANSWER - 64 {
            // Too long to send. Give up honestly.
            self.over = true;
            return;
        }
        let Some((at, choice)) = self.choices.pop() else {
            self.result = Some(object! {"proof" => std::mem::take(&mut self.proof)});
            self.over = true;
            return;
        };
        for literal in self.trail.drain(at..) {
            let at = literal.unsigned_abs() as usize;
            self.value[at] = 0;
            self.reason[at] = NO_REASON;
        }
        self.head = at;
        let learned = self.add(clause);
        self.set(-choice, learned);
    }

    fn decide(&mut self) -> bool {
        let Some(var) = self
            .order
            .iter()
            .copied()
            .find(|v| self.value[*v as usize] == 0)
        else {
            return false;
        };
        self.choices.push((self.trail.len(), var as i32));
        self.set(var as i32, NO_REASON);
        true
    }
}

impl Search for Solver {
    fn step(&mut self, work: u64) -> Progress {
        let until = self.done + work;
        if self.done == 0 {
            // Clauses with one literal, and an empty one, act at once.
            for id in 0..self.clauses.len() as u32 {
                match self.clauses[id as usize][..] {
                    [] => {
                        self.result = Some(
                            object! {"proof" => format!("{} 0 {} 0\n", self.clauses.len() + 1, id + 1)},
                        );
                        self.over = true;
                    }
                    [literal] if self.is(literal) == 0 => self.set(literal, id),
                    [literal] if self.is(literal) == -1 && !self.over => {
                        let other = self.reason[literal.unsigned_abs() as usize];
                        let line =
                            format!("{} 0 {} {} 0\n", self.clauses.len() + 1, other + 1, id + 1);
                        self.result = Some(object! {"proof" => line});
                        self.over = true;
                    }
                    _ => {}
                }
            }
            self.done = 1;
        }
        while !self.over && self.done < until {
            if let Some(conflict) = self.propagate() {
                self.learn(conflict);
            } else if !self.decide() {
                let literals: Vec<Json> = (1..=self.cnf.variables as i64)
                    .map(|v| Json::from(if self.value[v as usize] > 0 { v } else { -v }))
                    .collect();
                self.result = Some(object! {"assignment" => literals});
                self.over = true;
            }
        }
        let best = self.result.clone().map(|answer| Found { answer, score: 1 });
        Progress {
            done: self.done,
            total: 0,
            best,
            over: self.over,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::finish;

    fn pigeons(holes: u32) -> String {
        let pigeons = holes + 1;
        let var = |p: u32, h: u32| p * holes + h + 1;
        let mut lines = Vec::new();
        for p in 0..pigeons {
            lines.push(
                (0..holes)
                    .map(|h| var(p, h).to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
                    + " 0",
            );
        }
        for h in 0..holes {
            for p in 0..pigeons {
                for q in p + 1..pigeons {
                    lines.push(format!("-{} -{} 0", var(p, h), var(q, h)));
                }
            }
        }
        format!(
            "p cnf {} {}\n{}\n",
            pigeons * holes,
            lines.len(),
            lines.join("\n")
        )
    }

    /// Every assignment, for a few variables.
    fn satisfiable(cnf: &Cnf) -> bool {
        (0_u32..1 << cnf.variables).any(|bits| {
            cnf.clauses.iter().all(|clause| {
                clause
                    .iter()
                    .any(|l| (bits >> (l.unsigned_abs() - 1) & 1 == 1) == (*l > 0))
            })
        })
    }

    #[test]
    fn pigeons_do_not_fit_and_the_refutation_says_so() {
        for holes in 2..=5 {
            let params = object! {"cnf" => pigeons(holes)};
            let found = finish(&Sat, &params, None).unwrap();
            assert!(found.answer.get("proof").is_some(), "{holes}");
            assert_eq!(Sat.check(&params, None, &found.answer, None).unwrap(), 1);
        }
    }

    #[test]
    fn random_lists_are_decided_the_same_way_as_by_trying_everything() {
        let mut rng = Rng::new(9);
        let mut seen = [0, 0];
        for _ in 0..300 {
            let variables = 3 + rng.below(8) as u32;
            let count = 2 + rng.below(5 * variables as usize);
            let clauses: Vec<String> = (0..count)
                .map(|_| {
                    let width = 1 + rng.below(3);
                    let literals: Vec<String> = (0..width)
                        .map(|_| {
                            let v = 1 + rng.below(variables as usize) as i32;
                            (if rng.below(2) == 0 { v } else { -v }).to_string()
                        })
                        .collect();
                    literals.join(" ") + " 0"
                })
                .collect();
            let text = format!("p cnf {variables} {count}\n{}\n", clauses.join("\n"));
            let params = object! {"cnf" => text.as_str()};
            let found = finish(&Sat, &params, None).unwrap();
            assert_eq!(
                Sat.check(&params, None, &found.answer, None).unwrap(),
                1,
                "{text}"
            );
            let truth = satisfiable(&cnf(&text).unwrap());
            assert_eq!(found.answer.get("assignment").is_some(), truth, "{text}");
            seen[usize::from(truth)] += 1;
        }
        assert!(seen.iter().all(|n| *n > 50), "{seen:?}");
    }

    #[test]
    fn a_false_or_shortened_refutation_is_refused() {
        let params = object! {"cnf" => pigeons(3)};
        let proof = finish(&Sat, &params, None).unwrap().answer;
        let text = proof
            .get("proof")
            .and_then(Json::as_str)
            .unwrap()
            .to_owned();
        let lines: Vec<&str> = text.lines().collect();
        let mut refused = 0;
        for i in 0..lines.len() {
            // Drop one hint from one step.
            let mut tokens: Vec<&str> = lines[i].split(' ').collect();
            let zero = tokens.iter().position(|t| *t == "0").unwrap();
            if tokens.len() > zero + 2 {
                tokens.remove(zero + 1);
                let mut changed = lines.clone();
                let line = tokens.join(" ");
                changed[i] = &line;
                let answer = object! {"proof" => changed.join("\n")};
                refused += usize::from(Sat.check(&params, None, &answer, None).is_err());
            }
        }
        assert!(
            refused * 10 >= lines.len() * 9,
            "{refused} of {}",
            lines.len()
        );
        for wrong in [
            "",
            "13 0 0\n",
            "13 0 -1 0\n",
            "+13 0 1 2 0\n",
            "13 1 0 1\n",
            "1 0 1 0\n",
        ] {
            assert!(
                Sat.check(&params, None, &object! {"proof" => wrong}, None)
                    .is_err(),
                "{wrong}"
            );
        }
        // The empty clause straight away, with any hints, is refused for a list that can hold.
        let easy = object! {"cnf" => "p cnf 2 2\n1 2 0\n-1 2 0\n"};
        assert!(Sat
            .check(&easy, None, &object! {"proof" => "3 0 1 2 0\n"}, None)
            .is_err());
        assert!(Sat
            .check(
                &easy,
                None,
                &object! {"assignment" => vec![-1_i64, 2]},
                None
            )
            .is_ok());
        for wrong in [vec![1_i64, -1, 2], vec![-2], vec![3], vec![0]] {
            assert!(Sat
                .check(&easy, None, &object! {"assignment" => wrong}, None)
                .is_err());
        }
    }

    #[test]
    fn the_conditions_are_read_strictly() {
        for text in [
            "p cnf 2 1\n1 2\n",
            "p cnf 2 2\n1 2 0\n",
            "1 2 0\np cnf 2 1\n",
            "p cnf 2 1\n1 3 0\n",
            "p cnf 2 1\n1 +2 0\n",
            "p cnf 2 1\n01 2 0\n",
            "p dnf 2 1\n1 2 0\n",
            "p cnf 10001 0\n",
        ] {
            assert!(cnf(text).is_err(), "{text}");
        }
        assert_eq!(
            cnf("c hello\np cnf 2 1\n1\n-2 0\n").unwrap().clauses,
            vec![vec![1, -2]]
        );
    }
}
