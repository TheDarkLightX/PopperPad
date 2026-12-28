//! The `popperpad` command.
//!
//! It takes the arguments of the Python program and gives the same output and exit code. The help and the errors about
//! arguments are in clap's words.

mod bundle;
mod claims;
mod dashboard;
mod discovery;
pub mod importer;
mod market;
mod objects;

use crate::fetch::{fetch, Page};
use crate::pad::Pad;
use crate::rich::Screen;
use crate::{clock, files, tui};
use clap::builder::{OsStringValueParser, TypedValueParser};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use num_bigint::BigInt;
use popperpad_core::json::{decode_utf8, dumps, Layout};
use popperpad_core::{pytext, Json, Result};
use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

/// What a command uses of the world, apart from files.
pub struct Shell<'a> {
    pub input: &'a mut dyn Read,
    pub output: &'a mut dyn Write,
    pub errors: &'a mut dyn Write,
    /// Tells the time as a log writes it.
    pub clock: Rc<dyn Fn() -> String>,
    /// Where the output is shown.
    pub screen: Screen,
    /// Fetches a web page: its status and its bytes.
    pub fetch: &'a dyn Fn(&Page) -> Result<(u16, Vec<u8>)>,
}

/// Append-only falsification-first knowledge ledger for LLM/agent swarms
#[derive(Debug, Parser)]
#[command(
    name = "popperpad",
    infer_long_args = true,
    args_override_self = true,
    disable_help_subcommand = true
)]
pub struct Arguments {
    /// Pad directory
    #[arg(long, global = true, default_value = "popperpad_data", value_parser = path())]
    pad: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(flatten)]
    Objects(objects::Command),
    #[command(flatten)]
    Claims(claims::Command),
    #[command(flatten)]
    Discovery(discovery::Command),
    /// Launch the interactive textual TUI
    Tui,
    /// Print a rich dashboard summary
    Dashboard,
    /// Export, check and import portable copies of a pad's contents
    #[command(subcommand)]
    Bundle(bundle::Command),
    /// Share bundles through other networks
    #[command(subcommand)]
    Adapter(bundle::Adapter),
    /// Offer, claim, judge and settle signed bounties
    #[command(subcommand)]
    Market(market::Command),
    /// Open the pond: help with science, play fair games and swap computer time
    Play(popperpad_play::cli::Play),
    /// The same in a terminal: problems, invitations, relays, and checking what others claim
    #[command(subcommand)]
    Commons(popperpad_play::cli::Commons),
}

