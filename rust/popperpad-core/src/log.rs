//! The log: one JSON record on each line, and each record holds the hash of the one before it.
//!
//! The shell keeps the file, its lock and its replacement. It passes in the bytes that it read, and writes the line
//! that an append returns after them.

use crate::canonical::{canonical_json_bytes, stable_sha256};
use crate::commit::{
    check_integers, hashable_text, logical_authority_scope, validate_commit_bundle,
    validate_commit_record, CommitBundle, LogicalCommit, LOG_SCHEMA_V2,
};
use crate::error::{require, Error, Result};
use crate::json::{decode_utf8, loads, loads_utf8, Json, Map};
use crate::pyrepr::{repr, to_str};
use crate::refs::as_ref;
use crate::schemas::LOG_SCHEMA_V1;
use std::borrow::Cow;

/// The end of a chain of records: how many there are, and the hash of the last one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tip {
    pub count: usize,
    pub head: String,
}

impl Tip {
    fn after_all(&self, mut records: impl Iterator<Item = Result<Json>>) -> Result<Self> {
        records.try_fold(self.clone(), |tip, record| tip.after(&record?))
    }

    /// The end after one more record, if that record belongs there. Errors count records, not blank lines.
    fn after(&self, record: &Json) -> Result<Self> {
        let place = self.count + 1;
        let corrupt =
            |problem: &str| Error::validation(format!("log corruption: {problem} at line {place}"));
        let fields = mapping(record)?;
        let is_commit = match fields.get("schema").map(hashable_text).transpose()? {
            Some(Some(LOG_SCHEMA_V1)) => false,
            Some(Some(LOG_SCHEMA_V2)) => true,
            _ => return Err(corrupt("bad schema")),
        };
        let record_hash = fields
            .get("record_hash")
            .and_then(as_ref)
            .ok_or_else(|| corrupt("bad record_hash"))?;
        let previous = fields
            .get("prev_record_hash")
            .map_or(Some(""), Json::as_str);
        if previous != Some(&self.head) {
            return Err(corrupt("prev_record_hash mismatch"));
        }
        if is_commit {
            validate_commit_record(record, true).map_err(|reject| {
                Error::validation(format!(
                    "log corruption: record_hash mismatch ({}) at line {place}: {}",
                    reject.code,
                    repr(&Json::Object(reject.details))
                ))
            })?;
        } else if stable_sha256(&without_hash(fields))? != record_hash {
            return Err(corrupt("record_hash mismatch"));
        }
        Ok(Self {
            count: place,
            head: record_hash.to_owned(),
        })
    }
}

/// Log bytes that passed every check, and where they end. The default is an empty log.
#[derive(Debug, Clone, Default)]
pub struct VerifiedLog {
    data: Vec<u8>,
    tip: Tip,
}

impl VerifiedLog {
    /// Check all bytes of a log. If they start with the bytes that were checked before, only the rest is checked.
    pub fn check(&self, existing: Vec<u8>) -> Result<Self> {
        require(
            existing.is_empty() || existing.ends_with(b"\n"),
            "log corruption: final record is incomplete",
        )?;
        let nothing = Self::default();
        let known = if existing.starts_with(&self.data) {
            self
        } else {
            &nothing
        };
        // Decode all of it first, so that an error names its position in the file.
        let tail = &decode_utf8(&existing)?[known.data.len()..];
        let tip = known.tip.after_all(parsed_lines(tail, known.tip.count))?;
        Ok(Self {
            data: existing,
            tip,
        })
    }

    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    #[must_use]
    pub fn tip(&self) -> &Tip {
        &self.tip
    }
}

/// What an append does to the file: `line` goes after the bytes of `verified`, which are those that were read.
#[derive(Debug, Clone)]
pub struct Append {
    pub record_hash: String,
    pub verified: VerifiedLog,
    pub line: Vec<u8>,
}

