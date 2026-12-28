//! Finite counterexamples to "law A implies law B" about one operation ◇ on a finite set, as in the Equational Theories
//! Project.
//!
//! Settings `{"if": "x ◇ y = y ◇ x", "then": "..."}`. A law has single small letters for its variables, ◇ (or *) for
//! the operation, brackets and one =. An answer is a table of N rows of N numbers from 0 to N − 1: row a, column b is
//! a ◇ b. It breaks the claim when the first law holds for every choice of values and the second fails for one. The
//! score is 1 for a table of any size. Nobody can prove the claim here: proofs need a proof assistant.

use crate::read::{items, no_shard, small};
use crate::rng::Rng;
use crate::{written, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::Bytes;
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, text, Fields};
use popperpad_core::{object, Json, Result};

/// The laws of the project have at most 4 operations on a side and up to 6 variables. Twice that leaves room.
const MOST_SYMBOLS: usize = 64;
const MOST_VARIABLES: u32 = 6;
/// Tables of up to 16 elements. Checking a law looks at N^v choices of values.
const MOST_SIZE: usize = 16;
/// Choices of values a check may look at, for both laws together: a few tenths of a second here.
const MOST_CHOICES: u64 = 1 << 22;
/// Up to 3 elements there are 19,683 tables, all of them quick to try.
const LISTED: usize = 3;

pub struct Magma;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Term {
    Var(u8),
    Op(Box<Term>, Box<Term>),
}

/// Both sides of a law, as instructions for a small stack machine: a variable pushes its value, ◇ combines the two
/// on top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Law {
    sides: [Vec<Code>; 2],
    variables: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    Var(u8),
    Op,
}

pub fn law(source: &str) -> Result<Law> {
    let symbols: Vec<char> = source.chars().filter(|c| !c.is_whitespace()).collect();
    if symbols.len() > MOST_SYMBOLS {
        return bad("a law has at most 64 symbols");
    }
    let mut names: Vec<char> = Vec::new();
    let mut at = 0;
    let left = term(&symbols, &mut at, &mut names)?;
    if symbols.get(at) != Some(&'=') {
        return bad("a law has one = between two sides");
    }
    at += 1;
    let right = term(&symbols, &mut at, &mut names)?;
    if at != symbols.len() {
        return bad("something follows the end of the law");
    }
    if names.len() as u32 > MOST_VARIABLES {
        return bad("a law has at most 6 letters");
    }
    let mut sides = [Vec::new(), Vec::new()];
    code(&left, &mut sides[0]);
    code(&right, &mut sides[1]);
    Ok(Law {
        sides,
        variables: names.len() as u32,
    })
}

/// 64 symbols cannot nest deeper than 32 brackets, so the recursion is short.
fn term(symbols: &[char], at: &mut usize, names: &mut Vec<char>) -> Result<Term> {
    let mut left = atom(symbols, at, names)?;
    while matches!(symbols.get(*at), Some('◇' | '*')) {
        *at += 1;
        let right = atom(symbols, at, names)?;
        left = Term::Op(Box::new(left), Box::new(right));
    }
    Ok(left)
}

fn atom(symbols: &[char], at: &mut usize, names: &mut Vec<char>) -> Result<Term> {
    match symbols.get(*at) {
        Some('(') => {
            *at += 1;
            let inner = term(symbols, at, names)?;
            if symbols.get(*at) != Some(&')') {
                return bad("a bracket is not closed");
            }
            *at += 1;
            Ok(inner)
        }
        Some(c) if c.is_ascii_lowercase() => {
            *at += 1;
            let id = names.iter().position(|name| name == c).unwrap_or_else(|| {
                names.push(*c);
                names.len() - 1
            });
            Ok(Term::Var(id as u8))
        }
        _ => bad("a law has letters, ◇, brackets and one ="),
    }
}

fn code(term: &Term, out: &mut Vec<Code>) {
    match term {
        Term::Var(id) => out.push(Code::Var(*id)),
        Term::Op(left, right) => {
            code(left, out);
            code(right, out);
            out.push(Code::Op);
        }
    }
}

