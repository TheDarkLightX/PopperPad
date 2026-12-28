//! Who this computer is: one key, made on the first start without asking, in a file only its owner can read.
//!
//! One key is one feed, and two computers that write to the same feed would contradict each other. So each computer
//! has its own key, and the profiles of both say that the other is the same person. There is no master key to carry
//! between computers, a lost computer takes only its own key with it, and a reader needs one rule: a link counts when
//! both sides name each other.

use crate::words;
use ed25519_dalek::{Signer, SigningKey};
use hkdf::Hkdf;
use popperpad_commons::name::Key;
use popperpad_commons::value::{bad, decode, encode, key, rising, Bounds, Fields};
use popperpad_core::{object, Error, Json, Result};
use rustix::fs::OFlags;
use sha2::Sha256;
use std::collections::BTreeMap;
use std::fmt::{Debug, Formatter};
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

const FILE: &str = "me.json";
/// The key that the next start goes on with.
const NEXT: &str = "next.json";
const DOMAIN: &str = "popperpad/commons/identity/1\n";
/// The file is about 130 bytes.
const FILE_BOUNDS: Bounds = Bounds {
    bytes: 1_024,
    depth: 1,
    nodes: 3,
};
/// Letters that fit on one line of a phone next to a small picture.
pub const MAX_NAME: usize = 40;
/// More keys than one person sits at, few enough to look all of them up.
pub const MAX_COMPUTERS: usize = 8;

/// Everything about a person follows from the 16 bytes behind their twelve words.
#[derive(Clone)]
pub struct Me {
    pub id: Key,
    secret: [u8; words::SIZE],
    key: SigningKey,
}

impl Me {
    #[must_use]
    pub fn of(secret: [u8; words::SIZE]) -> Self {
        // The bytes are random, not chosen by a person, so a slow password hash would add nothing but a wait.
        let key = SigningKey::from_bytes(&derive(&secret, "key"));
        Self {
            id: Key(key.verifying_key().to_bytes()),
            secret,
            key,
        }
    }

    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }

    /// The backup. Whoever knows these words is this person.
    #[must_use]
    pub fn words(&self) -> [&'static str; words::COUNT] {
        words::write(&self.secret)
    }

    /// Secret bytes for one purpose, the same every time and after a restore. For example a witness's draws.
    #[must_use]
    pub fn private(&self, purpose: &str) -> [u8; 32] {
        derive(&self.secret, &format!("private\n{purpose}"))
    }
}

/// Shows whose key it is, not the key.
impl Debug for Me {
    fn fmt(&self, out: &mut Formatter<'_>) -> std::fmt::Result {
        write!(out, "Me({})", self.id)
    }
}

pub(crate) fn derive(secret: &[u8], purpose: &str) -> [u8; 32] {
    let mut out = [0; 32];
    Hkdf::<Sha256>::new(None, secret)
        .expand(format!("{DOMAIN}{purpose}").as_bytes(), &mut out)
        .expect("32 bytes are far below the most HKDF gives");
    out
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0; N];
    getrandom::fill(&mut out).map_err(|error| Error::new("OSError", error.to_string()))?;
    Ok(out)
}

// --- files only their owner can read ---------------------------------------------------------------------------------

pub(crate) fn os(error: &io::Error, path: &Path) -> Error {
    let class = match error.kind() {
        ErrorKind::NotFound => "FileNotFoundError",
        ErrorKind::PermissionDenied => "PermissionError",
        ErrorKind::AlreadyExists => "FileExistsError",
        _ => "OSError",
    };
    Error::new(class, format!("{}: {error}", path.display()))
}

/// Make a folder nobody else can look into, or refuse one that others can.
pub fn private_folder(path: &Path) -> Result<()> {
    step();
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|error| os(&error, path))?;
    let info = fs::metadata(path).map_err(|error| os(&error, path))?;
    only_mine(&info, info.is_dir(), path)
}

/// Refuse a file that is a link, or that anybody else can read or write.
pub(crate) fn private_file(path: &Path) -> Result<()> {
    let info = fs::symlink_metadata(path).map_err(|error| os(&error, path))?;
    only_mine(&info, info.is_file(), path)
}

fn only_mine(info: &Metadata, right_type: bool, path: &Path) -> Result<()> {
    let refuse = |why| {
        Err(Error::new(
            "PermissionError",
            format!("{} {why}", path.display()),
        ))
    };
    if !right_type {
        return refuse("is not what it should be");
    }
    if info.uid() != rustix::process::getuid().as_raw() || info.mode() & 0o077 != 0 {
        return refuse("can be read by other people on this computer");
    }
    Ok(())
}

