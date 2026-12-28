//! Runs searches in locked-down child processes and decides when this computer may help.
//!
//! - [`policy`]: the owner's limits and what follows from them, as a pure function.
//! - [`sensors`]: temperature, battery and memory. What cannot be read stays unknown.
//! - [`worker`]: starts, pauses and stops one child process for each job, and believes nothing that it says.
//! - [`child`]: the other side of that pipe. The program's `main` calls [`child::child_main`] first when it is asked to.

pub mod child;
mod lock;
pub mod policy;
pub mod sensors;
mod wire;
pub mod worker;

pub use lock::Guard;