/// Append a record of the first format. `known` is what an earlier append verified, or the default.
pub fn append(known: &VerifiedLog, existing: Vec<u8>, record_core: &Map) -> Result<Append> {
    let text = |name: &str| record_core.get(name).and_then(Json::as_str).unwrap_or("");
    require(
        text("schema") == LOG_SCHEMA_V1,
        &format!("log record schema must be {LOG_SCHEMA_V1}"),
    )?;
    require(!text("op").is_empty(), "log record op must be set")?;
    require(
        !text("created_at").is_empty(),
        "log record created_at must be set",
    )?;
    let mut record = record_core.clone();
    record.insert("prev_record_hash".to_owned(), head_of(&existing)?.into());
    record_core.values().try_for_each(check_integers)?;
    let record_hash = stable_sha256(&Json::Object(record.clone()))?;
    record.insert("record_hash".to_owned(), record_hash.as_str().into());
    let line = canonical_json_bytes(&Json::Object(record))?;
    // A caller's own record_hash changes the hash of the stored record. Every later append would then refuse the
    // whole log.
    let read_back = loads_utf8(&line)?;
    require(
        stable_sha256(&without_hash(mapping(&read_back)?))? == record_hash,
        "log record does not read back as written",
    )?;
    Ok(Append {
        record_hash,
        verified: known.check(existing)?,
        line,
    })
}

/// Append a planned commit, if the log still ends where the plan was made.
pub fn append_prepared(
    known: &VerifiedLog,
    existing: Vec<u8>,
    planned: &CommitBundle,
    expected_head: &str,
) -> Result<Append> {
    let validated =
        validate_commit_bundle(planned).map_err(|reject| Error::value(reject.to_string()))?;
    require(
        validated.expected_head() == expected_head,
        "prepared record is bound to another head",
    )?;
    require(
        head_of(&existing)? == expected_head,
        "commit conflict: authoritative log head changed",
    )?;
    Ok(Append {
        record_hash: validated.record_hash().to_owned(),
        verified: known.check(existing)?,
        line: canonical_json_bytes(validated.record().as_json())?,
    })
}

fn head_of(log: &[u8]) -> Result<String> {
    head(last_line(log, true).unwrap_or_default())
}

/// The hash in the last line of a log, or empty text for the empty line of an empty log.
pub fn head(last_line: &[u8]) -> Result<String> {
    if last_line.is_empty() {
        return Ok(String::new());
    }
    parsed_line(decode_utf8(last_line)?, "the last line")?
        .get("record_hash")
        .and_then(as_ref)
        .map(str::to_owned)
        .ok_or_else(|| Error::validation("log corruption: invalid record_hash"))
}

/// The last line that is not blank, from the last bytes of a log. There is no answer when `tail` is not the whole
/// log and does not show where that line starts: then read more. So the head of a long log takes few reads.
#[must_use]
pub fn last_line(tail: &[u8], is_whole: bool) -> Option<&[u8]> {
    let is_space = |byte: &u8| byte.is_ascii_whitespace() || *byte == b'\x0b';
    let shows_start = || {
        let end = tail.iter().rposition(|byte| !is_space(byte));
        end.is_some_and(|end| tail[..end].contains(&b'\n'))
    };
    if !is_whole && !shows_start() {
        return None;
    }
    tail.rsplit(|byte| matches!(byte, b'\n' | b'\r'))
        .find(|line| !line.iter().all(is_space))
        .or(Some(&[]))
}

/// Every record of a log file's text. Python stops at the first error.
pub fn raw_records(text: &str) -> impl Iterator<Item = Result<Json>> + '_ {
    parsed_lines(text, 0)
}

/// The records in the lines after the first `count` records. Blank lines are no records.
fn parsed_lines(text: &str, count: usize) -> impl Iterator<Item = Result<Json>> + '_ {
    lines(text)
        .filter(|line| !strip(line).is_empty())
        .zip(count + 1..)
        .map(|(line, place)| parsed_line(strip(&line), &format!("line {place}")))
}

fn parsed_line(line: &str, place: &str) -> Result<Json> {
    let record = loads(line).map_err(|error| {
        Error::validation(format!("log corruption: {place} is not JSON: {error}"))
    })?;
    require(
        record.as_object().is_some(),
        &format!("log corruption: {place} is not an object"),
    )?;
    Ok(record)
}