impl Law {
    fn value(side: &[Code], values: &[u8], table: &[u8], size: usize, stack: &mut Vec<u8>) -> u8 {
        stack.clear();
        for step in side {
            match step {
                Code::Var(id) => stack.push(values[usize::from(*id)]),
                Code::Op => {
                    let b = stack.pop().unwrap_or(0);
                    let a = stack.pop().unwrap_or(0);
                    stack.push(table[usize::from(a) * size + usize::from(b)]);
                }
            }
        }
        stack.pop().unwrap_or(0)
    }

    /// How often the law fails, counting at most `enough` failures. The first failure is returned too.
    fn failures(&self, table: &[u8], size: usize, enough: u64) -> (u64, Option<Vec<u8>>) {
        let mut values = vec![0_u8; self.variables as usize];
        let mut stack = Vec::with_capacity(MOST_SYMBOLS);
        let (mut count, mut first) = (0, None);
        loop {
            let left = Self::value(&self.sides[0], &values, table, size, &mut stack);
            if left != Self::value(&self.sides[1], &values, table, size, &mut stack) {
                count += 1;
                first.get_or_insert_with(|| values.clone());
                if count >= enough {
                    return (count, first);
                }
            }
            let Some(i) = values.iter().rposition(|v| usize::from(*v) + 1 < size) else {
                return (count, first);
            };
            values[i] += 1;
            values[i + 1..].fill(0);
        }
    }

    fn fails(&self, table: &[u8], size: usize) -> Option<Vec<u8>> {
        self.failures(table, size, 1).1
    }

    fn choices(&self, size: usize) -> u64 {
        (size as u64).saturating_pow(self.variables)
    }
}

fn laws(params: &Json) -> Result<(Law, Law)> {
    let fields = Fields::of(params, &["if", "then"], "claim about laws")?;
    let first = law(&text(fields.at("if"), 3, MOST_SYMBOLS * 2)?)?;
    let second = law(&text(fields.at("then"), 3, MOST_SYMBOLS * 2)?)?;
    Ok((first, second))
}

fn table(answer: &Json, first: &Law, second: &Law) -> Result<(Vec<u8>, usize)> {
    let rows = items(answer, 1..=MOST_SIZE)?;
    let size = rows.len();
    if first.choices(size).saturating_add(second.choices(size)) > MOST_CHOICES {
        return bad("this table is too large to check quickly for these laws");
    }
    let mut out = Vec::with_capacity(size * size);
    for row in rows {
        out.extend(small(row, size..=size, (size - 1) as u8)?);
    }
    Ok((out, size))
}

fn grid(table: &[u8], size: usize) -> Json {
    let row = |row: &[u8]| Json::from(row.iter().map(|x| u64::from(*x)).collect::<Vec<_>>());
    Json::Array(table.chunks(size).map(row).collect())
}

impl Family for Magma {
    fn name(&self) -> &'static str {
        "magma"
    }

    fn title(&self) -> &'static str {
        "Does one law follow from another?"
    }

    fn about(&self) -> &'static str {
        "Take one operation on a finite set, written ◇, with no rules but the ones given. Does the first law force the \
         second? A table on which the first holds and the second fails settles it: it does not. Tables of up to 16 \
         elements are accepted here. The Equational Theories Project settled 22 million such questions for its 4,694 \
         laws this way and by proofs, the last two in 2026, so for those laws this is practice."
    }

    fn uses(&self) -> &'static [Use] {
        &[Use::Game(Play::Duel), Use::Order]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        laws(params).map(|_| ())
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        _seed: Option<&Bytes>,
    ) -> Result<u64> {
        no_shard(shard)?;
        let (first, second) = laws(params)?;
        let (table, size) = table(answer, &first, &second)?;
        if let Some(values) = first.fails(&table, size) {
            let values: Vec<String> = values.iter().map(u8::to_string).collect();
            return bad(format!(
                "the first law fails in this table, with the letters set to {} in the order they first appear",
                values.join(", ")
            ));
        }
        if second.fails(&table, size).is_none() {
            return bad("the second law holds in this table too, so it breaks nothing");
        }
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
        let (first, second) = laws(params)?;
        Ok(Box::new(Tables {
            first,
            second,
            rng: Rng::new(seed),
            size: 1,
            next: Some(vec![0]),
            found: None,
            done: 0,
        }))
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let (first, second) = laws(params)?;
        let (table, size) = table(answer, &first, &second)?;
        Ok(
            object! {"kind" => "grid", "cells" => grid(&table, size), "note" => "Row a, column b is a ◇ b."},
        )
    }

    fn example(&self) -> Json {
        object! {"if" => "x ◇ (y ◇ z) = (x ◇ y) ◇ z", "then" => "x ◇ y = y ◇ x"}
    }

    fn estimate(&self, _params: &Json, _shard: Option<u64>) -> u64 {
        // Easy claims break at size 2 or 3 at once. Hard ones may need tables nobody finds.
        60
    }

    fn piece(&self) -> &'static str {
        "table"
    }

    fn cause(&self) -> &'static str {
        "Open mathematics"
    }

    fn describe(&self, params: &Json, _shard: Option<u64>) -> String {
        let law = |name| params.get(name).and_then(Json::as_str);
        match (law("if"), law("then")) {
            (Some(first), Some(second)) => {
                format!("Looking for a table where {first} holds and {second} does not")
            }
            _ => self.title().to_owned(),
        }
    }

    fn measure(&self) -> &'static str {
        "tables"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        if score > 0 {
            "a table that breaks it".into()
        } else {
            "nothing yet".into()
        }
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            written(
                "if",
                "The law that holds",
                "text",
                "Like x ◇ (y ◇ x) = y. Letters, ◇ or *, brackets, one =. Answers are tables of at most 16 elements.",
            ),
            written(
                "then",
                "The law it is said to force",
                "text",
                "Like x ◇ y = y ◇ x.",
            ),
        ])
    }
}

