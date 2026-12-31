//! The engine and the plain reference interpreter give the same value, the same kind of end, the same fuel and the
//! same memory for random programs, and nothing a stranger sends can do more than be refused or stop.

mod random;
mod reference;

use popperpad_core::Json;
use popperpad_pocket::{compile, run, Limits, Machine, Program, Stop, Value};
use random::Random;
use reference::{Outcome, Told};

fn outcome(result: Result<popperpad_pocket::Ran, Stop>) -> Outcome {
    match result {
        Ok(ran) => Outcome::Ran(ran.value, ran.fuel, ran.memory),
        Err(Stop::Fault { .. }) => Outcome::Fault,
        Err(Stop::OutOfFuel) => Outcome::OutOfFuel,
        Err(Stop::OutOfMemory) => Outcome::OutOfMemory,
        Err(Stop::Cancelled) => panic!("nobody cancels here"),
    }
}

/// How often each kind of end was seen.
#[derive(Debug, Default)]
struct Seen {
    ran: u64,
    fault: u64,
    fuel: u64,
    memory: u64,
    swept: u64,
}

impl Seen {
    fn count(&mut self, outcome: &Outcome) {
        match outcome {
            Outcome::Ran(..) => self.ran += 1,
            Outcome::Fault => self.fault += 1,
            Outcome::OutOfFuel => self.fuel += 1,
            Outcome::OutOfMemory => self.memory += 1,
        }
    }
}

struct Trial<'a> {
    program: &'a Program,
    tree: Json,
    args: &'a [Value],
    random: &'a mut Random,
    seen: &'a mut Seen,
}

impl Trial<'_> {
    /// What the reference tells, which the engine has to match, also when it pauses anywhere.
    fn compare(&mut self, fuel: u64, memory: u64) -> Told {
        let (program, args) = (self.program, self.args);
        let expected = reference::run(&self.tree, args, fuel, memory);
        self.seen.swept += u64::from(expected.sweeps > 0);
        let told = || {
            format!(
                "fuel {fuel}, memory {memory}, {args:?}\n{}",
                program.source()
            )
        };
        let got = outcome(run(program, args, Limits::new(fuel, memory)));
        assert_eq!(got, expected.outcome, "{}", told());
        let paused = Machine::start(program, args, fuel, memory).and_then(|mut machine| loop {
            if let Some(result) = machine.step(self.random.next() % 400) {
                break result;
            }
        });
        assert_eq!(outcome(paused), expected.outcome, "with pauses: {}", told());
        expected
    }

    fn check(&mut self) {
        let fuel = [200, 3_000, 30_000, 300_000, 1_000_000][self.random.below(5)];
        let memory = [50, 2_000, 20_000, 150_000, 1_000_000][self.random.below(5)];
        let first = self.compare(fuel, memory);
        self.seen.count(&first.outcome);
        // The exact fuel is enough for the same end, and one less is not. The same goes for memory.
        if matches!(first.outcome, Outcome::Ran(..) | Outcome::Fault) && first.fuel > 0 {
            assert_eq!(self.compare(first.fuel, memory).outcome, first.outcome);
            assert_eq!(
                self.compare(first.fuel - 1, memory).outcome,
                Outcome::OutOfFuel
            );
        }
        if let Outcome::Ran(_, _, cells @ 1..) = first.outcome {
            assert_eq!(self.compare(fuel, cells).outcome, first.outcome);
            assert_eq!(self.compare(fuel, cells - 1).outcome, Outcome::OutOfMemory);
        }
        let less = self.random.next() % fuel;
        let last = self.compare(less, memory);
        self.seen.count(&last.outcome);
    }
}

fn random_programs(seeds: std::ops::Range<u64>) -> Seen {
    let mut seen = Seen::default();
    for seed in seeds {
        let mut random = Random(seed);
        let (source, args) = random::program(&mut random);
        let program = match compile(&source) {
            Ok(program) => program,
            Err(refused)
                if refused.say.contains("never gets a value")
                    || refused.say.contains("too deep") =>
            {
                continue
            }
            Err(refused) => panic!("seed {seed}: {refused}\n{source}"),
        };
        let text = program.source();
        let again =
            compile(&text).unwrap_or_else(|refused| panic!("seed {seed}: {refused}\n{text}"));
        assert_eq!(again.to_json(), program.to_json(), "seed {seed}");
        assert_eq!(again, program, "seed {seed}");
        assert_eq!(again.source(), text, "seed {seed}");
        assert_eq!(
            Program::from_json(&program.to_json()).as_ref(),
            Ok(&program),
            "seed {seed}"
        );
        let mut trial = Trial {
            program: &program,
            tree: program.to_json(),
            args: &args,
            random: &mut random,
            seen: &mut seen,
        };
        trial.check();
    }
    seen
}

