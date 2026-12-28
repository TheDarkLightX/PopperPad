//! Puzzles for a person, made from the real problems and checked by the real checks.
//!
//! The same kind, seed and level always give the same puzzle. What is shown never contains the answer: the page asks,
//! and [`Puzzle::judge`] tells. They teach how checking feels. They are practice, and say so where it could be
//! mistaken for help.

use crate::golomb::{repeated, SHORTEST};
use crate::rng::Rng;
use crate::{grouped, straus};
use popperpad_commons::name::Ref;
use popperpad_commons::value::{bad, uint};
use popperpad_core::{object, Json, Result};

/// The kinds for [`make`], easiest first.
pub const KINDS: [&str; 6] = [
    "mistake",
    "bad-line",
    "ruler",
    "black-swan",
    "beads",
    "bad-row",
];
/// Five results and how sure you are of each. Asked for by name only, because it takes longer.
pub const SECOND_LOOK: &str = "second-look";
/// Results that can be turned over in a second look. Two of five help, but judging the rest decides.
const LOOKS: usize = 2;
/// Out of 100. Being 65 % sure the right way about every one of the five gives 87.75.
const GOOD_JUDGEMENT: u64 = 88;
/// Harder ones come after this many solved puzzles.
const PER_LEVEL: u64 = 6;

#[derive(Debug, Clone, PartialEq)]
pub struct Puzzle {
    pub id: String,
    pub kind: &'static str,
    prompt: String,
    hint: String,
    ask: Ask,
}

/// What a person is asked for, with what is needed to judge it.
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    /// One of a few answers. Each has a label and what to say when it is picked.
    Pick {
        text: String,
        options: Vec<(String, String)>,
        right: usize,
    },
    /// A number that breaks a claim about all numbers in a range.
    Number {
        claim: Claim,
        from: u64,
        to: u64,
    },
    /// Beads without three of one colour evenly spaced.
    Beads {
        count: usize,
        colours: usize,
    },
    /// Marks on a ruler with all gaps different. Some are given.
    Ruler {
        length: u64,
        marks: usize,
        given: Vec<u64>,
    },
    Look {
        items: Vec<Item>,
    },
}

/// One result on the desk of a second look.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    id: String,
    claim: String,
    by: (&'static str, u64, u64),
    right: bool,
    why: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub right: bool,
    /// Nothing more to try, and the truth has been told.
    pub over: bool,
    /// For the page: `{right, say}`, for beads also `marks`, for a second look also `score` and `truth`.
    pub shown: Json,
}

impl Verdict {
    fn new(right: bool, over: bool, say: String) -> Self {
        Self {
            right,
            over,
            shown: object! {"right" => right, "say" => say},
        }
    }

    fn with(mut self, name: &str, value: Json) -> Self {
        if let Json::Object(map) = &mut self.shown {
            map.insert(name.to_owned(), value);
        }
        self
    }
}

/// `kind` is one of [`KINDS`], [`SECOND_LOOK`], or nothing for any of the first. `level` is how many the person has
/// solved.
pub fn make(kind: Option<&str>, seed: u64, level: u64) -> Result<Puzzle> {
    let mut rng = Rng::new(seed);
    let kind = match kind {
        // The first ones are the simplest: is this line right?
        None => KINDS[rng.below((level as usize / 2 + 1).min(KINDS.len()))],
        Some(SECOND_LOOK) => SECOND_LOOK,
        Some(name) => match KINDS.iter().find(|kind| **kind == name) {
            Some(kind) => kind,
            None => return bad("we don't know that kind of puzzle"),
        },
    };
    let step = (level / PER_LEVEL).min(3) as usize;
    let (prompt, hint, ask) = match kind {
        "mistake" => mistake(&mut rng, step),
        "bad-line" => bad_line(&mut rng, step),
        "ruler" => ruler(&mut rng, step),
        "black-swan" => black_swan(&mut rng, step),
        "beads" => beads(&mut rng, step),
        "bad-row" => bad_row(&mut rng, step),
        _ => second_look(&mut rng, step),
    };
    // The name is a hash, so it gives nothing away.
    let name = Ref::of(format!("{kind} {seed} {level}").as_bytes()).to_string();
    Ok(Puzzle {
        id: format!("{kind}-{}", &name[7..23]),
        kind,
        prompt,
        hint,
        ask,
    })
}

type Made = (String, String, Ask);

impl Puzzle {
    /// What the page needs: `{id, kind, prompt, parts, answers}`.
    #[must_use]
    pub fn shown(&self) -> Json {
        self.shown_after(&[])
    }

