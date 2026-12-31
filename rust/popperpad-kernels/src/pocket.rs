//! Problems whose check is a program in the small language of `popperpad-pocket`, written by the host.
//!
//! For every play but the level field: `{"check": program, "find": program | null, "args": [...], "work": fuel,
//! "search": fuel, "memory": cells, "size": units}`. The check is `main(answer, piece, *args)` and gives the score, or
//! units for a sweep, or fails with a reason. The search, if the host wrote one, is `main(piece, *args)` and gives an
//! answer. `memory` is for the check: a search has [`SEARCH_MEMORY`]. Every run counts its fuel exactly, so the host knows
//! what a check costs before anybody plays.
//!
//! Checks run in the program of everybody who reads a game, and a stranger wrote them. So the limits below are for the
//! slowest programs we know how to write, which `popperpad-pocket/tests/worst.rs` measures.
//!
//! For a level field: `{"make": program, "check": program, "args": [...], "cases": n, "fuel": fuel, "work": fuel,
//! "memory": cells, "starter": text}`. The answer is a program `main(case)`. After the lock, the draw gives one number
//! for each case, `make` turns it into the case `main(number, index, *args)`, the answer runs on it with the same fuel
//! for everybody, and `check` marks the result `main(case, result, *args)`. The score is the sum of the marks. An answer
//! that fails or runs out of fuel on a case gets 0 for it.