/// A place where the tests kill the program, to see that whatever is on the disk then is whole.
pub(crate) fn step() {
    #[cfg(test)]
    crate::store::crash_tests::step();
}

/// A new private file. When this returns, it is on the disk and not only in memory.
pub(crate) fn create(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| os(&error, path))?;
    step();
    file.write_all(data)
        .and_then(|()| {
            step();
            file.sync_all()
        })
        .map_err(|error| os(&error, path))?;
    step();
    settle(path)
}

/// A new name in a folder survives a power cut only once the folder itself is written.
pub(crate) fn settle(path: &Path) -> Result<()> {
    let folder = path.parent().unwrap_or(path);
    File::open(folder)
        .and_then(|folder| folder.sync_all())
        .map_err(|error| os(&error, folder))
}

/// Give a private file new content in one step: a crash leaves the old one or the new one, never half of one.
pub(crate) fn replace(path: &Path, data: &[u8]) -> Result<()> {
    let fresh = path.with_extension("new");
    if exists(&fresh) {
        fs::remove_file(&fresh).map_err(|error| os(&error, &fresh))?;
    }
    create(&fresh, data)?;
    step();
    fs::rename(&fresh, path).map_err(|error| os(&error, path))?;
    step();
    settle(path)
}

/// Whether the name is taken, be it by a link that leads nowhere.
pub(crate) fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

// --- the key of this computer ----------------------------------------------------------------------------------------

#[must_use]
pub fn has_key(home: &Path) -> bool {
    exists(&home.join(FILE))
}

pub fn load(home: &Path) -> Result<Me> {
    load_file(&home.join(FILE))
}

pub(crate) fn load_file(path: &Path) -> Result<Me> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::NOFOLLOW.bits() as i32)
        .open(path)
        .map_err(|error| os(&error, path))?;
    let info = file.metadata().map_err(|error| os(&error, path))?;
    only_mine(&info, info.is_file(), path)?;
    let mut raw = Vec::new();
    file.take(FILE_BOUNDS.bytes as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|error| os(&error, path))?;
    parse(&raw).or_else(|_| bad(format!("{} is damaged", path.display())))
}

fn parse(raw: &[u8]) -> Result<Me> {
    let value = decode(raw, FILE_BOUNDS)?;
    let fields = Fields::of(&value, &["key", "secret"], "file")?;
    let mut secret = [0; words::SIZE];
    let digits = fields.text("secret", 2 * words::SIZE, 2 * words::SIZE)?;
    hex::decode_to_slice(digits, &mut secret).or_else(|_| bad("not hexadecimal"))?;
    match Me::of(secret) {
        me if me.id == fields.key("key")? => Ok(me),
        _ => bad("this secret belongs to another key"),
    }
}

fn file_of(me: &Me) -> Vec<u8> {
    let value = object! {"key" => me.id, "secret" => hex::encode(me.secret)};
    encode(&value).expect("two short texts")
}

/// A new key. One that is there is never replaced.
pub(crate) fn make(home: &Path) -> Result<Me> {
    let path = home.join(FILE);
    if exists(&path) {
        return Err(os(&ErrorKind::AlreadyExists.into(), &path));
    }
    let me = Me::of(random()?);
    replace(&path, &file_of(&me))?;
    Ok(me)
}

/// Bring back the person behind twelve words. The key that was here before stays in a file next to the new one.
///
/// Close the store first and open it again afterwards. It then waits until a peer has shown what this key wrote.
pub fn restore(home: &Path, text: &str) -> Result<Me> {
    become_person(home, Me::of(words::read(text)?))
}

/// Go on under a new key, because the old one has told two stories or somebody else knows its words.
///
/// Close the store first and open it again afterwards. The old key becomes a known person.
pub fn start_over(home: &Path) -> Result<Me> {
    become_person(home, Me::of(random()?))
}

/// Check twelve words while the store is open, and leave the key behind them for the next start, which goes on with it
/// before anything else runs.
pub fn prepare(home: &Path, text: &str) -> Result<()> {
    let me = Me::of(words::read(text)?);
    replace(&home.join(NEXT), &file_of(&me))
}

pub(crate) fn restore_prepared(home: &Path) -> Result<()> {
    let next = home.join(NEXT);
    if !exists(&next) {
        return Ok(());
    }
    become_person(home, load_file(&next)?)?;
    step();
    fs::remove_file(&next).map_err(|error| os(&error, &next))?;
    settle(&next)
}