    /// The same for a second look in which some results have been turned over.
    #[must_use]
    pub fn shown_after(&self, looked: &[String]) -> Json {
        let hint = self.hint.as_str();
        let mut answers = Json::Null;
        let (kind, parts) = match &self.ask {
            Ask::Pick { text, options, .. } => {
                let row = |(i, (label, _)): (usize, &(String, String))| object! {"value" => i.to_string(), "label" => label};
                answers = Json::Array(options.iter().enumerate().map(row).collect());
                ("choice", object! {"text" => text, "hint" => hint})
            }
            Ask::Number { from, to, .. } => (
                "number",
                object! {"min" => *from, "max" => *to, "hint" => hint},
            ),
            Ask::Beads { count, colours } => (
                "beads",
                object! {"count" => *count, "colours" => COLOURS[..*colours].to_vec(), "hint" => hint},
            ),
            Ask::Ruler { length, marks, .. } => (
                "ruler",
                object! {"length" => *length, "marks" => *marks, "hint" => hint},
            ),
            Ask::Look { items } => {
                let row = |item: &Item| {
                    let (name, shape, hue) = item.by;
                    let by = object! {
                        "id" => format!("practice-{shape}"), "name" => name, "me" => false, "seated" => true,
                        "mark" => object! {"shape" => shape, "hue" => hue},
                    };
                    let seen = looked.contains(&item.id).then_some(item.right);
                    object! {"id" => &item.id, "claim" => &item.claim, "by" => by, "seen" => seen}
                };
                let rows: Vec<Json> = items.iter().map(row).collect();
                let left = LOOKS.saturating_sub(looked.len());
                (SECOND_LOOK, object! {"items" => rows, "looks" => left})
            }
        };
        object! {
            "id" => &self.id, "kind" => kind, "prompt" => &self.prompt, "parts" => parts, "answers" => answers,
        }
    }

    /// Tell whether an answer is right. A wrong form is an error, a wrong answer is a verdict.
    pub fn judge(&self, answer: &Json) -> Result<Verdict> {
        match &self.ask {
            Ask::Pick { options, right, .. } => {
                let picked = answer.as_str().and_then(|text| text.parse::<usize>().ok());
                let Some((_, say)) = picked.and_then(|i| options.get(i)) else {
                    return bad("pick one of the answers");
                };
                Ok(Verdict::new(picked == Some(*right), true, say.clone()))
            }
            Ask::Number { claim, from, to } => {
                let Ok(n) =
                    uint(answer, *to)
                        .and_then(|n| if n < *from { bad("too small") } else { Ok(n) })
                else {
                    return bad(format!(
                        "pick a number from {} to {}",
                        grouped(*from),
                        grouped(*to)
                    ));
                };
                let (holds, say) = claim.try_at(n);
                Ok(Verdict::new(!holds, !holds, say))
            }
            Ask::Beads { count, colours } => {
                let beads = crate::read::small(answer, *count..=*count, *colours as u8 - 1)?;
                Ok(match evenly(&beads) {
                    Some(three) => {
                        let [a, b, c] = three.map(|i| i + 1);
                        let say = format!(
                            "Beads {a}, {b} and {c} have one colour and are evenly spaced."
                        );
                        Verdict::new(false, false, say).with("marks", Json::from(three.to_vec()))
                    }
                    None => {
                        Verdict::new(true, true, praise(*count, *colours)).with("marks", Json::Null)
                    }
                })
            }
            Ask::Ruler {
                length,
                marks,
                given,
            } => {
                let ruler = crate::read::numbers(answer, *marks..=*marks, *length)?;
                if !ruler.windows(2).all(|pair| pair[0] < pair[1]) {
                    return bad("the marks go up from left to right");
                }
                Ok(judge_ruler(&ruler, given))
            }
            Ask::Look { items } => judge_look(items, answer),
        }
    }

    /// Turn over one result of a second look. `looked` remembers which ones have been.
    pub fn look(&self, id: &str, looked: &mut Vec<String>) -> Result<Json> {
        let Ask::Look { items } = &self.ask else {
            return bad("there is nothing to turn over in this puzzle");
        };
        let Some(item) = items.iter().find(|item| item.id == id) else {
            return bad("that result is not on the desk");
        };
        if !looked.iter().any(|seen| seen == id) {
            if looked.len() >= LOOKS {
                return bad("you have used all your checks");
            }
            looked.push(id.to_owned());
        }
        let say = if item.right {
            "That one is right."
        } else {
            "That one is wrong."
        };
        Ok(object! {"right" => item.right, "looks" => LOOKS - looked.len(), "say" => say})
    }
}

fn judge_ruler(ruler: &[u64], given: &[u64]) -> Verdict {
    if let Some(mark) = given.iter().find(|mark| !ruler.contains(mark)) {
        return Verdict::new(
            false,
            false,
            format!("The mark at {mark} was given. It has to stay."),
        );
    }
    if let Some(gap) = repeated(ruler) {
        return Verdict::new(
            false,
            false,
            format!("The gap {gap} turns up twice. Move one mark."),
        );
    }
    let (steps, shortest) = (
        ruler[ruler.len() - 1] - ruler[0],
        u64::from(SHORTEST[ruler.len() - 1]),
    );
    let say = if steps == shortest {
        format!("Every gap is different, in {steps} steps. That is the shortest possible.")
    } else {
        format!("Every gap is different, in {steps} steps. The shortest possible is {shortest}.")
    };
    Verdict::new(true, true, say)
}

