use popperpad::cli::{run, run_program, Arguments};
use std::process::ExitCode;

fn main() -> ExitCode {
    // The helper starts this program again for each search. That process locks itself in before it does anything.
    if popperpad_helper::child::is_child() {
        popperpad_helper::child::child_main();
    }
    match Arguments::read(std::env::args_os()) {
        Ok(arguments) => run_program(|shell| run(arguments, shell)),
        Err(error) => error.exit(),
    }
}
