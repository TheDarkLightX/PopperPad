use popperpad::cli::{run, run_program, Arguments};
use std::process::ExitCode;

fn main() -> ExitCode {
    match Arguments::read(std::env::args_os()) {
        Ok(arguments) => run_program(|shell| run(arguments, shell)),
        Err(error) => error.exit(),
    }
}