/// The Brier score: being sure and wrong costs the most, and saying what you really think does best.
fn judge_look(items: &[Item], answer: &Json) -> Result<Verdict> {
    let sure = |item: &Item| match answer.get(&item.id) {
        Some(value) => uint(value, 100),
        None => bad("say how sure you are of every result"),
    };
    let mut off = 0;
    for item in items {
        off += sure(item)?
            .abs_diff(if item.right { 100 } else { 0 })
            .pow(2);
    }
    // At most 10,000 for each result.
    let score = 100 - off.div_ceil(100 * items.len() as u64);
    let good = score >= GOOD_JUDGEMENT;
    let say = if good {
        "You doubted the right ones."
    } else {
        "Being sure and wrong costs the most. Being unsure costs little."
    };
    let row = |item: &Item| object! {"id" => &item.id, "right" => item.right, "why" => &item.why};
    let truth: Vec<Json> = items.iter().map(row).collect();
    let verdict = Verdict::new(good, true, format!("{score} out of 100. {say}"));
    Ok(verdict
        .with("score", Json::from(score))
        .with("truth", Json::from(truth)))
}

// --- claims in one line ---------------------------------------------------------------------------------------------

/// A line that is right or wrong, and why.
struct Line {
    claim: String,
    right: bool,
    why: String,
}

/// Digits in the raised form.
fn raised(n: u64) -> String {
    let digit = |c: char| {
        "⁰¹²³⁴⁵⁶⁷⁸⁹"
            .chars()
            .nth(c as usize - '0' as usize)
            .unwrap_or(c)
    };
    n.to_string().chars().map(digit).collect()
}

/// A small wrong number near the right one, as a slip of the pen would give.
fn slip(rng: &mut Rng, right: u64) -> u64 {
    let near = [
        right + 1,
        right + 2,
        right + 10,
        right.saturating_sub(1),
        right.saturating_sub(2),
        right.saturating_sub(10),
    ];
    let near: Vec<u64> = near.into_iter().filter(|n| *n > 0 && *n != right).collect();
    rng.pick(&near)
}

fn squares(rng: &mut Rng, step: usize, right: bool) -> Line {
    let most = [9, 12, 20, 30][step];
    let (a, b) = (
        2 + rng.below(most - 1) as u64,
        2 + rng.below(most - 1) as u64,
    );
    let sum = a * a + b * b;
    let told = if right { sum } else { slip(rng, sum) };
    let why = format!(
        "{} + {} is {}{}",
        a * a,
        b * b,
        sum,
        if right {
            ".".into()
        } else {
            format!(", not {told}.")
        }
    );
    Line {
        claim: format!("{a}² + {b}² = {told}"),
        right,
        why,
    }
}

fn primes(rng: &mut Rng, step: usize, right: bool) -> Line {
    let most = [60, 120, 250, 500][step];
    loop {
        // No even numbers and none that end in 5: those are caught without looking.
        let n = 11 + rng.below(most) as u64;
        let factor = (2..n).take_while(|d| d * d <= n).find(|d| n % d == 0);
        if n % 2 == 0 || n % 5 == 0 || factor.is_none() != right {
            continue;
        }
        let why = match factor {
            Some(d) => format!("{n} is {d} × {}.", n / d),
            None => {
                let last = (2..n)
                    .take_while(|d| d * d <= n)
                    .filter(|d| prime(*d))
                    .last()
                    .unwrap_or(2);
                format!("No prime up to {last} divides it, and the next one squared is already more than {n}.")
            }
        };
        return Line {
            claim: format!("{n} is prime."),
            right,
            why,
        };
    }
}

fn sums(rng: &mut Rng, step: usize, right: bool) -> Line {
    let n = 5 + rng.below([10, 20, 60, 100][step]) as u64;
    let sum = n * (n + 1) / 2;
    let told = if right { sum } else { slip(rng, sum) };
    let not = if right {
        String::new()
    } else {
        format!(", not {}", grouped(told))
    };
    Line {
        claim: format!("1 + 2 + 3 + ... + {n} = {}", grouped(told)),
        right,
        why: format!("It is {n} × {} ÷ 2, which is {}{not}.", n + 1, grouped(sum)),
    }
}

fn remainders(rng: &mut Rng, step: usize, right: bool) -> Line {
    let (base, power) = (
        2 + rng.below(2) as u64,
        4 + rng.below([3, 4, 5, 6][step]) as u32,
    );
    let (value, by) = (base.pow(power), 5 + 2 * rng.below(3) as u64);
    let left = value % by;
    let told = if right {
        left
    } else {
        (left + 1 + rng.below(by as usize - 1) as u64) % by
    };
    let not = if right {
        String::new()
    } else {
        format!(", not {told}")
    };
    Line {
        claim: format!(
            "Divide {base}{} by {by}, and {told} is left over.",
            raised(power.into())
        ),
        right,
        why: format!(
            "{base}{} is {}, and {} × {by} is {}. So {left} is left over{not}.",
            raised(power.into()),
            grouped(value),
            value / by,
            grouped(value / by * by)
        ),
    }
}

/// 4/n as three unit fractions, small enough to check with a pencil.
fn fractions(rng: &mut Rng, step: usize, right: bool) -> Line {
    let n = 3 + rng.below([10, 20, 30, 40][step]) as u64;
    let ways = straus::small(n, 60 * n);
    let [x, y, z] = ways[rng.below(ways.len())];
    let mut told = [x, y, z];
    while !right && sums_to(n, told) {
        told = [x, y, z];
        let i = 1 + rng.below(2);
        told[i] = slip(rng, told[i]).max(2);
    }
    let [a, b, c] = told;
    let common = [b, c]
        .into_iter()
        .fold(a, |all, d| all / crate::golomb::common(all, d) * d);
    let parts = [a, b, c].map(|d| (common / d).to_string()).join(" + ");
    let sum = common / a + common / b + common / c;
    let compare = if right { "is" } else { "is not" };
    Line {
        claim: format!("4/{n} = 1/{a} + 1/{b} + 1/{c}"),
        right,
        why: format!("In parts of {common}: {parts} = {sum}, and {sum}/{common} {compare} 4/{n}."),
    }
}

