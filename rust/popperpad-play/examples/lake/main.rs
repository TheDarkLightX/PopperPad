//! The page with sample data behind the real local server, to look at it without a network or a record of one's own:
//!
//! ```text
//! cargo run -p popperpad-play --example lake -- working
//! ```
//!
//! Open the link it prints, which works once. Type the name of a state and Enter: every open page changes to it, and
//! there is a new link. Ctrl+C ends it.

mod sample;

use popperpad_core::{Error, Result};
use popperpad_play::app::App;
use sample::{Lake, STATES};
use std::sync::Arc;

fn main() -> Result<()> {
    let state = std::env::args().nth(1);
    let lake = Arc::new(Lake::new(state.as_deref().unwrap_or("working"))?);
    let home = tempfile::tempdir().map_err(|error| Error::new("OSError", error.to_string()))?;
    let app = App::start(lake.clone(), home.path(), None)?;
    println!("States: {}", STATES.join(", "));
    println!("{}#ticket={}", app.url(), app.ticket());
    for line in std::io::stdin().lines().map_while(std::result::Result::ok) {
        match lake.set(line.trim()) {
            Ok(()) => println!("{}#ticket={}", app.url(), app.ticket()),
            Err(error) => println!("{error}"),
        }
    }
    // Started without a terminal.
    app.wait();
    Ok(())
}
