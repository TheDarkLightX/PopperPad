//! PopperPad's functional core: pure decisions over immutable values.
//!
//! Python is the reference. Each module here has the name of the Python module it matches, and shared vectors hold
//! the two to the same values, bytes, hashes, rejections and error texts.

pub mod canonical;
pub mod codec;
pub mod error;
pub mod json;
pub mod kernel;
pub mod pyrepr;
pub mod refs;
pub mod result;
pub mod schemas;
pub mod values;

pub use error::{Error, Result};
pub use json::{Json, Map};