fn sums_to(n: u64, [x, y, z]: [u64; 3]) -> bool {
    4 * x * y * z == n * (y * z + x * z + x * y)
}

fn rulers(rng: &mut Rng, step: usize, right: bool) -> Line {
    let marks = 4 + step.min(2);
    let length = u64::from(SHORTEST[marks - 1]) + 3;
    loop {
        let ruler = any_ruler(rng, marks, length);
        let twice = repeated(&ruler);
        if twice.is_none() != right {
            continue;
        }
        let why = match twice {
            Some(gap) => {
                let pairs = pairs(&ruler, gap);
                format!("The gap {gap} is there twice: {pairs}.")
            }
            None => {
                let mut gaps: Vec<u64> = ruler
                    .iter()
                    .flat_map(|a| ruler.iter().filter(move |b| *b > a).map(move |b| b - a))
                    .collect();
                gaps.sort_unstable();
                format!("The gaps are {}.", joined(&gaps))
            }
        };
        return Line {
            claim: format!(
                "On a ruler with marks at {}, all gaps are different.",
                joined(&ruler)
            ),
            right,
            why,
        };
    }
}

fn any_ruler(rng: &mut Rng, marks: usize, length: u64) -> Vec<u64> {
    let mut inner: Vec<u64> = (1..length).collect();
    rng.shuffle(&mut inner);
    let mut ruler: Vec<u64> = [0, length]
        .into_iter()
        .chain(inner.into_iter().take(marks - 2))
        .collect();
    ruler.sort_unstable();
    ruler
}

fn pairs(ruler: &[u64], gap: u64) -> String {
    let from = ruler.iter().filter(|a| ruler.contains(&(*a + gap)));
    let pairs: Vec<String> = from.map(|a| format!("{a} to {}", a + gap)).collect();
    pairs.join(" and ")
}

fn joined(numbers: &[u64]) -> String {
    let texts: Vec<String> = numbers.iter().map(u64::to_string).collect();
    match texts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => texts.concat(),
    }
}

type Maker = fn(&mut Rng, usize, bool) -> Line;
const LINES: [Maker; 6] = [squares, sums, fractions, rulers, primes, remainders];

fn mistake(rng: &mut Rng, step: usize) -> Made {
    let right = rng.below(2) == 0;
    let line = LINES[rng.below((2 * step + 2).min(LINES.len()))](rng, step, right);
    let options = vec![
        ("It's right".to_owned(), line.why.clone()),
        ("It's wrong".to_owned(), line.why),
    ];
    let ask = Ask::Pick {
        text: line.claim,
        options,
        right: usize::from(!right),
    };
    (
        "Can you catch a mistake? Somebody claims this:".into(),
        String::new(),
        ask,
    )
}

fn bad_line(rng: &mut Rng, step: usize) -> Made {
    let make = LINES[rng.below((2 * step + 2).min(LINES.len()))];
    let count = 4;
    let wrong = rng.below(count);
    let mut lines: Vec<Line> = Vec::new();
    while lines.len() < count {
        let line = make(rng, step, lines.len() != wrong);
        if lines.iter().all(|other| other.claim != line.claim) {
            lines.push(line);
        }
    }
    let answer = lines[wrong].why.clone();
    let say = |(i, line): (usize, &Line)| {
        let say = if i == wrong {
            answer.clone()
        } else {
            format!(
                "That one is right: {} The wrong one is \"{}\": {answer}",
                line.why, lines[wrong].claim
            )
        };
        (line.claim.clone(), say)
    };
    let options = lines.iter().enumerate().map(say).collect();
    let ask = Ask::Pick {
        text: String::new(),
        options,
        right: wrong,
    };
    (
        "One of these four lines is wrong. Which one?".into(),
        String::new(),
        ask,
    )
}

// --- rulers and beads -----------------------------------------------------------------------------------------------

fn ruler(rng: &mut Rng, step: usize) -> Made {
    let marks = [4, 5, 5, 6][step];
    let shortest = u64::from(SHORTEST[marks - 1]);
    let length = shortest + rng.below([4, 4, 2, 3][step]) as u64;
    // One or two marks are given, taken from a ruler that works. So there is always an answer.
    let ruler = loop {
        let ruler = any_ruler(rng, marks, length);
        if repeated(&ruler).is_none() {
            break ruler;
        }
    };
    let mut given = ruler.clone();
    rng.shuffle(&mut given);
    given.truncate(1 + rng.below(2));
    given.sort_unstable();
    let there = if given.len() == 1 {
        "One is given"
    } else {
        "Two are given"
    };
    let prompt = format!(
        "Put {marks} marks on the ruler so that every gap between two marks is different. {there}, at {}.",
        joined(&given)
    );
    let hint = "Marks at 0, 1 and 2 fail: the gap 1 turns up twice. Every pair of marks counts, not only neighbours.";
    (
        prompt,
        hint.into(),
        Ask::Ruler {
            length,
            marks,
            given,
        },
    )
}

