use popperpad::cli::importer::{run, Import};
use popperpad::cli::run_program;
use std::process::ExitCode;

fn main() -> ExitCode {
    match Import::read(std::env::args_os()) {
        Ok(import) => run_program(|shell| run(import, shell)),
        Err(error) => error.exit(),
    }
}
