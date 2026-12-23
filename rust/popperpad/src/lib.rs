//! PopperPad's shell: it reads and writes files, runs processes and tells the time, and leaves every decision to
//! `popperpad-core`.
//!
//! Python is the reference here too. A pad that one of the two has written can be used by the other, and errors have
//! the class and the text of the Python exception.

pub mod cas;
pub mod clock;
pub mod files;
pub mod log;
pub mod outbox;
pub mod pad;
