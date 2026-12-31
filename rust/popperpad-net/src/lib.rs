//! How computers find, copy and check each other's records: the part of the commons with a disk and a network.
//!
//! What travels is signed or named by its hash, so nobody who carries it has to be trusted. They can hold a line
//! back, but they cannot change one.

pub mod address;
pub mod compare;
pub mod file;
pub mod identity;
pub mod invite;
pub mod relay;
pub mod store;
pub mod sync;
pub mod wire;
pub mod words;

pub use identity::Me;
pub use store::{open_home, Store};