const COLOURS: [&str; 3] = ["reed", "gold", "blue"];
/// With this many beads nobody can avoid three evenly spaced ones: van der Waerden numbers for 2 and 3 colours.
/// <https://oeis.org/A005346>
const TOO_MANY: [usize; 2] = [9, 27];

fn beads(rng: &mut Rng, step: usize) -> Made {
    let colours = 2 + usize::from(step > 1);
    let count = if colours == 2 {
        5 + rng.below(4)
    } else {
        10 + rng.below(6)
    };
    let prompt = format!("Colour {count} beads so that no three of one colour are evenly spaced.");
    let hint = "Beads 1, 3 and 5 are evenly spaced. So are 2, 3 and 4.";
    (prompt, hint.into(), Ask::Beads { count, colours })
}

/// The first three beads of one colour that are evenly spaced.
fn evenly(beads: &[u8]) -> Option<[usize; 3]> {
    (1..beads.len())
        .flat_map(|gap| {
            (0..beads.len().saturating_sub(2 * gap)).map(move |a| [a, a + gap, a + 2 * gap])
        })
        .find(|[a, b, c]| beads[*a] == beads[*b] && beads[*b] == beads[*c])
}

fn praise(count: usize, colours: usize) -> String {
    let most = TOO_MANY[colours - 2];
    format!("That works for {count} beads. With {most} beads nobody can do it, and that is proved.")
}

// --- a test list with one test copied wrong ------------------------------------------------------------------------

/// A perfect list for 3 or 4 settings with 3 positions, and for 4 settings with 2: every two settings meet in every
/// way. One position of one test is changed. Exactly one test can be put right, and the family's check says so.
fn bad_row(rng: &mut Rng, step: usize) -> Made {
    let (settings, positions) = [(3, 3), (4, 3), (4, 3), (4, 3)][step];
    let cell = crate::covering::Cell::new([2, settings, positions, positions * positions])
        .expect("a small cell");
    let mut rows = crate::covering::polynomials(&cell).expect("a prime number of positions");
    rng.shuffle(&mut rows);
    // Renaming the positions of a setting keeps the list perfect and makes every puzzle look different.
    let names: Vec<Vec<u8>> = (0..settings)
        .map(|_| {
            let mut name: Vec<u8> = (0..positions as u8).collect();
            rng.shuffle(&mut name);
            name
        })
        .collect();
    for row in &mut rows {
        for (c, level) in row.iter_mut().enumerate() {
            *level = names[c][usize::from(*level)];
        }
    }
    loop {
        let (r, c) = (rng.below(rows.len()), rng.below(settings as usize));
        let mut wrong = rows.clone();
        wrong[r][c] = (wrong[r][c] + 1 + rng.below(positions as usize - 1) as u8) % positions as u8;
        if fixable(&cell, &wrong) == vec![r] {
            return test_list(&wrong, r, c, rows[r][c]);
        }
    }
}

/// The tests that can be changed so that the list covers everything.
fn fixable(cell: &crate::covering::Cell, rows: &[Vec<u8>]) -> Vec<usize> {
    let (k, v) = (cell.settings, usize::from(cell.positions));
    (0..rows.len())
        .filter(|r| {
            (0..v.pow(k as u32)).any(|n| {
                let mut trial = rows.to_vec();
                trial[*r] = (0..k).map(|c| (n / v.pow(c as u32) % v) as u8).collect();
                crate::covering::gap(cell, &trial).is_none()
            })
        })
        .collect()
}

fn test_list(rows: &[Vec<u8>], wrong: usize, setting: usize, was: u8) -> Made {
    let letters = ["A", "B", "C", "D"];
    let line = |row: &Vec<u8>| {
        row.iter()
            .zip(letters)
            .map(|(level, name)| format!("{name}{level}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let options = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let say = if i == wrong {
                format!("Yes. Setting {} should be {was} there, and then every two settings meet in every way.", letters[setting])
            } else {
                format!("Not that one. Test {} is the one: setting {} should be {was} there.", wrong + 1, letters[setting])
            };
            (format!("Test {}: {}", i + 1, line(row)), say)
        })
        .collect();
    let prompt = "These tests should make every two settings meet in every combination of their positions. One test was \
                  copied down wrong. Which one?";
    let hint =
        "Look at two settings at a time, like A and B, and list the pairs of positions you see.";
    (
        prompt.into(),
        hint.into(),
        Ask::Pick {
            text: String::new(),
            options,
            right: wrong,
        },
    )
}

// --- black swans ----------------------------------------------------------------------------------------------------

/// Claims about every number of a range. Each breaks somewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claim {
    ThreeSquares,
    TwoSquaresOrPrime,
    PrimeAndPower,
    Quadratic(u64),
    EvenDivisors,
    PrimeAndSquare,
}

const CLAIMS: [Claim; 8] = [
    Claim::ThreeSquares,
    Claim::EvenDivisors,
    Claim::TwoSquaresOrPrime,
    Claim::Quadratic(11),
    Claim::Quadratic(17),
    Claim::PrimeAndSquare,
    Claim::Quadratic(41),
    Claim::PrimeAndPower,
];

