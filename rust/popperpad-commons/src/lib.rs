//! The rules of the compute commons, as pure functions of signed lines.
//!
//! Every person writes a numbered feed of signed lines. Everything else is computed from them: who was dealt what,
//! which answers count, what is owed, who broke a rule. Nothing here reads a clock, a disk or the network, so two
//! readers with the same lines always agree.

pub mod bind;
pub mod credit;
pub mod entry;
pub mod facts;
pub mod host;
pub mod moves;
pub mod name;
pub mod page;
pub mod pages;
pub mod pay;
pub mod plan;
pub mod replay;
pub mod rounds;
pub mod seats;
pub mod seed;
pub mod shelf;
pub mod standing;
pub mod terms;
pub mod value;
pub mod verdicts;

pub use entry::Entry;
pub use name::{Key, Keys, Ref};
pub use popperpad_core::{object, Error, Json, Result};