/// All tables of sizes 1 to 3 one by one, then for larger sizes a climb from a random table, or from one of the form
/// x ◇ y = (a·x + b·y + c) mod N: change one entry at a time and keep the change when the first law fails no more
/// often than before.
struct Tables {
    first: Law,
    second: Law,
    rng: Rng,
    size: usize,
    /// The next table of the full list, while the sizes are small enough for one.
    next: Option<Vec<u8>>,
    found: Option<(Vec<u8>, usize)>,
    done: u64,
}

impl Tables {
    fn good(&self, table: &[u8], size: usize) -> bool {
        self.first.fails(table, size).is_none() && self.second.fails(table, size).is_some()
    }

    fn listed(&mut self) -> u64 {
        let size = self.size;
        let Some(table) = self.next.take() else {
            return 1;
        };
        if self.good(&table, size) {
            self.found = Some((table, size));
            return 1;
        }
        let mut next = table;
        match next.iter().rposition(|v| usize::from(*v) + 1 < size) {
            Some(i) => {
                next[i] += 1;
                next[i + 1..].fill(0);
                self.next = Some(next);
            }
            None if size < LISTED => {
                self.size += 1;
                self.next = Some(vec![0; self.size * self.size]);
            }
            None => {}
        }
        1 + self.first.choices(size)
    }

    /// One climb on a table of a random size. Returns the work done.
    fn climb(&mut self) -> u64 {
        let size = LISTED + 1 + self.rng.below(5);
        let cost = self.first.choices(size);
        if cost + self.second.choices(size) > MOST_CHOICES / 16 {
            return 1;
        }
        let mut table: Vec<u8> = if self.rng.below(4) == 0 {
            let (a, b, c) = (
                self.rng.below(size),
                self.rng.below(size),
                self.rng.below(size),
            );
            let linear = |at: usize| ((a * (at / size) + b * (at % size) + c) % size) as u8;
            (0..size * size).map(linear).collect()
        } else {
            (0..size * size)
                .map(|_| self.rng.below(size) as u8)
                .collect()
        };
        let mut misses = self.first.failures(&table, size, u64::MAX).0;
        let mut work = cost;
        // Each entry a few times over.
        for _ in 0..4 * size * size {
            if misses == 0 {
                break;
            }
            let at = self.rng.below(size * size);
            let old = table[at];
            table[at] = self.rng.below(size) as u8;
            // Counting stops as soon as the change is worse.
            let now = self.first.failures(&table, size, misses + 1).0;
            work += cost;
            if now <= misses {
                misses = now;
            } else {
                table[at] = old;
            }
        }
        if misses == 0 && self.second.fails(&table, size).is_some() {
            self.found = Some((table, size));
        }
        work
    }
}