fn prime(n: u64) -> bool {
    n > 1 && (2..n).take_while(|d| d * d <= n).all(|d| n % d > 0)
}

fn root(n: u64) -> Option<u64> {
    (0..=n).take_while(|a| a * a <= n).find(|a| a * a == n)
}

impl Claim {
    fn say(self, from: u64, to: u64) -> (String, &'static str) {
        let (from, to) = (grouped(from), grouped(to));
        match self {
            Self::ThreeSquares => (
                format!("Somebody says every number from {from} to {to} is three square numbers added together (0 counts). Find one that isn't."),
                "6 works: 4 + 1 + 1. So does 10: 9 + 1 + 0.",
            ),
            Self::TwoSquaresOrPrime => (
                format!("Somebody says every number from {from} to {to} is a prime, or two square numbers added together (0 counts). Find one that is neither."),
                "7 is prime. 8 is 4 + 4, and 9 is 9 + 0.",
            ),
            Self::PrimeAndPower => (
                format!("Somebody says every odd number from {from} to {to} is a prime plus a power of two (1, 2, 4, 8, ...). Find one that isn't."),
                "9 works: 7 + 2. So does 21: 13 + 8, or 5 + 16.",
            ),
            Self::Quadratic(plus) => (
                format!("Somebody says n × n + n + {plus} is prime for every n from {from} to {to}. Find an n where it isn't."),
                "It works again and again. Look for an n that makes every part a multiple of the same number.",
            ),
            Self::EvenDivisors => (
                format!("Somebody says every number from {from} to {to} has an even number of divisors. Find one that doesn't."),
                "6 has four: 1, 2, 3 and 6. Divisors come in pairs, 1 with 6 and 2 with 3. When is a pair not a pair?",
            ),
            Self::PrimeAndSquare => (
                format!("Somebody says every number from {from} to {to} is a prime plus a square number (0 counts). Find one that isn't."),
                "11 is 11 + 0. 12 is 11 + 1. 15 is 11 + 4.",
            ),
        }
    }

    /// Whether the claim holds at one number, and the reason.
    fn try_at(self, n: u64) -> (bool, String) {
        let small = |most: u64| (0..=most).take_while(move |a| a * a <= most);
        match self {
            Self::ThreeSquares => {
                let way = small(n).find_map(|a| small(n - a * a).find_map(|b| root(n - a * a - b * b).map(|c| (a, b, c))));
                match way {
                    Some((a, b, c)) => (true, format!("{n} is {} + {} + {}. Try another.", a * a, b * b, c * c)),
                    None => (false, format!("No three squares make {n}. One case is enough, and the claim falls.")),
                }
            }
            Self::TwoSquaresOrPrime => {
                let way = small(n).find_map(|a| root(n - a * a).map(|b| (a, b)));
                match way {
                    _ if prime(n) => (true, format!("{n} is prime. Try another.")),
                    Some((a, b)) => (true, format!("{n} is {} + {}. Try another.", a * a, b * b)),
                    None => (false, format!("{n} is not prime, and no two squares make it. One case is enough, and the claim falls.")),
                }
            }
            Self::PrimeAndPower => {
                if n % 2 == 0 {
                    return (true, format!("{n} is even, and the claim is about odd numbers."));
                }
                match (0..64).map(|k| 1_u64 << k).take_while(|p| *p < n).find(|p| prime(n - p)) {
                    Some(p) => (true, format!("{n} is {} + {p}, and {} is prime. Try another.", n - p, n - p)),
                    None => (false, format!("Take any power of two away from {n}, and what is left is never prime. The claim falls.")),
                }
            }
            Self::Quadratic(plus) => {
                let value = n * n + n + plus;
                match (2..value).take_while(|d| d * d <= value).find(|d| value % d == 0) {
                    None => (true, format!("For n = {n} it is {}, and that is prime. Try another.", grouped(value))),
                    Some(d) => (false, format!("For n = {n} it is {}, which is {d} × {}. The claim falls.", grouped(value), value / d)),
                }
            }
            Self::EvenDivisors => {
                let count = (1..=n).filter(|d| n % d == 0).count();
                if count % 2 == 0 {
                    (true, format!("{n} has {count} divisors. Try another."))
                } else {
                    (false, format!("{n} has {count} divisors. It is a square, so one divisor is its own partner. The claim falls."))
                }
            }
            Self::PrimeAndSquare => match small(n).find(|a| prime(n - a * a)) {
                Some(a) => (true, format!("{n} is {} + {}, and {} is prime. Try another.", n - a * a, a * a, n - a * a)),
                None => (false, format!("Take any square away from {n}, and what is left is never prime. The claim falls.")),
            },
        }
    }

    /// A range where between one and four numbers break it.
    fn range(self, rng: &mut Rng) -> (u64, u64) {
        let (low, high, width) = match self {
            Self::ThreeSquares => (1, 120, 25),
            Self::TwoSquaresOrPrime => (2, 60, 8),
            Self::PrimeAndPower => (3, 400, 90),
            Self::Quadratic(plus) => (0, plus + 4, plus),
            Self::EvenDivisors => (10, 240, 30),
            Self::PrimeAndSquare => (2, 90, 25),
        };
        loop {
            let from = low + rng.below((high - low) as usize) as u64;
            let to = from + width / 2 + rng.below(width as usize) as u64;
            let breaks = (from..=to).filter(|n| !self.try_at(*n).0).count();
            if (1..=4).contains(&breaks) {
                return (from, to);
            }
        }
    }
}

