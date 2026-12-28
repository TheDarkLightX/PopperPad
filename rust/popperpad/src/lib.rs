//! PopperPad's shell: it reads and writes files, runs processes and tells the time, and leaves every decision to
//! `popperpad-core`.
//!
//! Python is the reference here too. A pad that one of the two has written can be used by the other, and errors have
//! the class and the text of the Python exception.

pub mod adapters;
pub mod cas;
pub mod cli;
pub mod clock;
pub mod doctor;
pub mod engine;
pub mod fetch;
pub mod files;
pub mod http;
pub mod keys;
pub mod log;
pub mod market_book;
pub mod outbox;
pub mod pad;
pub mod rich;
pub mod runner;
pub mod tui;