/// Replaces, removes, doubles or swaps parts of the code of a stored program.
fn damage(random: &mut Random, program: &mut Json) {
    let Json::Object(program) = program else {
        return;
    };
    let Some(Json::Array(functions)) = program.get_mut("functions") else {
        return;
    };
    let mut codes: Vec<Vec<Json>> = functions
        .iter()
        .map(|function| {
            function
                .get("code")
                .and_then(Json::as_array)
                .unwrap()
                .to_vec()
        })
        .collect();
    let all: Vec<Json> = codes.iter().flatten().cloned().collect();
    let words = [
        "=",
        "=,",
        ".",
        "if",
        "elif",
        "else",
        "while",
        "for",
        "in",
        "break",
        "continue",
        "return",
        "assert",
        "(",
        ")",
        "[",
        "]",
        "[]",
        "[:]",
        "[for",
        "<>",
        "?",
        "",
        "and",
        "not",
        "+",
        "+=",
        "<",
        "-x",
        "True",
        "main",
        "f0",
        "len",
        ".append",
        ".pop",
        "range",
        "sum",
        "v0",
        "9223372036854775807",
        "9007199254740992",
        "12",
        "x y",
        "None",
        "neu\n",
    ];
    for _ in 0..1 + random.below(3) {
        let which = random.below(codes.len());
        let code = &mut codes[which];
        if code.is_empty() {
            continue;
        }
        let at = random.below(code.len());
        let part = match random.below(5) {
            0 => Json::from(random.pick(&words)),
            1 => [
                Json::Null,
                Json::from(true),
                Json::from(-1_i64),
                Json::Float(1.0),
                Json::from(u64::MAX),
            ][random.below(5)]
            .clone(),
            2 => Json::from(random.below(4)),
            _ => all[random.below(all.len())].clone(),
        };
        match random.below(5) {
            0 | 1 => code[at] = part,
            2 => {
                code.remove(at);
            }
            3 => code.insert(at, part),
            _ => {
                let end = (at + random.below(12)).min(code.len());
                let part: Vec<Json> = code[at..end].to_vec();
                let to = random.below(code.len());
                code.splice(to..to, part);
            }
        }
    }
    for (function, code) in functions.iter_mut().zip(codes) {
        if let Json::Object(function) = function {
            function.insert("code".into(), Json::Array(code));
        }
    }
}

/// Damaged trees: how many were still programs.
fn damaged_programs(seeds: std::ops::Range<u64>, seen: &mut Seen) -> u64 {
    let mut accepted = 0;
    for seed in seeds {
        let mut random = Random(!seed);
        let (source, args) = random::program(&mut random);
        let Ok(program) = compile(&source) else {
            continue;
        };
        for _ in 0..8 {
            let mut tree = program.to_json();
            damage(&mut random, &mut tree);
            let Ok(damaged) = Program::from_json(&tree) else {
                continue;
            };
            accepted += 1;
            assert_eq!(damaged.to_json(), tree, "a tree has one form");
            assert_eq!(compile(&damaged.source()).unwrap().to_json(), tree);
            let args: Vec<Value> = damaged
                .takes()
                .iter()
                .zip(&args)
                .map(|(_, arg)| arg.clone())
                .collect();
            let mut trial = Trial {
                program: &damaged,
                tree,
                args: &args,
                random: &mut random,
                seen,
            };
            trial.check();
        }
    }
    accepted
}

/// The reference walks the tree with the stack of the computer, a thousand calls deep.
fn with_a_large_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let thread = std::thread::Builder::new().stack_size(1 << 30);
    thread.spawn(work).unwrap().join().unwrap()
}

#[test]
fn the_engine_agrees_with_the_reference() {
    let seen = with_a_large_stack(|| random_programs(0..400));
    println!("{seen:?}");
    let Seen {
        ran,
        fault,
        fuel,
        memory,
        swept,
    } = seen;
    assert!(
        ran > 100 && fault > 100 && fuel > 100 && memory > 50 && swept > 10,
        "{seen:?}"
    );
}

#[test]
fn a_damaged_tree_is_refused_or_runs_like_any_other() {
    let (accepted, seen) = with_a_large_stack(|| {
        let mut seen = Seen::default();
        (damaged_programs(0..250, &mut seen), seen)
    });
    println!("{accepted} {seen:?}");
    assert!(accepted > 60, "{accepted}");
}

/// About a minute: `cargo test --release -p popperpad-pocket --test agreement -- --ignored --nocapture`
#[test]
#[ignore = "takes a minute"]
fn the_engine_agrees_for_a_minute() {
    let threads: Vec<_> = (0..2_u64)
        .map(|n| {
            let work = move || {
                let first = 1_000_000 * (n + 1);
                let mut seen = random_programs(first..first + 6_000);
                let accepted = damaged_programs(first..first + 1_500, &mut seen);
                (accepted, seen)
            };
            std::thread::Builder::new()
                .stack_size(1 << 30)
                .spawn(work)
                .unwrap()
        })
        .collect();
    for thread in threads {
        println!("{:?}", thread.join().unwrap());
    }
}

#[test]
fn junk_is_not_a_program() {
    for text in [
        "null",
        "1",
        "[]",
        "{}",
        r#"{"pocket":1}"#,
        r#"{"pocket":1,"functions":{}}"#,
        r#"{"pocket":2,"functions":[]}"#,
    ] {
        let json: Json = popperpad_core::json::loads(text).unwrap();
        assert!(Program::from_json(&json).is_err(), "{text}");
    }
}