use crate::rng::Rng;
use crate::{field, written, Cut, Family, Found, Progress, Search, Use};
use popperpad_commons::seed::{step as next_draw, Bytes};
use popperpad_commons::terms::Play;
use popperpad_commons::value::{bad, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use popperpad_pocket::{compile, run, Limits, Machine, Program, Value};

/// Cells of 16 bytes for one run of anything that is checked: half a megabyte, which fits into the fast memory next to a
/// core. A program that jumps around in more has to wait for the slow memory, 60 to 200 nanoseconds for one step.
const MOST_MEMORY: u64 = 1 << 15;
/// The slowest step within [`MOST_MEMORY`], measured on a core with 2 GHz. Most programs need 1 to 3.
const SLOWEST: u64 = 16;
/// Fuel for one run of a check or a case: a third of a second for the slowest program, and 0.05 seconds for most.
const MOST_WORK: u64 = 20_000_000;
/// Fuel for all runs of one entry of a level field together: two seconds for the slowest programs.
const MOST_FIELD: u64 = 120_000_000;
/// A host's search may run for days. Its fuel only bounds the work, nothing is checked with it.
const MOST_SEARCH: u64 = 1 << 50;
/// Cells for a search, which runs in a locked process of its own: 16 MiB, and up to three times that while a list grows.
const SEARCH_MEMORY: u64 = 1 << 20;
/// Cases of one draw. More make the luck of the draw smaller but the check slower.
const MOST_CASES: u64 = 64;
/// One mark. Sixty-four of them still fit into a number of the commons.
const MOST_MARK: i64 = 1 << 40;
/// Text of the starting program shown in the editor.
const MOST_STARTER: usize = 4_000;
/// Characters of a program that are shown: about 400 lines, more than most people write.
const MOST_SHOWN: usize = 16_000;
/// Characters of another answer that are shown: a screen of text.
const MOST_ANSWER: usize = 4_000;

pub struct Pocket;

/// The source of a level-field answer, turned into the form that is sent.
pub fn program(source: &str) -> Result<Json> {
    Ok(compile(source)?.to_json())
}

/// The programs in the settings of a problem of this family, as text for people: what each is for (`make`, `check`,
/// `find`, `starter`) and its source. Settings of other families have none.
pub fn listing(params: &Json) -> Vec<(&'static str, String)> {
    let trees = ["make", "check", "find"].into_iter().filter_map(|name| {
        let program = Program::from_json(params.get(name)?).ok()?;
        Some((name, program.source()))
    });
    let mut out: Vec<_> = trees.collect();
    // The starting program is kept as it was written, because it is there to be changed.
    let starter = params.get("starter").and_then(Json::as_str);
    if let Some(starter) = starter.filter(|_| !out.is_empty()) {
        out.push(("starter", starter.to_owned()));
    }
    out
}

/// The first lines of a program, and how many are missing.
fn shown(source: &str) -> String {
    let Some((end, _)) = source.char_indices().nth(MOST_SHOWN) else {
        return source.to_owned();
    };
    let end = source[..end].rfind('\n').map_or(0, |at| at + 1);
    let left = source[end..].lines().count();
    format!(
        "{}# ... {} more lines\n",
        &source[..end],
        crate::grouped(left as u64)
    )
}

enum Settings {
    Plain(Plain),
    Field(Field),
}

struct Plain {
    check: Program,
    find: Option<Program>,
    args: Vec<Value>,
    work: u64,
    search: u64,
    memory: u64,
    size: u64,
}

struct Field {
    make: Program,
    check: Program,
    args: Vec<Value>,
    cases: u64,
    fuel: u64,
    work: u64,
    memory: u64,
    starter: String,
}

fn values(value: &Json) -> Result<Vec<Value>> {
    let list = crate::read::items(value, 0..=16)?;
    list.iter().map(Value::try_from).collect()
}

fn takes(program: &Program, count: usize, what: &str) -> Result<()> {
    if program.takes().len() != count {
        return bad(format!("{what} takes {count} values"));
    }
    Ok(())
}

fn settings(params: &Json) -> Result<Settings> {
    if params.get("make").is_some() {
        let names = [
            "make", "check", "args", "cases", "fuel", "work", "memory", "starter",
        ];
        let fields = Fields::of(params, &names, "level field")?;
        let args = values(fields.at("args"))?;
        let field = Field {
            make: Program::from_json(fields.at("make"))?,
            check: Program::from_json(fields.at("check"))?,
            cases: fields.between("cases", 1, MOST_CASES)?,
            fuel: fields.between("fuel", 1, MOST_WORK)?,
            work: fields.between("work", 1, MOST_WORK)?,
            memory: fields.between("memory", 1, MOST_MEMORY)?,
            starter: fields.text("starter", 0, MOST_STARTER)?,
            args,
        };
        takes(
            &field.make,
            2 + field.args.len(),
            "the program that makes cases",
        )?;
        takes(&field.check, 2 + field.args.len(), "the check")?;
        if field.steps() > MOST_FIELD {
            return bad(format!(
                "all cases of one entry together may use at most {} steps: take fewer cases, or fewer steps for each",
                crate::grouped(MOST_FIELD)
            ));
        }
        return Ok(Settings::Field(field));
    }
    let names = ["check", "find", "args", "work", "search", "memory", "size"];
    let fields = Fields::of(params, &names, "problem with its own check")?;
    let find = match fields.at("find") {
        Json::Null => None,
        tree => Some(Program::from_json(tree)?),
    };
    let plain = Plain {
        check: Program::from_json(fields.at("check"))?,
        find,
        args: values(fields.at("args"))?,
        work: fields.between("work", 1, MOST_WORK)?,
        search: fields.between("search", 1, MOST_SEARCH)?,
        memory: fields.between("memory", 1, MOST_MEMORY)?,
        size: fields.between("size", 1, 1 << 32)?,
    };
    takes(&plain.check, 2 + plain.args.len(), "the check")?;
    if let Some(find) = &plain.find {
        takes(find, 1 + plain.args.len(), "the search")?;
    }
    Ok(Settings::Plain(plain))
}

fn piece(shard: Option<u64>) -> Value {
    Value::Int(shard.map_or(-1, |shard| shard as i64))
}

fn with(first: Vec<Value>, args: &[Value]) -> Vec<Value> {
    first.into_iter().chain(args.iter().cloned()).collect()
}

/// A score from a program: a whole number from 0 up.
fn whole(value: &Value, most: i64) -> Result<u64> {
    match value.as_int() {
        Some(n) if (0..=most).contains(&n) => Ok(n as u64),
        _ => bad("the check gave something other than a whole number from 0 up"),
    }
}

impl Plain {
    fn score(&self, shard: Option<u64>, answer: &Json) -> Result<u64> {
        let answer = Value::try_from(answer)?;
        let args = with(vec![answer, piece(shard)], &self.args);
        let ran = run(&self.check, &args, Limits::new(self.work, self.memory))?;
        whole(&ran.value, MAX_INT as i64)
    }
}

impl Field {
    /// The most fuel one entry can use: each case is made, played and marked.
    fn steps(&self) -> u64 {
        self.cases * (self.fuel + 2 * self.work)
    }

    /// The number behind each case: the draw, stepped once more for each.
    fn numbers(&self, seed: &Bytes) -> Vec<i64> {
        let mut at = *seed;
        (0..self.cases)
            .map(|_| {
                at = next_draw(&at);
                // 48 bits: positive, and exact in every language.
                i64::from_be_bytes([0, 0, at[0], at[1], at[2], at[3], at[4], at[5]])
            })
            .collect()
    }

    fn score(&self, answer: &Json, seed: &Bytes) -> Result<u64> {
        let program = Program::from_json(answer)?;
        takes(&program, 1, "a program for this field")?;
        let mut total = 0;
        for (index, number) in self.numbers(seed).into_iter().enumerate() {
            let args = with(
                vec![Value::Int(number), Value::Int(index as i64)],
                &self.args,
            );
            let case = run(&self.make, &args, Limits::new(self.work, self.memory))?.value;
            let Ok(result) = run(
                &program,
                std::slice::from_ref(&case),
                Limits::new(self.fuel, self.memory),
            ) else {
                continue;
            };
            let args = with(vec![case, result.value], &self.args);
            if let Ok(marked) = run(&self.check, &args, Limits::new(self.work, self.memory)) {
                total += whole(&marked.value, MOST_MARK).unwrap_or(0);
            }
        }
        Ok(total)
    }
}

impl Family for Pocket {
    fn name(&self) -> &'static str {
        "pocket"
    }

    fn title(&self) -> &'static str {
        "Your own problem, with your own check"
    }

    fn about(&self) -> &'static str {
        "The host writes the check as a small program that can count and compare and nothing else. Everybody runs the same \
         check with the same steps, so everybody agrees on every answer. What it is good for is what the host says, and \
         nothing here can vouch for that."
    }

    fn uses(&self) -> &'static [Use] {
        &[
            Use::Game(Play::Sweep),
            Use::Game(Play::Relay),
            Use::Game(Play::Duel),
            Use::Game(Play::Field),
            Use::Order,
        ]
    }

    fn admit(&self, params: &Json) -> Result<()> {
        settings(params).map(|_| ())
    }

    fn fits(&self, play: Play, params: &Json) -> Result<()> {
        if (play == Play::Field) != params.get("make").is_some() {
            return bad("a level field makes its own cases, and only a level field does");
        }
        Ok(())
    }

    fn cut(&self, params: &Json) -> Result<Cut> {
        match settings(params)? {
            Settings::Plain(plain) => Ok(Cut {
                size: plain.size,
                count: MAX_INT,
            }),
            Settings::Field(_) => bad("a level field is not dealt out in pieces"),
        }
    }

    fn check(
        &self,
        params: &Json,
        shard: Option<u64>,
        answer: &Json,
        seed: Option<&Bytes>,
    ) -> Result<u64> {
        match settings(params)? {
            Settings::Plain(plain) => plain.score(shard, answer),
            Settings::Field(field) => match seed {
                Some(seed) => field.score(answer, seed),
                None => bad("a level field is scored on cases drawn after the lock"),
            },
        }
    }

    fn find(
        &self,
        params: &Json,
        shard: Option<u64>,
        seed: u64,
        start: Option<&Json>,
    ) -> Result<Box<dyn Search>> {
        match settings(params)? {
            Settings::Plain(plain) => {
                let Some(find) = &plain.find else {
                    return bad("the host wrote no search for this problem");
                };
                let args = with(vec![piece(shard)], &plain.args);
                let machine = Machine::start(find, &args, plain.search, SEARCH_MEMORY)?;
                Ok(Box::new(Run {
                    machine,
                    plain,
                    shard,
                    found: None,
                    over: false,
                    done: 0,
                }))
            }
            Settings::Field(field) => {
                // The starting program, or the one already sent, scored on a practice draw.
                let answer = match start {
                    Some(answer) => answer.clone(),
                    None => program(&field.starter)?,
                };
                let mut draw = [0; 32];
                draw[..8].copy_from_slice(&Rng::new(seed).word().to_be_bytes());
                let score = field.score(&answer, &draw)?;
                Ok(Box::new(Ready(Some(Found { answer, score }))))
            }
        }
    }

    fn picture(&self, params: &Json, _shard: Option<u64>, answer: &Json) -> Result<Json> {
        let text = match settings(params)? {
            Settings::Field(_) => shown(&Program::from_json(answer)?.source()),
            Settings::Plain(_) => {
                let text =
                    popperpad_core::json::dumps(answer, popperpad_core::json::Layout::Canonical)?;
                match text.char_indices().nth(MOST_ANSWER) {
                    None => text,
                    Some((end, _)) => format!(
                        "{} ... {} more characters",
                        &text[..end],
                        crate::grouped(text[end..].chars().count() as u64)
                    ),
                }
            }
        };
        Ok(object! {"kind" => "text", "text" => text})
    }

    fn example(&self) -> Json {
        let check = program("def main(answer, piece, goal):\n    assert answer * answer == goal, \"that is not the root\"\n    return 1\n");
        object! {
            "check" => check.unwrap_or(Json::Null), "find" => Json::Null, "args" => vec![144_u64], "work" => 1_000_u64,
            "search" => 1_000_u64, "memory" => 1_000_u64, "size" => 1_u64,
        }
    }

    fn estimate(&self, params: &Json, _shard: Option<u64>) -> u64 {
        match settings(params) {
            // Most searches take one or two nanoseconds for a step.
            Ok(Settings::Plain(plain)) => 1 + plain.search / 700_000_000,
            Ok(Settings::Field(field)) => 1 + field.steps() * SLOWEST / 1_000_000_000,
            Err(_) => 0,
        }
    }

    fn piece(&self) -> &'static str {
        "case"
    }

    fn cause(&self) -> &'static str {
        "As the host says"
    }

    fn describe(&self, params: &Json, shard: Option<u64>) -> String {
        match (settings(params), shard) {
            (Ok(Settings::Field(field)), _) => {
                format!("Running a program on {} drawn cases", field.cases)
            }
            (Ok(Settings::Plain(_)), Some(shard)) => {
                format!("Running the host's search for piece {}", shard + 1)
            }
            _ => "Running the host's search".to_owned(),
        }
    }

    fn measure(&self) -> &'static str {
        "points"
    }

    fn words(&self, _params: &Json, score: u64) -> String {
        format!("{} points", crate::grouped(score))
    }

    fn fields(&self) -> Json {
        Json::Array(vec![
            written(
                "check",
                "The check",
                "long",
                "A program: def main(answer, piece, ...) returns a whole number.",
            ),
            written(
                "args",
                "Values for the check",
                "json",
                "A list, like [144].",
            ),
            field(
                "work",
                "Steps for one check",
                1,
                MOST_WORK,
                "A step takes 1 to 3 nanoseconds, and up to 16 in the slowest programs.",
            ),
        ])
    }
}