fn black_swan(rng: &mut Rng, step: usize) -> Made {
    let claim = CLAIMS[rng.below([3, 5, 7, 8][step])];
    let (from, to) = claim.range(rng);
    let (prompt, hint) = claim.say(from, to);
    (prompt, hint.into(), Ask::Number { claim, from, to })
}

// --- second look ----------------------------------------------------------------------------------------------------

/// Made-up birds: name, shape and colour. The prompt says that the desk is practice.
const BIRDS: [(&str, u64, u64); 6] = [
    ("Quiet Heron", 0, 215),
    ("Patient Curlew", 5, 60),
    ("Amber Owl", 4, 85),
    ("Early Wren", 7, 345),
    ("Late Kingfisher", 3, 235),
    ("Hasty Teal", 1, 185),
];

fn second_look(rng: &mut Rng, step: usize) -> Made {
    // At least one is right and at least one is wrong, and nobody is told how many.
    let wrong = 1 + rng.below(4);
    let mut truth: Vec<bool> = (0..5).map(|i| i >= wrong).collect();
    rng.shuffle(&mut truth);
    let (mut makers, mut birds) = (LINES.to_vec(), BIRDS.to_vec());
    rng.shuffle(&mut makers);
    rng.shuffle(&mut birds);
    // Harder than the single lines at the same level: here one may be unsure.
    let step = (step + 1).min(3);
    let items = truth.into_iter().enumerate().map(|(i, right)| {
        let line = makers[i](rng, step, right);
        Item {
            id: ["a", "b", "c", "d", "e"][i].to_owned(),
            claim: line.claim,
            by: birds[i],
            right: line.right,
            why: line.why,
        }
    });
    let ask = Ask::Look {
        items: items.collect(),
    };
    (
        "Five practice results are on your desk. Some are right and some are wrong.".into(),
        String::new(),
        ask,
    )
}

