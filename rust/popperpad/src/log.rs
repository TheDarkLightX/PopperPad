//! The log file. Its records are checked and made by [`popperpad_core::log`].

use crate::files;
use popperpad_core::commit::CommitBundle;
use popperpad_core::json::decode_utf8;
use popperpad_core::log::{self as records, Append, Tip, VerifiedLog};
use popperpad_core::{Error, Json, Map, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const FIRST_READ: u64 = 4096;

/// A log that grows by whole records. An append replaces the file, and only if the file still ends as expected.
#[derive(Debug)]
pub struct Log {
    path: PathBuf,
    lock_path: PathBuf,
    /// What the last append read and verified.
    verified: VerifiedLog,
}

impl Log {
    pub fn new(path: &Path) -> Result<Self> {
        let path = files::resolve(path)?;
        Ok(Self {
            lock_path: lock_path(&path),
            path,
            verified: VerifiedLog::default(),
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn init(&self) -> Result<()> {
        files::make_folders(folder_of(&self.path))?;
        if !files::exists(&self.path)? {
            files::touch(&self.path)?;
        }
        files::touch(&self.lock_path)
    }

    /// The hash of the last record, or empty text. This reads only the end of the file.
    pub fn head(&self) -> Result<String> {
        if !files::exists(&self.path)? {
            return Ok(String::new());
        }
        let failed = |error| files::os_error(&error, &self.path);
        let mut file = File::open(&self.path).map_err(failed)?;
        let size = file.metadata().map_err(failed)?.len();
        let mut length = FIRST_READ;
        loop {
            let start = size.saturating_sub(length);
            let mut tail = Vec::new();
            file.seek(SeekFrom::Start(start)).map_err(failed)?;
            Read::by_ref(&mut file)
                .take(size - start)
                .read_to_end(&mut tail)
                .map_err(failed)?;
            if let Some(line) = records::last_line(&tail, start == 0) {
                return records::head(line);
            }
            length *= 2;
        }
    }

    /// Append one record of the first format, and return its hash.
    pub fn append(&mut self, record: &Map) -> Result<String> {
        self.append_with(|verified, existing| records::append(verified, existing, record))
    }

    /// Append a planned commit if the log still has the head it was planned for, and return the record's hash.
    pub fn append_prepared(
        &mut self,
        planned: &CommitBundle,
        expected_head: &str,
    ) -> Result<String> {
        self.append_with(|verified, existing| {
            records::append_prepared(verified, existing, planned, expected_head)
        })
    }

    fn append_with(
        &mut self,
        decide: impl FnOnce(&VerifiedLog, Vec<u8>) -> Result<Append>,
    ) -> Result<String> {
        let folder = folder_of(&self.path);
        files::make_folders(folder)?;
        let _lock = files::lock(&self.lock_path)?;
        let append = decide(&self.verified, files::read_if_exists(&self.path)?)?;
        self.verified = append.verified;
        files::replace(&self.path, &[self.verified.data(), &append.line])?;
        files::sync_folder(folder);
        Ok(append.record_hash)
    }

    pub fn read(&self) -> Result<LogText> {
        files::read_if_exists(&self.path).map(LogText::new)
    }

    pub fn verify(&self) -> Result<()> {
        self.read()?.verify().map(drop)
    }
}

pub(crate) fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".lock");
    path.with_file_name(name)
}

pub(crate) fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// The records of a log at one moment.
#[derive(Debug, Default)]
pub struct LogText {
    text: String,
    /// The first byte that is not UTF-8. `text` has the lines before it.
    damage: Option<Error>,
}

impl LogText {
    fn new(data: Vec<u8>) -> Self {
        String::from_utf8(data).map_or_else(
            |failed| {
                let intact = failed.utf8_error().valid_up_to();
                let data = failed.into_bytes();
                let damage = decode_utf8(&data).err();
                let end = data[..intact].iter().rposition(|byte| *byte == b'\n');
                let lines = data[..end.map_or(0, |end| end + 1)].to_vec();
                Self {
                    text: String::from_utf8(lines).expect("checked"),
                    damage,
                }
            },
            |text| Self { text, damage: None },
        )
    }

    fn damage(&self) -> impl Iterator<Item = Result<Json>> + '_ {
        self.damage.iter().cloned().map(Err)
    }

    /// The records as they are in the file. A caller stops at the first error.
    pub fn raw_records(&self) -> impl Iterator<Item = Result<Json>> + '_ {
        records::raw_records(&self.text).chain(self.damage())
    }

    /// The records with each commit as the records of its objects and blobs. A caller stops at the first error.
    pub fn records(&self) -> impl Iterator<Item = Result<Json>> + '_ {
        records::records(&self.text).chain(self.damage())
    }

    /// Check every record.
    pub fn verify(&self) -> Result<Tip> {
        self.or_damage(records::verify(&self.text)?)
    }

    /// Count the records without checking them.
    pub fn stats(&self) -> Result<Tip> {
        self.or_damage(records::stats(&self.text)?)
    }

    fn or_damage(&self, tip: Tip) -> Result<Tip> {
        self.damage.clone().map_or(Ok(tip), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::{changed_by, steps_of};
    use popperpad_core::object;
    use popperpad_core::schemas::LOG_SCHEMA_V1;

    #[test]
    fn a_log_that_is_there_stays_as_it_is() {
        let folder = tempfile::tempdir().expect("a folder");
        let log = Log::new(&folder.path().join("log.jsonl")).expect("a log");
        let init = || log.init().expect("a log");
        init();
        assert!(!changed_by(log.path(), init));
        assert!(changed_by(&log.lock_path, init));
    }

    #[test]
    fn an_append_is_synced_and_locked() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("pad/log.jsonl");
        let record = object! {"schema" => LOG_SCHEMA_V1, "op" => "note", "created_at" => "t"};
        let record = record.as_object().expect("an object");
        let mut log = Log::new(&path).expect("a log");
        let steps = steps_of(|| _ = log.append(record).expect("a record"));
        assert_eq!(steps, ["write log.jsonl", "sync pad"]);
        log.append(record).expect("another record");
        let known = log.verified.tip().count;
        assert_eq!(
            known, 1,
            "the first record, which the next append need not verify"
        );

        // Several logs in one folder of several threads lose no record.
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let mut log = Log::new(&path).expect("a log");
                    (0..25).for_each(|_| _ = log.append(record).expect("a record"));
                });
            }
        });
        log.verify().expect("a sound log");
        assert_eq!(
            log.read()
                .and_then(|log| log.stats())
                .expect("the end")
                .count,
            102
        );
    }
}
