//! The engine and the plain reference interpreter give the same value, the same kind of end, the same fuel and the
//! same memory for random programs, and nothing a stranger sends can do more than be refused or stop.

mod random;
mod reference;

use popperpad_core::Json;
use popperpad_pocket::{compile, run, Limits, Machine, Program, Stop, Value};
use random::Random;
use reference::Outcome;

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

fn compare(
    program: &Program,
    args: &[Value],
    (fuel, memory): (u64, u64),
    random: &mut Random,
    seen: &mut Seen,
) -> Outcome {
    let tree = program.to_json();
    let (expected, sweeps) = reference::run(&tree, args, fuel, memory);
    seen.swept += u64::from(sweeps > 0);
    let got = outcome(run(program, args, Limits::new(fuel, memory)));
    let told = || format!("fuel {fuel}, memory {memory}, {args:?}\n{}", program.format());
    assert_eq!(got, expected, "{}", told());
    // Pausing at any place changes nothing.
    let paused = Machine::start(program, args, fuel, memory).and_then(|mut machine| loop {
        if let Some(result) = machine.step(random.next() % 400) {
            break result;
        }
    });
    assert_eq!(outcome(paused), expected, "with pauses: {}", told());
    expected
}

fn check(program: &Program, args: &[Value], random: &mut Random, seen: &mut Seen) {
    let fuel = [200, 3_000, 30_000, 300_000][random.below(4)];
    let memory = [50, 2_000, 150_000, 1_000_000][random.below(4)];
    let first = compare(program, args, (fuel, memory), random, seen);
    seen.count(&first);
    if let Outcome::Ran(_, used, cells) = first {
        // The exact fuel and memory are enough, and one less is not.
        assert_eq!(compare(program, args, (used, cells), random, seen), first);
        assert_eq!(compare(program, args, (used - 1, cells), random, seen), Outcome::OutOfFuel);
        if cells > 0 {
            assert_eq!(compare(program, args, (used, cells - 1), random, seen), Outcome::OutOfMemory);
        }
    }
    let less = random.next() % fuel;
    let last = compare(program, args, (less, memory), random, seen);
    seen.count(&last);
}

fn random_programs(seeds: std::ops::Range<u64>) -> Seen {
    let mut seen = Seen::default();
    for seed in seeds {
        let mut random = Random(seed);
        let (source, args) = random::program(&mut random);
        let program = match compile(&source) {
            Ok(program) => program,
            Err(refused) if refused.say.contains("never gets a value") || refused.say.contains("too deep") => continue,
            Err(refused) => panic!("seed {seed}: {refused}\n{source}"),
        };
        let text = program.format();
        let again = compile(&text).unwrap_or_else(|refused| panic!("seed {seed}: {refused}\n{text}"));
        assert_eq!(again, program, "seed {seed}");
        assert_eq!(again.format(), text, "seed {seed}");
        assert_eq!(Program::from_json(&program.to_json()).as_ref(), Ok(&program), "seed {seed}");
        check(&program, &args, &mut random, &mut seen);
    }
    seen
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
            random::damage(&mut random, &mut tree);
            let Ok(damaged) = Program::from_json(&tree) else {
                continue;
            };
            accepted += 1;
            assert_eq!(damaged.to_json(), tree, "a tree has one form");
            let args: Vec<Value> = damaged.takes().iter().zip(&args).map(|(_, arg)| arg.clone()).collect();
            check(&damaged, &args, &mut random, seen);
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
    let Seen { ran, fault, fuel, memory, swept } = seen;
    assert!(ran > 100 && fault > 100 && fuel > 100 && memory > 50 && swept > 10, "{seen:?}");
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
                let mut seen = random_programs(first..first + 60_000);
                let accepted = damaged_programs(first..first + 15_000, &mut seen);
                (accepted, seen)
            };
            std::thread::Builder::new().stack_size(1 << 30).spawn(work).unwrap()
        })
        .collect();
    for thread in threads {
        println!("{:?}", thread.join().unwrap());
    }
}

#[test]
fn junk_is_not_a_program() {
    for text in ["null", "1", "[]", "{}", r#"{"pocket":1}"#, r#"{"pocket":1,"functions":{}}"#, r#"{"pocket":2,"functions":[]}"#] {
        let json: Json = popperpad_core::json::loads(text).unwrap();
        assert!(Program::from_json(&json).is_err(), "{text}");
    }
}