/// Text or a value inside `parts` would give the answer away if it were one of these.
#[cfg(test)]
const SECRETS: [&str; 5] = ["right", "why", "truth", "wrong", "answer"];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// All answers a person could give, and how many of them are right.
    fn right_answers(puzzle: &Puzzle) -> usize {
        let right = |answer: Json| puzzle.judge(&answer).unwrap().right;
        match &puzzle.ask {
            Ask::Pick { options, .. } => (0..options.len())
                .filter(|i| right(Json::from(i.to_string())))
                .count(),
            Ask::Number { from, to, .. } => (*from..=*to).filter(|n| right(Json::from(*n))).count(),
            // One is enough here.
            Ask::Beads { count, colours } => {
                let mut beads = Vec::new();
                assert!(colour(&mut beads, *count, *colours as u8));
                usize::from(right(Json::from(
                    beads.into_iter().map(u64::from).collect::<Vec<_>>(),
                )))
            }
            Ask::Ruler {
                length,
                marks,
                given,
            } => {
                // Every set of marks that keeps the given ones, until one is right.
                let rest: Vec<u64> = (0..=*length).filter(|at| !given.contains(at)).collect();
                let mut pick: Vec<usize> = (0..marks - given.len()).collect();
                loop {
                    let mut ruler: Vec<u64> = given
                        .iter()
                        .copied()
                        .chain(pick.iter().map(|i| rest[*i]))
                        .collect();
                    ruler.sort_unstable();
                    if right(Json::from(ruler)) {
                        break 1;
                    }
                    let k = pick.len();
                    let Some(i) = (0..k).rev().find(|i| pick[*i] < rest.len() - k + i) else {
                        break 0;
                    };
                    pick[i] += 1;
                    for j in i + 1..k {
                        pick[j] = pick[j - 1] + 1;
                    }
                }
            }
            Ask::Look { .. } => 1,
        }
    }

    fn colour(beads: &mut Vec<u8>, count: usize, colours: u8) -> bool {
        if beads.len() == count {
            return true;
        }
        for colour_here in 0..colours {
            beads.push(colour_here);
            if evenly(beads).is_none() && colour(beads, count, colours) {
                return true;
            }
            beads.pop();
        }
        false
    }

    fn keys(value: &Json, out: &mut Vec<String>) {
        match value {
            Json::Object(map) => map.iter().for_each(|(key, value)| {
                out.push(key.clone());
                keys(value, out);
            }),
            Json::Array(items) => items.iter().for_each(|item| keys(item, out)),
            _ => {}
        }
    }

    #[test]
    fn two_hundred_of_every_kind_have_the_promised_number_of_answers() {
        for kind in KINDS {
            let mut different = BTreeSet::new();
            for seed in 0..200 {
                let puzzle = make(Some(kind), seed, seed % 24).unwrap();
                let count = right_answers(&puzzle);
                match puzzle.ask {
                    Ask::Pick { .. } => assert_eq!(count, 1, "{puzzle:?}"),
                    Ask::Number { .. } => assert!((1..=4).contains(&count), "{puzzle:?}"),
                    _ => assert!(count > 0, "{puzzle:?}"),
                }
                assert_eq!(puzzle, make(Some(kind), seed, seed % 24).unwrap());
                different.insert(format!(
                    "{:?}",
                    Puzzle {
                        id: String::new(),
                        ..puzzle
                    }
                    .shown()
                ));
            }
            // Beads come in ten shapes, rulers in fewer than a hundred. The others hardly ever repeat.
            let least = match kind {
                "beads" => 8,
                "ruler" => 60,
                _ => 150,
            };
            assert!(different.len() >= least, "{kind}: {}", different.len());
        }
    }

    #[test]
    fn what_is_shown_does_not_tell_the_answer() {
        for kind in KINDS.iter().chain([&SECOND_LOOK]) {
            for seed in 0..200 {
                let puzzle = make(Some(kind), seed, 30).unwrap();
                let shown = puzzle.shown();
                let mut names = Vec::new();
                keys(&shown, &mut names);
                assert!(
                    names.iter().all(|name| !SECRETS.contains(&name.as_str())),
                    "{names:?}"
                );
                // Two puzzles that differ only in the truth look the same, but for the name.
                if let Ask::Pick {
                    text,
                    options,
                    right,
                } = &puzzle.ask
                {
                    let other = Ask::Pick {
                        text: text.clone(),
                        options: options.clone(),
                        right: (right + 1) % options.len(),
                    };
                    let twin = Puzzle {
                        ask: other,
                        ..puzzle.clone()
                    };
                    assert_eq!(twin.shown(), shown);
                }
                if let Ask::Look { items } = &puzzle.ask {
                    let items = items
                        .iter()
                        .map(|item| Item {
                            right: !item.right,
                            why: String::new(),
                            ..item.clone()
                        })
                        .collect();
                    let twin = Puzzle {
                        ask: Ask::Look { items },
                        ..puzzle.clone()
                    };
                    assert_eq!(twin.shown(), shown);
                }
            }
        }
    }

    #[test]
    fn every_fraction_puzzle_has_an_answer_with_small_numbers() {
        // The puzzles take n from 3 to 42 and denominators up to 60 n.
        assert!((3..=42).all(|n| !straus::small(n, 60 * n).is_empty()));
    }

    #[test]
    fn a_second_look_pays_for_honest_doubt() {
        for seed in 0..200 {
            let puzzle = make(Some(SECOND_LOOK), seed, 0).unwrap();
            let Ask::Look { items } = &puzzle.ask else {
                unreachable!()
            };
            let wrong = items.iter().filter(|item| !item.right).count();
            assert!((1..=4).contains(&wrong));
            let judge = |sure: &dyn Fn(&Item) -> u64| {
                let answer = items
                    .iter()
                    .map(|item| (item.id.clone(), Json::from(sure(item))))
                    .collect();
                puzzle.judge(&Json::Object(answer)).unwrap()
            };
            let score =
                |verdict: &Verdict| verdict.shown.get("score").and_then(Json::as_u64).unwrap();
            let sure = judge(&|item| if item.right { 100 } else { 0 });
            assert!(sure.right && score(&sure) == 100);
            let backwards = judge(&|item| if item.right { 0 } else { 100 });
            assert!(!backwards.right && score(&backwards) == 0);
            assert_eq!(score(&judge(&|_| 50)), 75);
            assert_eq!(score(&judge(&|item| if item.right { 70 } else { 30 })), 91);
            // Turning two over and shrugging at the rest is not enough.
            let seen = [&items[0].id, &items[1].id];
            let shrug = judge(&|item| {
                if !seen.contains(&&item.id) {
                    50
                } else if item.right {
                    100
                } else {
                    0
                }
            });
            assert!(!shrug.right);
        }
    }

    #[test]
    fn only_two_results_can_be_turned_over() {
        let puzzle = make(Some(SECOND_LOOK), 4, 0).unwrap();
        let mut looked = Vec::new();
        assert_eq!(
            puzzle.look("a", &mut looked).unwrap().get("looks"),
            Some(&Json::from(1_u64))
        );
        puzzle.look("a", &mut looked).unwrap();
        puzzle.look("c", &mut looked).unwrap();
        assert!(puzzle.look("b", &mut looked).is_err());
        assert!(puzzle.look("z", &mut looked).is_err());
        assert_eq!(looked, ["a", "c"]);
        let shown = puzzle.shown_after(&looked);
        assert_eq!(
            shown.get("parts").and_then(|p| p.get("looks")),
            Some(&Json::from(0_u64))
        );
        assert!(make(Some("ruler"), 1, 0)
            .unwrap()
            .look("a", &mut Vec::new())
            .is_err());
    }

    #[test]
    fn an_answer_of_the_wrong_form_is_an_error_and_not_a_verdict() {
        let odd = [
            Json::Null,
            Json::from(-1_i64),
            Json::from("x"),
            Json::from(u64::MAX),
            Json::Float(1.5),
            Json::Array(vec![]),
            Json::from(vec![9_u64; 400]),
            object! {"a" => 101_u64},
        ];
        for kind in KINDS.iter().chain([&SECOND_LOOK]) {
            for seed in 0..20 {
                let puzzle = make(Some(kind), seed, 20).unwrap();
                assert!(
                    odd.iter().all(|answer| puzzle.judge(answer).is_err()),
                    "{kind}"
                );
            }
        }
        assert!(make(Some("wallet"), 0, 0).is_err());
    }
}
