//! A tiny language for programs that strangers send.
//!
//! It looks like Python and does what Python does, with whole numbers of 64 bits and lists as its only values. A
//! program cannot reach anything outside of itself: there are no names for it. A run gives the same value, the same
//! fuel and the same memory on every computer. `docs/pocket.md` explains the language to a person.
//!
//! [`compile`] turns a text into a checked [`Program`]. [`Program::to_json`] is the form that is hashed, sent and
//! stored. [`Program::from_json`] accepts nothing that [`compile`] does not make from the readable text of the same
//! program, so the engine never meets a tree that a person could not have written.
//!
//! ```
//! use popperpad_pocket::{compile, run, Limits, Program, Value};
//!
//! let program = compile("def main(n):\n    return sum(i * i for i in range(n))\n").unwrap();
//! let sent = Program::from_json(&program.to_json()).unwrap();
//! let ran = run(&sent, &[Value::Int(4)], Limits::new(1_000, 1_000)).unwrap();
//! assert_eq!((ran.value, ran.fuel), (Value::Int(14), 22));
//! ```

mod check;
mod code;
mod engine;
mod heap;
mod json;
mod lex;
mod parse;
pub mod price;
mod print;
mod tree;
mod value;

pub use engine::{Machine, MAX_CALLS};
pub use heap::{FREE_CELLS, LIST_CELLS, MAX_CELLS, MAX_LISTS};
pub use json::VERSION;
pub use lex::MAX_SOURCE;
pub use value::Value;

use code::Code;
use popperpad_core::json::{dumps, Layout};
use popperpad_core::{Error, Json};
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use tree::{Function, Line};

/// The most bytes of a program in its stored form. A person will not read a longer one, and reading a hostile one of
/// this size takes some tens of milliseconds at most.
pub const MAX_PROGRAM: usize = 64 * 1024;
const TOO_LONG: &str = "this program is too long: at most 64 kilobytes in its stored form";
/// [`run`] asks about this often whether to go on: every few milliseconds.
pub const POLL: u64 = 1 << 22;

/// Why a text or a tree is not a program, and what to write instead. Line 0 is the program as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub line: u32,
    pub say: String,
}

impl Display for Refused {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self.line {
            0 => formatter.write_str(&self.say),
            line => write!(formatter, "line {line}: {}", self.say),
        }
    }
}

impl std::error::Error for Refused {}

impl From<Refused> for Error {
    fn from(refused: Refused) -> Self {
        Self::value(refused.to_string())
    }
}

fn refuse<T>(line: Line, say: impl Into<String>) -> Result<T, Refused> {
    Err(Refused {
        line: line.0,
        say: say.into(),
    })
}

/// A checked program. Copies are cheap. Two are equal if they do the same steps, whatever their texts looked like.
#[derive(Debug, Clone)]
pub struct Program {
    functions: Arc<Vec<Function>>,
    code: Arc<Code>,
}

impl PartialEq for Program {
    fn eq(&self, other: &Self) -> bool {
        self.functions == other.functions
    }
}

pub fn compile(source: &str) -> Result<Program, Refused> {
    let functions = parse::parse(source)?;
    check::check(&functions)?;
    let size =
        dumps(&json::write(&functions), Layout::Canonical).map_or(usize::MAX, |text| text.len());
    if size > MAX_PROGRAM {
        return refuse(Line(0), TOO_LONG);
    }
    let code = code::write(&functions)?;
    Ok(Program {
        functions: Arc::new(functions),
        code: Arc::new(code),
    })
}

impl Program {
    /// The one form of this program that is hashed, sent and stored. It nests four deep and holds no negative number.
    #[must_use]
    pub fn to_json(&self) -> Json {
        json::write(&self.functions)
    }

    /// Reads a program from a stranger.
    pub fn from_json(json: &Json) -> Result<Self, Refused> {
        let functions = json::read(json)?;
        let program = compile(&print::print(&functions))?;
        if *program.functions != functions || program.to_json() != *json {
            return refuse(Line(0), "this program is damaged: ask for it again");
        }
        Ok(program)
    }

    /// The program as text to read and change, the way people write Python. Compiling it gives this program again, and
    /// nothing else can be stored: [`Program::from_json`] makes sure of it. Lines in a [`Stop`] of a program from there
    /// are lines of this text. The names are those of the author, but comments do not travel.
    #[must_use]
    pub fn source(&self) -> String {
        print::print(&self.functions)
    }

    /// The names of the values `main` takes.
    #[must_use]
    pub fn takes(&self) -> &[String] {
        &self.functions[self.code.main].takes
    }
}

/// How long and how large a run may become.
pub struct Limits<'a> {
    pub fuel: u64,
    /// In cells of 16 bytes: 4 for a list and 1 for each item, at most [`MAX_CELLS`]. The computer can need three times
    /// as much while a list grows. A program that makes many short-lived lists needs twice what it keeps, plus
    /// [`FREE_CELLS`]. Little memory also bounds the time: see [`price`].
    pub memory: u64,
    /// Asked about every [`POLL`] fuel, with the fuel used so far, whether to go on.
    pub poll: Option<&'a mut dyn FnMut(u64) -> bool>,
}

impl Limits<'_> {
    #[must_use]
    pub fn new(fuel: u64, memory: u64) -> Self {
        Self {
            fuel,
            memory,
            poll: None,
        }
    }
}

/// What a finished run gives, and what it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub value: Value,
    pub fuel: u64,
    /// The most cells in use at one time.
    pub memory: u64,
}

/// Why a run has no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The program did something that has no result, or an `assert` failed.
    Fault {
        line: u32,
        say: String,
    },
    OutOfFuel,
    OutOfMemory,
    /// The poll said no.
    Cancelled,
}

impl Display for Stop {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fault { line, say } => write!(formatter, "line {line}: {say}"),
            Self::OutOfFuel => formatter.write_str("the program used up its steps"),
            Self::OutOfMemory => formatter.write_str("the program used up its memory"),
            Self::Cancelled => formatter.write_str("the program was stopped"),
        }
    }
}

impl std::error::Error for Stop {}

impl From<Stop> for Error {
    fn from(stop: Stop) -> Self {
        Self::value(stop.to_string())
    }
}

/// Programs to read, run and change: a name and the text.
pub const EXAMPLES: [(&str, &str); 4] = [
    ("lemoine", include_str!("../programs/lemoine.pocket")),
    ("colouring", include_str!("../programs/colouring.pocket")),
    ("quiet", include_str!("../programs/quiet.pocket")),
    ("network", include_str!("../programs/network.pocket")),
];

/// Runs `main` with these values.
pub fn run(program: &Program, args: &[Value], limits: Limits<'_>) -> Result<Ran, Stop> {
    let Limits { fuel, memory, poll } = limits;
    let mut machine = Machine::start(program, args, fuel, memory)?;
    let mut keep_on = poll;
    loop {
        if let Some(result) = machine.step(POLL) {
            return result;
        }
        if keep_on.as_mut().is_some_and(|poll| !poll(machine.used())) {
            return Err(Stop::Cancelled);
        }
    }
}