fn become_person(home: &Path, me: Me) -> Result<Me> {
    private_folder(home)?;
    if has_key(home) {
        let old = load(home)?;
        if old.id == me.id {
            return Ok(old);
        }
        replace(&home.join(format!("me-{}.json", old.id)), &file_of(&old))?;
    }
    replace(&home.join(FILE), &file_of(&me))?;
    Ok(me)
}

// --- what others see -------------------------------------------------------------------------------------------------

/// What a `profile` line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// The keys of this person's other computers, rising.
    pub same: Vec<Key>,
}

impl Profile {
    /// The body of a `profile` line. An error can be shown to the person who chose the name.
    pub fn json(&self) -> Result<Json> {
        let mut same = self.same.clone();
        same.sort_unstable();
        same.dedup();
        let body = object! {"name" => self.name.clone(), "same" => same};
        Self::read(&body)?;
        Ok(body)
    }

    fn read(body: &Json) -> Result<Self> {
        let fields = Fields::of(body, &["name", "same"], "profile")?;
        let name = fields.text("name", 0, usize::MAX)?;
        if !visible(&name) || !(1..=MAX_NAME).contains(&name.chars().count()) {
            return bad(format!("A name has 1 to {MAX_NAME} visible letters."));
        }
        let same = fields.list("same")?;
        if same.len() >= MAX_COMPUTERS {
            return bad(format!(
                "One person has at most {MAX_COMPUTERS} computers here."
            ));
        }
        let same = same.iter().map(key).collect::<Result<Vec<_>>>()?;
        rising(&same)?;
        Ok(Self { name, same })
    }
}

/// The name and the other computers of a person, from the body of a `profile` line.
pub fn read_profile(body: &Json) -> Result<(String, Vec<Key>)> {
    Profile::read(body).map(|profile| (profile.name, profile.same))
}

/// Only letters one can see: an unseen one could make two names look alike or turn the text around.
fn visible(name: &str) -> bool {
    // Rust escapes a mark that has no letter to stand on, as it does with everything that cannot be printed.
    let starts_with_a_letter = name.chars().next().is_none_or(|first| {
        matches!(first, '"' | '\'' | '\\') || first.escape_debug().count() == 1
    });
    name.trim() == name && starts_with_a_letter && !name.chars().any(unseen)
}

/// Controls, spaces other than the usual one, and what Unicode calls format characters, private or ignorable.
fn unseen(letter: char) -> bool {
    letter.is_control()
        || letter.is_whitespace() && letter != ' '
        || matches!(letter as u32,
            0xAD | 0x34F | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890 | 0x891 | 0x8E2 | 0x115F | 0x1160
            | 0x17B4 | 0x17B5 | 0x180B..=0x180F | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0x2800
            | 0x3164 | 0xE000..=0xF8FF | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB | 0x110BD | 0x110CD
            | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..)
}