impl Arguments {
    /// Read the arguments. The first is the name of the program.
    pub fn read(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, clap::Error> {
        let found = with_negative_numbers(Self::command()).try_get_matches_from(arguments)?;
        Self::from_arg_matches(&found)
    }
}

/// A number can follow an option, also a negative one.
fn with_negative_numbers(command: clap::Command) -> clap::Command {
    command
        .mut_args(|argument| {
            let takes_value = argument.get_action().takes_values();
            argument.allow_negative_numbers(takes_value)
        })
        .mut_subcommands(with_negative_numbers)
}

/// Run a command and give its exit code. An error is one that Python would let end the program.
pub fn run(arguments: Arguments, shell: &mut Shell) -> Result<u8> {
    let clock = Rc::clone(&shell.clock);
    let mut pad = Pad::with_clock(&arguments.pad, Box::new(move || clock()))?;
    if arguments.command.needs_pad() {
        match pad.init() {
            Err(error) if error.is_os_error() => {
                let text = format!("popperpad: cannot open the pad: {}\n", error.message);
                write(shell.errors, text.as_bytes())?;
                return Ok(1);
            }
            made => made?,
        }
    }
    let done = match arguments.command {
        Command::Objects(command) => objects::run(command, &mut pad, shell),
        Command::Claims(command) => claims::run(command, &mut pad, shell),
        Command::Discovery(command) => discovery::run(command, &mut pad, shell),
        Command::Tui => tui::run(&mut pad).map(|()| 0),
        Command::Dashboard => dashboard::print(&pad, shell),
        Command::Bundle(command) => bundle::run(command, &mut pad, shell),
        Command::Adapter(command) => bundle::run_adapter(command, &mut pad, shell),
        Command::Market(command) => market::run(command, &mut pad, shell),
        Command::Play(options) => popperpad_play::cli::play(&options, shell.output).map(|()| 0),
        Command::Commons(command) => {
            popperpad_play::cli::commons(&command, shell.output).map(|()| 0)
        }
    };
    match done {
        Err(error) if error.is_value_error() || error.is_os_error() => {
            write(shell.errors, format!("popperpad: {error}\n").as_bytes())?;
            Ok(1)
        }
        done => done,
    }
}

impl Command {
    /// Whether the command makes the pad if there is none.
    const fn needs_pad(&self) -> bool {
        match self {
            Self::Bundle(command) => command.needs_pad(),
            Self::Adapter(command) => command.needs_pad(),
            Self::Market(command) => command.needs_pad(),
            // The commons keeps its own folder.
            Self::Play(_) | Self::Commons(_) => false,
            _ => true,
        }
    }
}

/// Do the work of a program with its own streams and the real time.
pub fn run_program(work: impl FnOnce(&mut Shell) -> Result<u8>) -> ExitCode {
    let mut shell = Shell {
        input: &mut io::stdin(),
        output: &mut io::stdout(),
        errors: &mut io::stderr(),
        clock: Rc::new(clock::utc_now),
        screen: screen(),
        fetch: &|page| fetch(page, &|name| std::env::var(name).ok()),
    };
    match work(&mut shell) {
        Ok(code) => code.into(),
        Err(error) => {
            // Nobody may be listening.
            _ = writeln!(shell.errors, "popperpad: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The screen of the standard output. Its width is that of the first standard stream which is a terminal.
fn screen() -> Screen {
    let streams = [
        rustix::termios::tcgetwinsize(io::stdin()),
        rustix::termios::tcgetwinsize(io::stdout()),
        rustix::termios::tcgetwinsize(io::stderr()),
    ];
    let size = streams.into_iter().find_map(std::result::Result::ok);
    let width = size.map(|size| size.ws_col.into());
    let variable = |name: &str| std::env::var(name).ok();
    Screen::new(variable, io::stdout().is_terminal(), width)
}

impl Shell<'_> {
    /// Print the value and end with `code`.
    fn print(&mut self, value: &Json, code: u8) -> Result<u8> {
        let text = dumps(value, Layout::Pretty)? + "\n";
        write(self.output, text.as_bytes())?;
        Ok(code)
    }

    /// The bytes of a file, or those of the standard input for `-`.
    fn read(&mut self, path: &Path) -> Result<Vec<u8>> {
        if is_standard(path) {
            read_all(self.input)
        } else {
            files::read(&plain(path))
        }
    }

    /// The same as text. Every way to end a line becomes a line feed, as in Python's text files.
    fn read_text(&mut self, path: &Path) -> Result<String> {
        let data = self.read(path)?;
        let text = decode_utf8(&data)?;
        Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
}

fn read_all(input: &mut dyn Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    input
        .read_to_end(&mut data)
        .map_err(|error| files::os_error_without_path(&error))?;
    Ok(data)
}

fn write(output: &mut dyn Write, data: &[u8]) -> Result<()> {
    output
        .write_all(data)
        .and_then(|()| output.flush())
        .map_err(|error| files::os_error_without_path(&error))
}

fn is_standard(path: &Path) -> bool {
    path.as_os_str() == "-"
}

/// The path as Python's `Path` shows it: without `.` and empty parts.
fn plain(path: &Path) -> PathBuf {
    let parts = path.components();
    let path: PathBuf = parts
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .collect();
    if path.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        path
    }
}

/// Any path. Clap's own reader refuses an empty one.
fn path() -> impl TypedValueParser<Value = PathBuf> {
    OsStringValueParser::new().map(PathBuf::from)
}

/// An integer as Python's `int` reads it.
fn integer(text: &str) -> Result<BigInt, &'static str> {
    pytext::int(text).ok_or("not an integer")
}