impl Search for Tables {
    fn step(&mut self, work: u64) -> Progress {
        let mut spent = 0;
        while spent < work && self.found.is_none() {
            spent += if self.next.is_some() {
                self.listed()
            } else {
                self.climb()
            };
        }
        self.done += spent;
        let best = self.found.as_ref().map(|(table, size)| Found {
            answer: grid(table, *size),
            score: 1,
        });
        Progress {
            done: self.done,
            total: 0,
            over: best.is_some(),
            best,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::finish;

    fn claim(first: &str, second: &str) -> Json {
        object! {"if" => first, "then" => second}
    }

    #[test]
    fn a_law_is_read_once_and_strictly() {
        let read = law("x ◇ (y ◇ x) = (y*y)◇ z").unwrap();
        assert_eq!(read.variables, 3);
        let long = format!("x = {}x", "x ◇ ".repeat(40));
        for wrong in [
            "x = ",
            "x = y = z",
            "(x ◇ y = x",
            "x ◇ ◇ y = x",
            "x + y = y",
            "X = x",
            "x = yy",
            &long,
        ] {
            assert!(law(wrong).is_err(), "{wrong}");
        }
        assert!(law(&format!("x = {}x{}", "(".repeat(30), ")".repeat(30))).is_ok());
        assert!(law("x = a ◇ (b ◇ (c ◇ (d ◇ (e ◇ (f ◇ g)))))").is_err());
    }

    #[test]
    fn brackets_that_do_not_matter_still_leave_order() {
        let params = claim("x ◇ (y ◇ z) = (x ◇ y) ◇ z", "x ◇ y = y ◇ x");
        let found = finish(&Magma, &params, None).unwrap();
        assert_eq!(Magma.check(&params, None, &found.answer, None).unwrap(), 1);
        // "a ◇ b is always a" is the classic example.
        let left = popperpad_core::json::loads("[[0,0],[1,1]]").unwrap();
        assert_eq!(Magma.check(&params, None, &left, None).unwrap(), 1);
        // A table where order matters but brackets do too is no answer, nor is one where nothing fails.
        for text in [
            "[[0,1],[0,0]]",
            "[[0,0],[0,0]]",
            "[[0,0],[1]]",
            "[[0,0],[1,2]]",
            "[]",
        ] {
            let answer = popperpad_core::json::loads(text).unwrap();
            assert!(Magma.check(&params, None, &answer, None).is_err(), "{text}");
        }
    }

    #[test]
    fn a_law_that_does_follow_is_never_broken() {
        // x = y forces everything, and a law forces itself with other letters. Every table up to size 3 is tried.
        for (first, second) in [
            ("x = y", "x ◇ y = y ◇ x"),
            ("x ◇ y = y ◇ x", "y ◇ x = x ◇ y"),
            ("x ◇ y = x", "(x ◇ y) ◇ z = x"),
        ] {
            let mut search = Magma.find(&claim(first, second), None, 1, None).unwrap();
            let last = search.step(3_000_000);
            assert!(last.best.is_none(), "{first} => {second}");
        }
    }

    #[test]
    fn the_checker_agrees_with_evaluating_by_hand() {
        let assoc = law("x ◇ (y ◇ z) = (x ◇ y) ◇ z").unwrap();
        for n in 0..16_u8 {
            let table: Vec<u8> = (0..4).map(|i| n >> i & 1).collect();
            let at = |a: u8, b: u8| table[usize::from(a * 2 + b)];
            let by_hand = (0..8).all(|v: u8| {
                let (x, y, z) = (v & 1, v >> 1 & 1, v >> 2);
                at(x, at(y, z)) == at(at(x, y), z)
            });
            assert_eq!(assoc.fails(&table, 2).is_none(), by_hand);
        }
    }

    #[test]
    fn the_climb_finds_tables_too_large_to_list() {
        let (first, second) = laws(&claim("x ◇ (y ◇ z) = (x ◇ y) ◇ z", "x ◇ y = y ◇ x")).unwrap();
        let mut tables = Tables {
            first,
            second,
            rng: Rng::new(3),
            size: 4,
            next: None,
            found: None,
            done: 0,
        };
        let climbs = (1..=400).find(|_| {
            tables.climb();
            tables.found.is_some()
        });
        let (table, size) = tables.found.expect("a table within 400 climbs");
        assert!(size > LISTED, "{climbs:?}");
        assert_eq!(
            Magma
                .check(&Magma.example(), None, &grid(&table, size), None)
                .unwrap(),
            1
        );
    }
}
