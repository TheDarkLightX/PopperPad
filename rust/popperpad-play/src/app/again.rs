//! A second start on the same home: find the PopperPad that is already open, and let it open one more page.
//!
//! The running app leaves a note with its port and a secret. After a crash the note stays, and another program may get
//! that port. So both sides show that they know the secret, neither sends it, and the answer to one question is no
//! use for another.

use super::door::{locked, Door};
use super::{broken, open, rules, write_private};
use crate::say::Refuse;
use popperpad_commons::name::bytes32;
use popperpad_commons::value::{encode, Fields};
use popperpad_core::{object, Json, Result};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

/// A program on this computer answers in milliseconds. A stranger on the port must not hold up a start for long.
const PATIENCE: Duration = Duration::from_secs(3);
/// The answer has a few hundred bytes and its head about as many.
const MAX_ANSWER: u64 = 16 * 1024;
/// A number, 64 digits and their names.
const MAX_NOTE: u64 = 1024;

/// The PopperPad that was already open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub url: String,
    /// To type where the browser did not open, once and for two minutes.
    pub code: String,
    /// Whether a browser seems to have started.
    pub opened: bool,
}

/// Who shows that it knows the secret.
#[derive(Clone, Copy)]
enum Side {
    Second,
    First,
}

/// Where the app of this home is open now. A note alone is not believed.
#[must_use]
pub fn find_running(home: &Path) -> Option<String> {
    ask(home, false).map(|(port, _)| url(port))
}

/// Open one more page of the app that already serves this home. None if there is none.
#[must_use]
pub fn open_running(home: &Path) -> Option<Running> {
    let (port, told) = ask(home, true)?;
    let file = told.get("file")?.as_str()?;
    let opened = open::is_file_name(file) && open::browse(&home.join(file)).is_ok();
    Some(Running {
        url: url(port),
        code: told.get("code")?.as_str()?.to_owned(),
        opened,
    })
}

fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

fn note_path(home: &Path) -> PathBuf {
    home.join("app.json")
}

/// The one who holds the home's lock writes here, so nobody else does at the same time.
pub fn leave_note(home: &Path, door: &Door) -> Result<()> {
    let note = object! {"port" => u32::from(door.port()), "secret" => hex::encode(door.note())};
    let text = String::from_utf8_lossy(&encode(&note)?).into_owned();
    let (path, new) = (note_path(home), home.join("app.json.new"));
    // One that a crash left half written is in the way of the new one.
    _ = fs::remove_file(&new);
    let written = write_private(&new, &text).and_then(|()| fs::rename(&new, &path));
    written.map_err(|error| broken("PopperPad cannot write in its folder", &error))
}

pub fn take_note_away(home: &Path) {
    // A note that stays is asked, does not answer and is ignored.
    _ = fs::remove_file(note_path(home));
}

/// The port and secret in a note that only this person can have written and read.
fn read_note(home: &Path) -> Option<(u16, [u8; 32])> {
    let path = note_path(home);
    let about = fs::symlink_metadata(&path).ok()?;
    let ours = about.is_file() && about.uid() == fs::metadata(home).ok()?.uid();
    if !ours || about.mode() & 0o077 != 0 || about.len() > MAX_NOTE {
        return None;
    }
    let note = rules::value(&fs::read(&path).ok()?).ok()?;
    let note = Fields::of(&note, &["port", "secret"], "note").ok()?;
    let port = note.between("port", 1, u64::from(u16::MAX)).ok()?;
    let secret = bytes32(note.at("secret").as_str()?).ok()?;
    Some((u16::try_from(port).ok()?, secret))
}

/// Every part has a fixed length, so nothing can be added to a proof.
fn proof(secret: &[u8; 32], side: Side, port: u16, asked: &[u8; 32]) -> String {
    let digest = Sha256::new()
        .chain_update(secret)
        .chain_update([side as u8])
        .chain_update(port.to_be_bytes())
        .chain_update(asked)
        .finalize();
    hex::encode(digest)
}

/// Ask the app that the note names, and believe the answer only with its proof.
fn ask(home: &Path, open: bool) -> Option<(u16, Json)> {
    let (port, secret) = read_note(home)?;
    let mut asked = [0; 32];
    getrandom::fill(&mut asked).ok()?;
    let question = object! {
        "ask" => hex::encode(asked), "open" => open, "proof" => proof(&secret, Side::Second, port, &asked),
    };
    let told = post(port, &encode(&question).ok()?)?;
    let shown = told.get("proof")?.as_str()?;
    (shown == proof(&secret, Side::First, port, &asked)).then_some((port, told))
}

fn post(port: u16, body: &[u8]) -> Option<Json> {
    let until = Instant::now() + PATIENCE;
    let left = || until.checked_duration_since(Instant::now());
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, left()?).ok()?;
    stream.set_write_timeout(left()).ok()?;
    let head = format!(
        "POST /api/door HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(&[head.as_bytes(), body].concat()).ok()?;
    let (mut answer, mut piece) = (Vec::new(), [0; 1024]);
    loop {
        stream
            .set_read_timeout(Some(left().filter(|left| !left.is_zero())?))
            .ok()?;
        match stream.read(&mut piece).ok()? {
            0 => break,
            size => answer.extend_from_slice(&piece[..size]),
        }
        if answer.len() as u64 > MAX_ANSWER {
            return None;
        }
    }
    let gap = answer.windows(4).position(|four| four == b"\r\n\r\n")?;
    let good = answer.starts_with(b"HTTP/1.1 200 ");
    good.then(|| rules::value(&answer[gap + 4..]).ok())?
}

/// The running app's side. It opens a page only for somebody who read the note.
pub fn answer(door: &Door, home: &Path, question: &Json) -> Result<Json, Refuse> {
    let wrong = |_| locked("This is not PopperPad's own question.");
    let question = Fields::of(question, &["ask", "open", "proof"], "question").map_err(wrong)?;
    let asked = question.at("ask").as_str().unwrap_or_default();
    let asked = bytes32(asked).map_err(wrong)?;
    let secret = door.note();
    let expected = proof(&secret, Side::Second, door.port(), &asked);
    let shown = question.at("proof").as_str().unwrap_or_default();
    let known: bool = shown.as_bytes().ct_eq(expected.as_bytes()).into();
    if !known {
        return Err(locked("This is not PopperPad's own question."));
    }
    let proof = proof(&secret, Side::First, door.port(), &asked);
    if !question.flag("open").map_err(wrong)? {
        return Ok(object! {"proof" => proof});
    }
    let file = door.file(home);
    let name = file
        .ok()
        .and_then(|path| Some(path.file_name()?.to_str()?.to_owned()));
    Ok(object! {"code" => door.code(), "file" => name.unwrap_or_default(), "proof" => proof})
}
