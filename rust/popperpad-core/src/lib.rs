//! PopperPad's functional core: pure decisions over immutable values.
//!
//! Python is the reference. Each module here has the name of the Python module it matches, and shared vectors hold
//! the two to the same values, bytes, hashes, rejections and error texts.

pub mod adapter_jsonl;
pub mod adapter_protocol;
pub mod canonical;
pub mod check;
pub mod codec;
pub mod commit;
pub mod discovery;
pub mod ed25519_keys;
pub mod error;
pub mod evidence;
pub mod experiment_plan;
pub mod gamification;
pub mod graph;
pub mod imports;
pub mod index;
pub mod json;
pub mod key_file;
pub mod log;
pub mod market;
pub mod market_events;
pub mod market_invariants;
pub mod mechanism;
pub mod outbox;
pub mod provenance;
pub mod pyre;
pub mod pyrepr;
pub mod pytext;
pub mod recipe;
pub mod refinement;
pub mod refs;
pub mod result;
pub mod robust_prefix;
pub mod schemas;
pub mod utc;
pub mod validate;
pub mod values;
pub mod verifier;
pub mod verifier_receipts;

pub use error::{Error, Result};
pub use json::{Json, Map};
pub use num_bigint::BigInt;