/// The host's search, a run of a program that can stop after any step.
struct Run {
    machine: Machine,
    plain: Plain,
    shard: Option<u64>,
    found: Option<Found>,
    over: bool,
    done: u64,
}

impl Search for Run {
    fn step(&mut self, work: u64) -> Progress {
        if !self.over {
            let before = self.machine.used();
            if let Some(result) = self.machine.step(work.max(1)) {
                self.over = true;
                // What the search gives has to pass the check like any other answer.
                if let Ok(ran) = result {
                    let answer = Json::from(&ran.value);
                    let sendable = crate::write_answer(&answer).is_ok();
                    if let Ok(score) = self.plain.score(self.shard, &answer).and_then(|s| {
                        if sendable {
                            Ok(s)
                        } else {
                            bad("")
                        }
                    }) {
                        self.found = Some(Found { answer, score });
                    }
                }
            }
            self.done += self.machine.used().saturating_sub(before).max(1);
        }
        Progress {
            done: self.done,
            total: self.plain.search,
            best: self.found.clone(),
            over: self.over,
        }
    }
}

struct Ready(Option<Found>);

impl Search for Ready {
    fn step(&mut self, _work: u64) -> Progress {
        Progress {
            done: 1,
            total: 1,
            best: self.0.clone(),
            over: true,
        }
    }
}

