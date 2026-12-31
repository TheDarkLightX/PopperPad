//! Faults of the program itself, in a file that only its owner can read. The page shows no more than the number.

use popperpad_core::utc;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Several thousand faults. One that repeats for a week must not fill a disk.
const MAX_LOG: u64 = 1 << 20;
/// Longer than any message that helps.
const MAX_TEXT: usize = 2_000;

pub struct Log(PathBuf);

impl Log {
    pub const fn new(path: PathBuf) -> Self {
        Self(path)
    }

    /// A log that cannot be written must not take the page down with it.
    pub fn write(&self, number: &str, what: &str, why: &str) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |since| since.as_secs());
        let when = utc::text_of(i64::try_from(now).unwrap_or(0));
        let why: String = why.chars().take(MAX_TEXT).collect();
        // One line for each fault, whatever the message holds.
        let line = format!("{when} {number} {what}: {}\n", why.escape_debug());
        let mut options = OpenOptions::new();
        let file = options.append(true).create(true).mode(0o600).open(&self.0);
        if let Ok(mut file) = file {
            if file.metadata().is_ok_and(|log| log.len() > MAX_LOG) {
                _ = file.set_len(0);
            }
            _ = file.write_all(line.as_bytes());
        }
    }
}