/// The records that the index and the doctor read: each commit becomes the records of its objects and blobs.
pub fn records(text: &str) -> impl Iterator<Item = Result<Json>> + '_ {
    raw_records(text).flat_map(|record| match record.and_then(logical_records) {
        Ok(rows) => rows,
        Err(error) => vec![Err(error)],
    })
}

fn logical_records(record: Json) -> Result<Vec<Result<Json>>> {
    let fields = mapping(&record)?;
    let text = |name: &str| fields.get(name).and_then(Json::as_str);
    if text("schema") == Some(LOG_SCHEMA_V2) && text("op") == Some("commit_bundle") {
        return Ok(logical_commit_records(fields));
    }
    Ok(vec![Ok(record)])
}

fn logical_commit_records(record: &Map) -> Vec<Result<Json>> {
    let text = |fields: &Map, name: &str, default: &str| {
        fields.get(name).map_or_else(|| default.to_owned(), to_str)
    };
    let policy_version = record
        .get("receipt")
        .and_then(|receipt| receipt.get("policy_version"))
        .and_then(Json::as_str);
    let commit = LogicalCommit {
        created_at: text(record, "created_at", "").into(),
        record_hash: text(record, "record_hash", ""),
        authority_scope: policy_version.and_then(logical_authority_scope),
    };
    let object = |item: &Map| commit.add_object(&text(item, "ref", ""), &text(item, "schema", ""));
    let blob = |item: &Map| {
        let media_type = text(item, "media_type", "application/octet-stream");
        commit.add_blob(&text(item, "ref", ""), &media_type)
    };
    let mut rows = Vec::new();
    match iterated(record.get("objects")) {
        Ok(items) => rows.extend(items.iter().filter_map(Json::as_object).map(object).map(Ok)),
        Err(error) => return vec![Err(error)],
    }
    match iterated(record.get("blobs")) {
        Ok(items) => rows.extend(items.iter().filter_map(Json::as_object).map(blob).map(Ok)),
        Err(error) => rows.push(Err(error)),
    }
    rows
}

/// What Python's `for item in value or ()` visits. The characters of a text and the keys of an object are left out:
/// no caller looks at an item that is not an object.
fn iterated(value: Option<&Json>) -> Result<&[Json]> {
    match value {
        Some(Json::Array(items)) => Ok(items),
        Some(value @ (Json::Bool(_) | Json::Int(_) | Json::Float(_))) if value.is_truthy() => Err(
            Error::wrong_type(format!("'{}' object is not iterable", value.type_name())),
        ),
        _ => Ok(&[]),
    }
}

/// Check every record of a log file's text.
pub fn verify(text: &str) -> Result<Tip> {
    Tip::default().after_all(raw_records(text))
}

/// Where a log ends, without a check of its records.
pub fn stats(text: &str) -> Result<Tip> {
    let mut tip = Tip::default();
    for record in raw_records(text) {
        tip.count += 1;
        tip.head = mapping(&record?)?
            .get("record_hash")
            .map_or_else(String::new, to_str);
    }
    Ok(tip)
}

/// The record's fields, or the error of Python's `record.get`.
pub fn mapping(record: &Json) -> Result<&Map> {
    record.as_object().ok_or_else(|| {
        Error::new(
            "AttributeError",
            format!("'{}' object has no attribute 'get'", record.type_name()),
        )
    })
}

fn without_hash(record: &Map) -> Json {
    let mut rest = record.clone();
    rest.shift_remove("record_hash");
    Json::Object(rest)
}

/// The lines that Python reads from a text file: `\n`, `\r\n` and `\r` end a line, and each becomes `\n`.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let Some(end) = rest.find(['\n', '\r']) else {
            return Some(Cow::Borrowed(std::mem::take(&mut rest)));
        };
        let (line, after) = rest.split_at(end);
        if let Some(after) = after.strip_prefix('\n') {
            let line = &rest[..=end];
            rest = after;
            return Some(Cow::Borrowed(line));
        }
        rest = after.strip_prefix("\r\n").unwrap_or(&after[1..]);
        Some(Cow::Owned(format!("{line}\n")))
    })
}

/// Python's `text.strip()`, for which the four ASCII separators are spaces too.
pub(crate) fn strip(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}