// --- vans ---

/// Cases are lists of parcels, the answer puts each into a van, and the mark is how full the vans are.
pub const MAKE: &str = "def main(number, index, limit):\n    return [mix(number + i) % (limit // 2) + 1 for i in range(20)]\n";
pub const CHECK: &str = "def main(parcels, vans, limit):\n    assert len(vans) == len(parcels), \"one van for every parcel\"\n    load = [0] * len(parcels)\n    for parcel, van in zip(parcels, vans):\n        assert 0 <= van < len(parcels), \"no such van\"\n        load[van] += parcel\n        assert load[van] <= limit, \"a van is too full\"\n    used = len([1 for x in load if x > 0])\n    return 1000 * sum(parcels) // (used * limit)\n";
/// The first van with room, the plain way.
#[cfg(test)]
pub const FIRST_FIT: &str = "def main(parcels):\n    vans = []\n    out = []\n    for parcel in parcels:\n        put = len(vans)\n        for i in range(len(vans)):\n            if vans[i] + parcel <= 100:\n                put = i\n                break\n        if put == len(vans):\n            vans.append(0)\n        vans[put] += parcel\n        out.append(put)\n    return out\n";
/// Each parcel in a van of its own: the starting program, which leaves much to improve.
pub const ONE_EACH: &str = "def main(parcels):\n    return list(range(len(parcels)))\n";

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARES: &str = "def main(piece, goal):\n    n = 0\n    while n * n < goal:\n        n += 1\n    return n\n";
    const ROOT: &str = "def main(answer, piece, goal):\n    assert answer * answer == goal, \"that is not the root\"\n    return 1\n";

    fn plain(goal: u64) -> Json {
        object! {
            "check" => program(ROOT).unwrap(), "find" => program(SQUARES).unwrap(), "args" => vec![goal],
            "work" => 1_000_u64, "search" => 10_000_000_u64, "memory" => 1_000_u64, "size" => 1_u64,
        }
    }

    #[test]
    fn the_hosts_search_and_check_work_together() {
        let params = plain(1_369);
        let mut search = Pocket.find(&params, None, 0, None).unwrap();
        let last = (0..100).map(|_| search.step(50)).find(|p| p.over).unwrap();
        let found = last.best.unwrap();
        assert_eq!(found.answer, Json::from(37_u64));
        assert_eq!(Pocket.check(&params, None, &found.answer, None).unwrap(), 1);
        let wrong = Pocket
            .check(&params, None, &Json::from(36_u64), None)
            .unwrap_err();
        assert!(
            wrong.message.contains("that is not the root"),
            "{}",
            wrong.message
        );
        // A goal with no root: the search ends and finds nothing.
        let mut none = Pocket.find(&plain(1_370), None, 0, None).unwrap();
        let last = (0..100).map(|_| none.step(1_000)).find(|p| p.over).unwrap();
        assert!(last.best.is_none());
    }

    fn field_params() -> Json {
        object! {
            "make" => program(MAKE).unwrap(), "check" => program(CHECK).unwrap(), "args" => vec![100_u64],
            "cases" => 8_u64, "fuel" => 100_000_u64, "work" => 100_000_u64, "memory" => 10_000_u64, "starter" => ONE_EACH,
        }
    }

    #[test]
    fn a_level_field_scores_every_program_on_the_same_drawn_cases() {
        let params = field_params();
        let draw = [7; 32];
        let first_fit = program(FIRST_FIT).unwrap();
        let one_each = program(ONE_EACH).unwrap();
        let good = Pocket
            .check(&params, None, &first_fit, Some(&draw))
            .unwrap();
        let poor = Pocket.check(&params, None, &one_each, Some(&draw)).unwrap();
        assert!(good > poor && poor > 0, "{good} {poor}");
        // The same draw gives the same score, another draw another one.
        assert_eq!(
            Pocket
                .check(&params, None, &first_fit, Some(&draw))
                .unwrap(),
            good
        );
        assert_ne!(
            Pocket
                .check(&params, None, &first_fit, Some(&[8; 32]))
                .unwrap(),
            good
        );
        // No draw, no score. A program that loops for ever gets nothing, and so does one that cheats.
        assert!(Pocket.check(&params, None, &first_fit, None).is_err());
        let forever = program("def main(parcels):\n    while True:\n        pass\n").unwrap();
        assert_eq!(
            Pocket.check(&params, None, &forever, Some(&draw)).unwrap(),
            0
        );
        let cheat = program("def main(parcels):\n    return [0 for p in parcels]\n").unwrap();
        assert_eq!(Pocket.check(&params, None, &cheat, Some(&draw)).unwrap(), 0);
        assert!(Pocket
            .check(&params, None, &Json::from(3_u64), Some(&draw))
            .is_err());
    }

    fn admits(params: &Json, changes: &[(&str, u64)]) -> bool {
        let Json::Object(mut params) = params.clone() else {
            unreachable!()
        };
        for (key, value) in changes {
            params.insert((*key).into(), Json::from(*value));
        }
        Pocket.admit(&Json::Object(params)).is_ok()
    }

    #[test]
    fn everybody_can_read_the_programs_of_a_problem() {
        let field = field_params();
        let programs = listing(&field);
        let names: Vec<_> = programs.iter().map(|row| row.0).collect();
        assert_eq!(names, ["make", "check", "starter"]);
        for (name, source) in &programs[..2] {
            assert_eq!(program(source).unwrap(), field.get(name).cloned().unwrap());
        }
        assert_eq!(programs[1].1, CHECK);
        assert_eq!(programs[2].1, ONE_EACH);
        let check = plain(4);
        let programs = listing(&check);
        assert_eq!(
            programs,
            [("check", ROOT.to_owned()), ("find", SQUARES.to_owned())]
        );
        // Without a search, and in other families.
        assert_eq!(listing(&Pocket.example()).len(), 1);
        for family in crate::all()
            .iter()
            .filter(|family| family.name() != "pocket")
        {
            assert_eq!(listing(&family.example()), [], "{}", family.name());
        }
        assert_eq!(listing(&Json::Null), []);
    }

    #[test]
    fn an_answer_is_shown_as_its_author_wrote_it_and_says_what_is_missing() {
        let text = |params: &Json, answer: &Json| {
            let picture = Pocket.picture(params, None, answer).unwrap();
            assert_eq!(picture.get("kind").and_then(Json::as_str), Some("text"));
            picture
                .get("text")
                .and_then(Json::as_str)
                .unwrap()
                .to_owned()
        };
        let field = field_params();
        assert_eq!(text(&field, &program(FIRST_FIT).unwrap()), FIRST_FIT);
        let long = format!("def main(parcels):\n{}", "    x = 1234567\n".repeat(3_000));
        let shown = text(&field, &program(&long).unwrap());
        let (first, last) = shown.trim_end().rsplit_once('\n').unwrap();
        assert!(long.starts_with(first));
        let left = 3_001 - first.lines().count();
        assert_eq!(
            last,
            format!("# ... {} more lines", crate::grouped(left as u64))
        );
        // What is shown is still a program.
        assert!(program(&shown).is_ok());

        let check = plain(4);
        assert_eq!(text(&check, &Json::from(2_u64)), "2");
        let long = text(&check, &Json::from(vec![7_u64; 5_000]));
        assert!(
            long.starts_with("[7,7,") && long.ends_with(",7 ... 6,001 more characters"),
            "{long}"
        );
    }

    #[test]
    fn everything_up_to_the_limits_is_admitted_and_nothing_beyond() {
        let check = plain(4);
        for (key, most) in [
            ("work", MOST_WORK),
            ("memory", MOST_MEMORY),
            ("search", MOST_SEARCH),
        ] {
            assert!(admits(&check, &[(key, most)]), "{key}");
            assert!(!admits(&check, &[(key, most + 1)]), "{key}");
        }
        let field = field_params();
        let alone = |key, value| {
            admits(
                &field,
                &[("fuel", 1), ("work", 1), ("cases", 1), (key, value)],
            )
        };
        for (key, most) in [
            ("fuel", MOST_WORK),
            ("work", MOST_WORK),
            ("memory", MOST_MEMORY),
            ("cases", MOST_CASES),
        ] {
            assert!(alone(key, most), "{key}");
            assert!(!alone(key, most + 1), "{key}");
        }
        // All cases of an entry together. Each makes a case and marks it, so `work` counts twice.
        let all =
            |cases, fuel, work| admits(&field, &[("cases", cases), ("fuel", fuel), ("work", work)]);
        let each = MOST_FIELD / 8;
        assert!(all(8, each - 2_000, 1_000));
        assert!(!all(8, each - 1_999, 1_000));
        assert!(all(8, 1_000, (each - 1_000) / 2));
        assert!(!all(8, 1_002, (each - 1_000) / 2));
        assert!(!all(MOST_CASES, MOST_WORK, MOST_WORK));
    }

    #[test]
    fn a_search_has_more_memory_than_a_check() {
        let many = "def main(piece, goal):\n    xs = [0] * 500000\n    return len(xs) // 250000\n";
        let Json::Object(mut params) = plain(4) else {
            unreachable!()
        };
        params.insert("find".into(), program(many).unwrap());
        let mut search = Pocket.find(&Json::Object(params), None, 0, None).unwrap();
        let last = search.step(1_000_000);
        assert_eq!(last.best.unwrap().answer, Json::from(2_u64));
        // The same as a check runs out of memory.
        let many = "def main(answer, piece, goal):\n    xs = [0] * 32768\n    return 1\n";
        let Json::Object(mut params) = plain(4) else {
            unreachable!()
        };
        params.insert("check".into(), program(many).unwrap());
        params.insert("work".into(), Json::from(MOST_WORK));
        params.insert("memory".into(), Json::from(MOST_MEMORY));
        let stopped = Pocket.check(&Json::Object(params), None, &Json::from(2_u64), None);
        assert!(stopped.unwrap_err().message.contains("memory"));
    }

    #[test]
    fn a_program_that_makes_many_short_lists_lives_within_the_limits() {
        // Half a million short lists, which is far more than fits at once.
        let source = "def main(answer, piece, goal):\n    kept = []\n    for i in range(100000):\n        pair = [i, [i, i + 1], [], [i]]\n        \
                      if i % 1000 == 0: kept.append(pair)\n    return len(kept)\n";
        let Json::Object(mut params) = plain(4) else {
            unreachable!()
        };
        params.insert("check".into(), program(source).unwrap());
        params.insert("work".into(), Json::from(MOST_WORK));
        params.insert("memory".into(), Json::from(20_000_u64));
        let score = Pocket.check(&Json::Object(params), None, &Json::from(2_u64), None);
        assert_eq!(score.unwrap(), 100);
    }

    #[test]
    fn settings_that_could_make_a_check_slow_are_refused() {
        let Json::Object(mut params) = field_params() else {
            unreachable!()
        };
        params.insert("fuel".into(), Json::from(1_000_u64));
        params.insert("cases".into(), Json::from(65_u64));
        assert!(Pocket.admit(&Json::Object(params)).is_err());
        assert!(Pocket.fits(Play::Relay, &field_params()).is_err());
        assert!(Pocket.fits(Play::Field, &plain(4)).is_err());
        assert!(program("import os").is_err());
    }
}
