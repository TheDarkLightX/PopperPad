#![forbid(unsafe_code)]

//! One validated projection on stdin, one advisory report on stdout.
use popperpad_core::next::Request;
use std::io::{self, Read};
use std::process::ExitCode;

const MAX_REQUEST: u64 = 16 * 1024 * 1024;

fn run() -> Result<(), &'static str> {
    let mut bytes = vec![];
    io::stdin()
        .take(MAX_REQUEST + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Could not read request.")?;
    if bytes.len() as u64 > MAX_REQUEST {
        return Err("Next-check projection exceeds 16 MiB.");
    }
    let request: Request =
        serde_json::from_slice(&bytes).map_err(|_| "Invalid next-check projection.")?;
    let report = request.plan()?;
    serde_json::to_writer(io::stdout().lock(), &report).map_err(|_| "Could not write report.")
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
