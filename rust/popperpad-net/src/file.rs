//! The same data as one file, for a stick, a shared folder or a mail.
//!
//! First a line that says what this is, then signed lines as they are, then files, each after a line with its size.
//! Nothing in it is secret, and whoever reads it checks everything as if it came from the network.

use crate::identity::os;
use crate::store::{Lane, Store, MAX_BLOB};
use crate::wire::MAX_BATCH;
use popperpad_commons::entry::MAX_BYTES;
use popperpad_commons::name::Ref;
use popperpad_commons::value::bad;
use popperpad_core::{Error, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const TITLE: &[u8] = b"popperpad commons 1\n";
const SIZE: &[u8] = b"file ";

/// What a file brought.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Imported {
    /// New here.
    pub lines: usize,
    pub blobs: usize,
    /// Lines that fail their own check, and files that nothing here asks for.
    pub refused: usize,
}

/// Write everything by us and the people we know. Strangers stay out. Returns the number of lines.
pub fn export_file(store: &Store, path: &Path) -> Result<usize> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = Path::new(&part);
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(part)
        .map_err(|error| os(&error, part))?;
    let written = write_all(store, BufWriter::new(file));
    let done = written.and_then(|count| {
        fs::rename(part, path).map_err(|error| os(&error, path))?;
        Ok(count)
    });
    if done.is_err() {
        // What is left of it is of no use, and the first error is the one to show.
        let _ = fs::remove_file(part);
    }
    done
}

fn failed(error: io::Error) -> Error {
    Error::new("OSError", format!("the file: {error}"))
}

fn write_all(store: &Store, mut out: BufWriter<File>) -> Result<usize> {
    out.write_all(TITLE).map_err(failed)?;
    let mut count = 0;
    let heads = store.heads()?;
    for head in heads.iter().filter(|head| head.lane < Lane::Newcomer) {
        let mut from = Some(0);
        while let Some(at) = from {
            let part = store.part(&head.feed, at, MAX_BATCH)?;
            for line in &part.lines {
                out.write_all(line).map_err(failed)?;
            }
            count += part.lines.len();
            from = part.more;
        }
    }
    for name in store.known_blobs()? {
        // One may have gone since the list was made.
        if let Some(data) = store.blob(&name)? {
            writeln!(out, "file {}", data.len()).map_err(failed)?;
            out.write_all(&data).map_err(failed)?;
            out.write_all(b"\n").map_err(failed)?;
        }
    }
    let file = out
        .into_inner()
        .map_err(|error| failed(error.into_error()))?;
    file.sync_all().map_err(failed)?;
    Ok(count)
}

/// Take in a file from anybody. What is wrong in it is counted and left out.
pub fn import_file(store: &Store, path: &Path, now: u64) -> Result<Imported> {
    let file = File::open(path).map_err(|error| os(&error, path))?;
    let mut source = BufReader::new(file);
    if next_line(&mut source, TITLE.len())? != TITLE {
        return bad("This is not a file from PopperPad.");
    }
    let mut found = Imported::default();
    let mut batch = Vec::new();
    loop {
        let line = next_line(&mut source, MAX_BYTES)?;
        let size = line.strip_prefix(SIZE);
        if batch.len() + line.len() > MAX_BATCH || size.is_some() || line.is_empty() {
            let taken = store.take(crate::wire::lines(&batch), now)?;
            found.lines += taken.added.len();
            found.refused += taken.refused;
            batch.clear();
        }
        match size {
            _ if line.is_empty() => return Ok(found),
            None => batch.extend_from_slice(&line),
            Some(size) => {
                let data = next_file(&mut source, size)?;
                let name = Ref::of(&data);
                if !store.has_blob(&name)? {
                    let kept = store.put_blob(&name, &data, now)?;
                    found.blobs += usize::from(kept);
                    found.refused += usize::from(!kept);
                }
            }
        }
    }
}

/// A line with its line feed, or nothing at the end of the file.
fn next_line(source: &mut impl BufRead, most: usize) -> Result<Vec<u8>> {
    let mut line = Vec::new();
    let size = source
        .take(most as u64)
        .read_until(b'\n', &mut line)
        .map_err(failed)?;
    if size > 0 && line.last() != Some(&b'\n') {
        return bad("This file is damaged or was cut short.");
    }
    Ok(line)
}

fn next_file(source: &mut impl BufRead, size: &[u8]) -> Result<Vec<u8>> {
    let size = std::str::from_utf8(size)
        .ok()
        .and_then(|text| text.trim_end().parse().ok());
    let Some(size) = size.filter(|size| (1..=MAX_BLOB).contains(size)) else {
        return bad("This file is damaged.");
    };
    let mut data = vec![0; size + 1];
    let read = source.read_exact(&mut data);
    if read.is_err() || data.pop() != Some(b'\n') {
        return bad("This file is damaged or was cut short.");
    }
    Ok(data)
}
