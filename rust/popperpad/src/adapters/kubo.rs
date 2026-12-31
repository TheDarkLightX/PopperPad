//! A small client for the RPC API of an IPFS (Kubo) node.
//!
//! What the node returns is untrusted: its size and its time are bounded here, and the caller checks it by hash.

use super::bundle::{MAX_MANIFEST_BYTES, MAX_TOTAL_PAYLOAD_BYTES};
use crate::files;
use crate::http::{check_host, is_http_error, Connection, Limits, Parts, Response, Server};
use num_bigint::BigInt;
use popperpad_core::discovery::url::{quote, urlencode, SplitUrl};
use popperpad_core::error::require;
use popperpad_core::json::loads_bytes;
use popperpad_core::pyrepr::to_str;
use popperpad_core::{Error, Json, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const DEFAULT_API: &str = "http://127.0.0.1:5001";
/// A week.
const MAX_TIMEOUT: u64 = 604_800;
/// The node may be silent for this long.
const SILENCE: Duration = Duration::from_secs(120);
/// One line for each file and folder that was added.
const MAX_REPLY_BYTES: u64 = 16_777_216;
const MAX_LINE_BYTES: usize = 65_536;
/// Besides its payloads a bundle holds its manifest and an index that repeats the refs in it.
const MAX_RETRIEVED_BYTES: u64 = MAX_TOTAL_PAYLOAD_BYTES + 2 * MAX_MANIFEST_BYTES;
/// The largest manifest names fewer than 14,200 payloads. Each is one file in at most one folder of its own.
const MAX_RETRIEVED_ENTRIES: usize = 32_768;
const CHUNK: u64 = 1_048_576;
const TAR_BLOCK: u64 = 512;

/// Talks to one node. It follows no redirect, uses no proxy, and spends only so many seconds on a request.
#[derive(Debug)]
pub struct KuboClient {
    server: Server,
    timeout: u64,
}

impl KuboClient {
    pub fn new(api: &str, timeout: &BigInt) -> Result<Self> {
        let refused =
            || Error::validation(format!("the IPFS API address must look like {DEFAULT_API}"));
        let parts = SplitUrl::new(api).map_err(|_| refused())?;
        let port = parts.port().map_err(|_| refused())?;
        let host = parts.hostname();
        let is_plain = matches!(&*parts.scheme, "http" | "https")
            && matches!(&*parts.path, "" | "/")
            && parts.query.is_empty()
            && parts.fragment.is_empty()
            && parts.username().is_none_or(str::is_empty);
        let host = host.filter(|_| is_plain).ok_or_else(refused)?;
        let timeout = u64::try_from(timeout).ok();
        let timeout = timeout.filter(|time| (1..=MAX_TIMEOUT).contains(time));
        let timeout = timeout.ok_or_else(|| {
            let range = format!("between 1 and {MAX_TIMEOUT} seconds");
            Error::validation(format!("the time limit must be {range}"))
        })?;
        let is_https = parts.scheme == "https";
        let server = Server {
            is_https,
            host,
            port: port.unwrap_or(if is_https { 443 } else { 80 }),
        };
        Ok(Self { server, timeout })
    }

    /// Add and pin a folder. Returns the content id of its root.
    pub fn add_dir(&self, folder: &Path) -> Result<String> {
        let mut random = [0; 16];
        let filled = getrandom::fill(&mut random);
        filled.map_err(|error| Error::new("OSError", error.to_string()))?;
        let boundary = hex::encode(random);
        let kind = format!("multipart/form-data; boundary={boundary}");
        let options = [("cid-version", "1"), ("pin", "true"), ("progress", "false")];
        let mut parts = Multipart::new(folder, boundary)?;
        let reply = self.call(
            "add",
            &options,
            &[("Content-Type", &kind)],
            Some(&mut parts),
        )?;
        let mut found = Vec::new();
        for line in lines(&reply) {
            let entry = loads_bytes(line)?;
            require(
                entry.as_object().is_some(),
                "the IPFS node's reply is malformed",
            )?;
            let text = |name: &str| entry.get(name).and_then(Json::as_str);
            if text("Type") == Some("error") {
                let message = entry.get("Message").unwrap_or(&Json::Null);
                return Err(failed(format!("IPFS failed: {}", to_str(message))));
            }
            if text("Name") == Some("bundle") {
                found.push(text("Hash").map(str::to_owned));
            }
        }
        match &mut found[..] {
            [Some(cid)] => Ok(std::mem::take(cid)),
            _ => Err(Error::validation(
                "the IPFS node did not report the added directory",
            )),
        }
    }

    pub fn pin(&self, cid: &str) -> Result<()> {
        self.call("pin/add", &[("arg", cid)], &[], None).map(drop)
    }

    pub fn is_pinned(&self, cid: &str) -> Result<bool> {
        let query = [("arg", cid), ("type", "recursive")];
        let (status, reply) = self.read("pin/ls", &query, &[], None)?;
        if status == 200 {
            return Ok(true);
        }
        let message = error_message(&reply);
        require(
            message.contains("is not pinned"),
            &format!("IPFS pin/ls failed: {message}"),
        )?;
        Ok(false)
    }

    /// Write what `cid` names into a folder, but nothing that is too large for a bundle.
    pub fn get(&self, cid: &str, out: &Path) -> Result<()> {
        self.ask("get", &[("arg", cid)], &[], None, |mut response| {
            if response.status != 200 {
                let reply = response.read(MAX_LINE_BYTES as u64)?;
                let message = error_message(&reply);
                return Err(failed(format!("IPFS get failed: {message}")));
            }
            extract(&mut response, out)
        })
    }

    /// The whole reply to a command that must succeed.
    fn call(
        &self,
        command: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: Option<Parts<'_>>,
    ) -> Result<Vec<u8>> {
        let (status, reply) = self.read(command, query, headers, body)?;
        if status != 200 {
            let message = error_message(&reply);
            return Err(failed(format!("IPFS {command} failed: {message}")));
        }
        Ok(reply)
    }

    fn read(
        &self,
        command: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: Option<Parts<'_>>,
    ) -> Result<(u16, Vec<u8>)> {
        self.ask(command, query, headers, body, |mut response| {
            let reply = response.read(MAX_REPLY_BYTES + 1)?;
            require(
                reply.len() as u64 <= MAX_REPLY_BYTES,
                &format!("the IPFS node's reply to {command} is too long"),
            )?;
            match response.missing() {
                None => Ok((response.status, reply)),
                Some(missing) => {
                    let read = reply.len();
                    let text =
                        format!("IncompleteRead({read} bytes read, {missing} more expected)");
                    Err(Error::new("IncompleteRead", text))
                }
            }
        })
    }

    fn ask<T>(
        &self,
        command: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: Option<Parts<'_>>,
        use_reply: impl FnOnce(Response) -> Result<T>,
    ) -> Result<T> {
        check_host(&self.server.host)?;
        let timeout = Duration::from_secs(self.timeout);
        let limits = Limits {
            silence: SILENCE.min(timeout),
            deadline: Instant::now() + timeout,
        };
        let target = format!("/api/v0/{command}?{}", urlencode(query));
        let done = Connection::open(&self.server, limits)
            .and_then(|connection| connection.request("POST", &target, headers, body))
            .and_then(use_reply);
        match done {
            // What came last may be cut off.
            Ok(_) if limits.is_over() => Err(self.too_late(command)),
            Err(error) if limits.is_over() && error.class != "RuntimeError" => {
                Err(self.too_late(command))
            }
            Err(error) if is_http_error(&error) => Err(failed(format!(
                "IPFS {command} failed: {}: {}",
                error.class, error.message
            ))),
            done => done,
        }
    }

    fn too_late(&self, command: &str) -> Error {
        let seconds = self.timeout;
        failed(format!("IPFS {command} took more than {seconds} seconds"))
    }
}

fn failed(problem: String) -> Error {
    Error::new("RuntimeError", problem)
}

/// The lines of a reply. A very long one comes in parts, which are then no JSON.
fn lines(reply: &[u8]) -> impl Iterator<Item = &[u8]> {
    let lines = reply.split_inclusive(|byte| *byte == b'\n');
    lines.flat_map(|line| line.chunks(MAX_LINE_BYTES))
}

fn error_message(reply: &[u8]) -> String {
    let start = &reply[..reply.len().min(MAX_LINE_BYTES)];
    let message = loads_bytes(start).ok();
    let message = message.as_ref().and_then(|reply| reply.get("Message"));
    message.map_or_else(
        || {
            let start = String::from_utf8_lossy(&reply[..reply.len().min(200)]);
            popperpad_core::pytext::strip(&start).to_owned()
        },
        to_str,
    )
}

/// The files of a folder as the parts of a form.
struct Multipart {
    root: PathBuf,
    boundary: String,
    /// In the order in which they are sent, the last one first.
    files: Vec<PathBuf>,
    open: Option<File>,
    is_ended: bool,
}

impl Multipart {
    fn new(root: &Path, boundary: String) -> Result<Self> {
        let mut files = files::below(root)?;
        files.reverse();
        Ok(Self {
            root: root.to_owned(),
            boundary,
            files,
            open: None,
            is_ended: false,
        })
    }

    fn part(&mut self) -> Result<Vec<u8>> {
        if let Some(file) = &mut self.open {
            let mut chunk = Vec::new();
            let read = file.take(CHUNK).read_to_end(&mut chunk);
            read.map_err(|error| files::os_error_without_path(&error))?;
            if !chunk.is_empty() {
                return Ok(chunk);
            }
            self.open = None;
            return Ok(b"\r\n".to_vec());
        }
        while let Some(path) = self.files.pop() {
            require(
                !path.is_symlink(),
                &format!("a bundle must not contain symlinks: {}", path.display()),
            )?;
            if !path.is_file() {
                continue;
            }
            let name = path.strip_prefix(&self.root).unwrap_or(&path);
            let name = quote(&format!("bundle/{}", name.display()));
            let opened = File::open(&path).map_err(|error| files::os_error(&error, &path))?;
            self.open = Some(opened);
            let head = format!(
                "--{}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n",
                self.boundary
            );
            return Ok(head.into_bytes());
        }
        self.is_ended = true;
        Ok(format!("--{}--\r\n", self.boundary).into_bytes())
    }
}

impl Iterator for Multipart {
    type Item = Result<Vec<u8>>;

    fn next(&mut self) -> Option<Self::Item> {
        (!self.is_ended).then(|| self.part())
    }
}

/// One file or folder in a tar stream.
struct Entry {
    name: String,
    size: u64,
    is_folder: bool,
}

/// Unpack plain files and folders below `out`. Each folder needs an entry of its own, before what it holds.
fn extract(reply: &mut Response, out: &Path) -> Result<()> {
    let (mut entries, mut total) = (0, 0);
    while let Some(entry) = next_entry(reply)? {
        entries += 1;
        total += entry.size;
        require(
            entries <= MAX_RETRIEVED_ENTRIES,
            "the retrieved directory has too many entries",
        )?;
        require(
            total <= MAX_RETRIEVED_BYTES,
            "the retrieved directory is too large",
        )?;
        let target = files::join(out, &entry.name);
        let failed = |error| files::os_error(&error, &target);
        if entry.is_folder {
            fs::create_dir(&target).map_err(failed)?;
            continue;
        }
        let mut new = OpenOptions::new();
        let mut file = new
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(failed)?;
        let mut left = entry.size;
        while left > 0 {
            let data = exactly(reply, left.min(CHUNK))?;
            left -= data.len() as u64;
            let written = file.write_all(&data);
            written.map_err(|error| files::os_error_without_path(&error))?;
        }
        exactly(reply, entry.size.next_multiple_of(TAR_BLOCK) - entry.size)?;
    }
    Ok(())
}

/// The next entry, or nothing at the end of the tar stream.
///
/// This reads the one form that a node writes: an extended header with the time and any long name, then the entry.
fn next_entry(reply: &mut Response) -> Result<Option<Entry>> {
    let mut header = exactly(reply, TAR_BLOCK)?;
    if header.iter().all(|byte| *byte == 0) {
        return Ok(None);
    }
    let (mut kind, mut size) = kind_and_size(&header)?;
    let mut long_name = Vec::new();
    if kind == b'x' {
        require(
            size <= TAR_BLOCK,
            "an extended header in the retrieved directory is too long",
        )?;
        let data = exactly(reply, TAR_BLOCK)?;
        let data = data
            .iter()
            .copied()
            .take(usize::try_from(size).unwrap_or(0));
        for record in split_lines(&data.collect::<Vec<u8>>()) {
            let name = extended_record(record);
            let name = name.ok_or_else(|| {
                Error::validation("unexpected extended header in the retrieved directory")
            })?;
            if !name.is_empty() {
                long_name = name.to_vec();
            }
        }
        header = exactly(reply, TAR_BLOCK)?;
        (kind, size) = kind_and_size(&header)?;
    }
    if long_name.is_empty() {
        let name = header[..100].split(|byte| *byte == 0).next();
        long_name = name.unwrap_or_default().to_vec();
    }
    let name = String::from_utf8_lossy(&long_name).into_owned();
    require(
        matches!(kind, b'0' | b'5'),
        &format!("unexpected kind of entry in the retrieved directory: {name}"),
    )?;
    require(
        is_entry_name(&name),
        &format!("unexpected name in the retrieved directory: {name}"),
    )?;
    Ok(Some(Entry {
        name,
        size,
        is_folder: kind == b'5',
    }))
}

/// Python's `data.splitlines()`.
fn split_lines(data: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let end = rest.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
        let end = end.unwrap_or(rest.len());
        lines.push(&rest[..end]);
        let ends_twice = rest[end..].starts_with(b"\r\n");
        rest = &rest[rest.len().min(end + 1 + usize::from(ends_twice))..];
    }
    lines
}