/// Key -> the lowest key of the same person, from each key's latest profile. Both sides must name each other.
#[must_use]
pub fn people(profiles: &BTreeMap<Key, Profile>) -> BTreeMap<Key, Key> {
    let names = |from: &Key, to: &Key| {
        profiles
            .get(from)
            .is_some_and(|profile| profile.same.contains(to))
    };
    let mut found = BTreeMap::new();
    for first in profiles.keys() {
        let mut todo = if found.contains_key(first) {
            Vec::new()
        } else {
            vec![*first]
        };
        while let Some(at) = todo.pop() {
            if found.insert(at, *first).is_none() {
                let same = profiles[&at].same.iter().copied();
                todo.extend(same.filter(|other| names(other, &at) && !found.contains_key(other)));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path)
            .expect("a file")
            .permissions()
            .mode()
            & 0o777
    }

    #[test]
    fn a_key_follows_from_its_words_the_same_way_for_ever() {
        // Computed with another implementation of HKDF and Ed25519.
        let me = Me::of(std::array::from_fn(|i| i as u8));
        assert_eq!(
            me.id.to_string(),
            "31a3661f55b4998722cc0afe9c6a98a7a2516c4a8f61bc6638bf81446fa8a6bc"
        );
        assert_eq!(
            hex::encode(me.private("witness")),
            "54afdaf6e18ce73bda186ca640d8b3112547cb9dc6d407b8932c0d48e54609f6"
        );
        assert_eq!(
            me.words().join(" "),
            "abandon amount liar amount expire adjust cage candy arch gather drum buyer"
        );
        assert_ne!(me.private("witness"), me.private("other"));
        assert_eq!(format!("{me:?}"), format!("Me({})", me.id));
    }

    #[test]
    fn files_are_their_owners_alone() {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("a/b");
        private_folder(&home).expect("a new folder");
        assert_eq!(mode(&home), 0o700);
        let me = make(&home).expect("a new key");
        let file = home.join(FILE);
        assert_eq!(mode(&file), 0o600);
        assert_eq!(load(&home).expect("the same key").id, me.id);
        assert_eq!(
            make(&home).expect_err("one is there").class,
            "FileExistsError"
        );

        for open in [0o640, 0o604, 0o620] {
            fs::set_permissions(&file, fs::Permissions::from_mode(open)).expect("other rights");
            assert_eq!(
                load(&home).expect_err("others can read it").class,
                "PermissionError"
            );
        }
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("other rights");
        fs::rename(&file, home.join("moved")).expect("another name");
        symlink(home.join("moved"), &file).expect("a link");
        load(&home).expect_err("a link");

        fs::set_permissions(&home, fs::Permissions::from_mode(0o750)).expect("other rights");
        let error = private_folder(&home).expect_err("others can look in");
        assert_eq!(error.class, "PermissionError");
    }

    #[test]
    fn a_damaged_file_is_refused_without_showing_what_it_holds() {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("home");
        private_folder(&home).expect("a private folder");
        let me = make(&home).expect("a new key");
        let (path, good) = (home.join(FILE), file_of(&me));
        let secret = hex::encode(me.secret);
        let mut other = good.clone();
        let at = good.len() - 5;
        other[at] = if other[at] == b'0' { b'1' } else { b'0' };
        for damaged in [&good[..60], &other, b"", &[b'x'; 5_000]] {
            fs::write(&path, damaged).expect("a damaged file");
            let error = load(&home).expect_err("a damaged file");
            assert!(error.message.ends_with("is damaged"), "{error}");
            assert!(!error.message.contains(&secret[..8]));
        }
    }

    #[test]
    fn words_bring_a_person_back_and_keep_the_key_that_was_there() {
        let folder = tempfile::tempdir().expect("a folder");
        let home = folder.path().join("home");
        private_folder(&home).expect("a folder");
        let old = make(&home).expect("a new key");
        let me = Me::of([9; words::SIZE]);
        restore(&home, "nonsense").expect_err("not twelve words");
        assert_eq!(load(&home).expect("nothing changed").id, old.id);

        let back = restore(&home, &me.words().join(" ")).expect("known words");
        assert_eq!((back.id, load(&home).expect("a key").id), (me.id, me.id));
        let kept = home.join(format!("me-{}.json", old.id));
        assert_eq!(mode(&kept), 0o600);
        assert_eq!(fs::read(&kept).expect("the old key"), file_of(&old));
        restore(&home, &me.words().join(" ")).expect("nothing to do");
        assert_eq!(fs::read_dir(&home).expect("a folder").count(), 2);
        let new = start_over(&home).expect("another key");
        assert_eq!(load(&home).expect("a key").id, new.id);
        assert_eq!(fs::read_dir(&home).expect("a folder").count(), 3);
    }

    fn profile(name: &str, same: &[Key]) -> Profile {
        Profile {
            name: name.to_owned(),
            same: same.to_vec(),
        }
    }

    #[test]
    fn names_show_everything_they_hold() {
        for name in [
            "Quiet Heron",
            "Zoë",
            "नमस्ते",
            "O'Neil \\o/ \"x\"",
            "李",
            &"x".repeat(40),
        ] {
            profile(name, &[]).json().expect(name);
        }
        for name in [
            "",
            " x",
            "x ",
            "a\nb",
            "a\tb",
            "a\u{202E}b",
            "a\u{200B}b",
            "\u{301}x",
            "a\u{A0}b",
            "a\u{3164}b",
            "a\u{E0041}b",
            &"x".repeat(41),
        ] {
            profile(name, &[])
                .json()
                .expect_err("something cannot be seen");
        }
        let many: Vec<Key> = (0..8).map(|i| Key([i; 32])).collect();
        profile("x", &many).json().expect_err("too many computers");
        let twice = profile("x", &[many[1], many[0], many[1]]);
        let read = Profile::read(&twice.json().expect("put in order")).expect("a profile");
        assert_eq!(read.same, many[..2]);
    }

    #[test]
    fn a_link_between_computers_needs_both_sides() {
        let [a, b, c, d] = [1, 2, 3, 4].map(|i| Key([i; 32]));
        let says = BTreeMap::from([
            (a, profile("a", &[b])),
            (b, profile("a", &[a, c])),
            (c, profile("a", &[b])),
            (d, profile("d", &[a, b])),
        ]);
        let found = people(&says);
        assert_eq!(found, BTreeMap::from([(a, a), (b, a), (c, a), (d, d)]));
    }
}
