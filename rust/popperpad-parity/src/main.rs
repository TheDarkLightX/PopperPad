//! Reads one call per line and writes one answer per line.

use popperpad_core::json::{dumps, loads, Layout};
use popperpad_parity::answer;
use std::io::{BufRead, Write};

fn main() -> std::io::Result<()> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in std::io::stdin().lock().lines() {
        let call = loads(&line?).expect("a call is JSON");
        let shown = dumps(&answer(&call), Layout::Line).expect("an answer is JSON");
        writeln!(out, "{shown}")?;
        out.flush()?;
    }
    Ok(())
}