/// The path in a record like `30 path=some/name`, which is empty for a time. Nothing for any other record.
fn extended_record(record: &[u8]) -> Option<&[u8]> {
    let space = record.iter().position(|byte| *byte == b' ')?;
    let (length, field) = (&record[..space], &record[space + 1..]);
    if length.is_empty() || !length.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if let Some(name) = field.strip_prefix(b"path=") {
        return Some(name);
    }
    let is_time = [b"atime=", b"ctime=", b"mtime="].iter();
    let is_time = is_time.copied().any(|time| field.starts_with(time));
    is_time.then_some(&[])
}

/// The deepest file in a bundle is `objects/sha256/ab/sha256-....json`, in the folder named after the content id.
fn is_entry_name(name: &str) -> bool {
    let parts: Vec<&str> = name.strip_suffix('/').unwrap_or(name).split('/').collect();
    let is_plain = |part: &&str| {
        part.starts_with(|first: char| first.is_ascii_alphanumeric())
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    parts.len() <= 5 && parts.iter().all(is_plain)
}

fn kind_and_size(header: &[u8]) -> Result<(u8, u64)> {
    let (digits, end) = (&header[124..135], header[135]);
    let is_size = digits.iter().all(|digit| matches!(digit, b'0'..=b'7'));
    require(
        is_size && matches!(end, b' ' | 0) && header[257..263] == *b"ustar\0",
        "the retrieved directory is not a tar stream",
    )?;
    let value = |size, digit: &u8| size << 3 | u64::from(digit - b'0');
    Ok((header[156], digits.iter().fold(0, value)))
}

fn exactly(reply: &mut Response, size: u64) -> Result<Vec<u8>> {
    let data = reply.read(size)?;
    require(
        data.len() as u64 == size,
        "the retrieved directory was cut off",
    )?;
    Ok(data)
}
