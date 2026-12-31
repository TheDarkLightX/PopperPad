//! Keeping a file for somebody, and asking for random leaves of it.
//!
//! The owner remembers one short root. In every window the owner may ask for 20 leaves nobody could have guessed, and
//! the keeper answers with their bytes and the hashes that tie them to the root.
//!
//! What a good answer shows: when it was written, somebody the keeper can reach had exactly those leaves of exactly
//! this file. If a hundredth of a file is gone, 30 daily questions miss it about once in 400 times ([`once_in`]).
//!
//! What it does not show: that the leaves nobody asked for are intact, that the bytes sit on the keeper's own disk,
//! that two keepers hold two copies (lock each copy under its own key for that), or that the keeper will hand the file
//! back. Dates are the writer's own word, so a feed that was silent can still add a line with an old date. Keep windows
//! short and prices small with people you do not know.
//!
//! How a file travels: the owner cuts it into pieces of one mebibyte ([`pieces`]), serves them like any other bytes,
//! and names them in `blobs` of the order, where every computer looks for bytes that a line needs. The keeper fetches
//! each piece, which its name checks, builds the tree with [`Builder`] and compares the root. Only then does it answer
//! the first question, and from there on the owner can delete its own copy. The owner gets the file back by the same
//! names. Anybody who reads the order can ask for the pieces too, so a private file has to be locked before it is cut.
//! One order names at most [`MAX_PIECES`] pieces. A larger file is kept under several orders, each with its own root.

use crate::entry::hash;
use crate::name::{bytes32, Ref};
use crate::page::MAX_PAGE;
use crate::seed::{numbers, Bytes};
use crate::value::{bad, reference, uint, Fields};
use popperpad_core::{object, BigInt, Json, Result};
use sha2::{Digest, Sha256};

/// One disk block: no smaller read is cheaper.
pub const LEAF: usize = 4_096;
/// Leaves in one question. An answer stays under 92 kB, and a daily question finds 1% damage within a month.
pub const COUNT: usize = 20;
/// The largest thing one line can name.
pub const PIECE: usize = MAX_PAGE;
/// Their names fill less than half of a line, which leaves room for the rest of the order.
pub const MAX_PIECES: usize = 64;
pub const MAX_SIZE: u64 = (PIECE * MAX_PIECES) as u64;
/// Ten years of days.
pub const MAX_TIMES: u64 = 3_660;
/// The pace to suggest: a home computer is awake at some time in most days.
pub const DAY: u64 = 86_400;
/// A longer window would hide a loss for longer than most people wait for a file.
const MAX_EVERY: u64 = 366 * DAY;

/// The settings of an order whose family is `keep`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keep {
    /// Written as plain digits, so it cannot be mistaken for the name of some bytes.
    pub root: Bytes,
    pub size: u64,
    /// Seconds in one window, and also how long the keeper has to answer.
    pub every: u64,
    pub times: u64,
    /// The names of the pieces, in order.
    pub blobs: Vec<Ref>,
}

impl Keep {
    pub fn read(params: &Json) -> Result<Self> {
        let names = ["root", "size", "leaf", "every", "times", "blobs"];
        let raw = Fields::of(params, &names, "request to keep a file")?;
        if raw.uint("leaf")? != LEAF as u64 {
            return bad("unknown leaf size");
        }
        let size = raw.between("size", 1, MAX_SIZE)?;
        let blobs = raw.list("blobs")?;
        if blobs.len() as u64 != size.div_ceil(PIECE as u64) {
            return bad("a file has one name for each of its pieces");
        }
        Ok(Self {
            root: bytes32(raw.at("root").as_str().unwrap_or_default())?,
            size,
            every: raw.between("every", 1, MAX_EVERY)?,
            times: raw.between("times", 1, MAX_TIMES)?,
            blobs: blobs.iter().map(reference).collect::<Result<_>>()?,
        })
    }

    #[must_use]
    pub fn json(&self) -> Json {
        object! {
            "root" => hex::encode(self.root), "size" => self.size, "leaf" => LEAF, "every" => self.every,
            "times" => self.times, "blobs" => self.blobs.clone(),
        }
    }

    // The keeper shows the file for the first time before the order's `due`. Windows are counted from `due`. A window
    // is paid when the keeper answered its question in time, or when the owner let the whole window pass without asking.

    /// First second of a window, and the first one after it.
    pub fn span(&self, due: u64, window: u64) -> Result<(u64, u64)> {
        if window >= self.times {
            return bad("no such window");
        }
        Ok((due + window * self.every, due + (window + 1) * self.every))
    }

    #[must_use]
    pub fn window_at(&self, due: u64, at: u64) -> Option<u64> {
        let n = at.checked_sub(due)? / self.every;
        (n < self.times).then_some(n)
    }

    /// How many windows are over at this moment.
    #[must_use]
    pub fn ended(&self, due: u64, at: u64) -> u64 {
        (at.saturating_sub(due) / self.every).min(self.times)
    }

    /// One whole window from the question, so a keeper who is awake once in every window is never late.
    #[must_use]
    pub fn answer_before(&self, asked: u64) -> u64 {
        asked + self.every
    }
}

/// The pieces of a file and their names, for its owner to serve.
pub fn pieces(data: &[u8]) -> impl Iterator<Item = (Ref, &[u8])> {
    data.chunks(PIECE).map(|piece| (Ref::of(piece), piece))
}

/// How many leaves a file of this size has.
#[must_use]
pub fn leaf_count(size: u64) -> u64 {
    size.div_ceil(LEAF as u64)
}

/// Every leaf is full except perhaps the last.
#[must_use]
pub fn leaf_size(size: u64, i: u64) -> usize {
    size.saturating_sub(i * LEAF as u64).min(LEAF as u64) as usize
}

// --- the tree ------------------------------------------------------------------------------------------------------

fn digest(parts: [&[u8]; 3]) -> Bytes {
    Sha256::digest(parts.concat()).into()
}

fn leaf_hash(data: &[u8]) -> Bytes {
    digest([b"popperpad/commons/shelf/leaf/1\n", data, b""])
}

fn join(left: &Bytes, right: &Bytes) -> Bytes {
    digest([b"popperpad/commons/shelf/inner/1\n", left, right])
}

/// The length goes into the root, so a shorter file, a padded one or an inner part of the tree never has the same root.
fn crown(size: u64, top: &Bytes) -> Bytes {
    digest([
        b"popperpad/commons/shelf/root/1\n",
        &size.to_be_bytes(),
        top,
    ])
}

/// All hashes of one file. The keeper stores this beside the file or builds it again: 64 bytes for each leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    size: u64,
    /// Lowest level first. The last one holds a single hash.
    levels: Vec<Vec<Bytes>>,
}

/// Builds a tree while the pieces come in, so a file is never in memory as a whole.
#[derive(Debug, Clone)]
pub struct Builder {
    size: u64,
    seen: u64,
    leaves: Vec<Bytes>,
}

impl Builder {
    pub fn new(size: u64) -> Result<Self> {
        if !(1..=MAX_SIZE).contains(&size) {
            return bad("this file is empty or too large for one order");
        }
        Ok(Self {
            size,
            seen: 0,
            leaves: Vec::with_capacity(leaf_count(size) as usize),
        })
    }

    /// The next bytes of the file: whole leaves, except at its end.
    pub fn add(&mut self, data: &[u8]) -> Result<()> {
        let seen = self.seen + data.len() as u64;
        let whole = data.len() % LEAF == 0 || seen == self.size;
        if data.is_empty() || seen > self.size || !whole {
            return bad("these bytes do not fit the size of the file");
        }
        self.leaves.extend(data.chunks(LEAF).map(leaf_hash));
        self.seen = seen;
        Ok(())
    }

    pub fn done(self) -> Result<Tree> {
        if self.seen != self.size {
            return bad("a part of the file is missing");
        }
        let mut levels = vec![self.leaves];
        while let Some(below) = levels.last().filter(|level| level.len() > 1) {
            // A hash without a neighbour moves up unchanged.
            let above = below.chunks(2).map(|pair| match pair {
                [left, right] => join(left, right),
                _ => pair[0],
            });
            levels.push(above.collect());
        }
        Ok(Tree {
            size: self.size,
            levels,
        })
    }
}

impl Tree {
    /// The tree of a file that is in memory anyway.
    pub fn of(data: &[u8]) -> Result<Self> {
        let mut out = Builder::new(data.len() as u64)?;
        out.add(data)?;
        out.done()
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    #[must_use]
    pub fn root(&self) -> Bytes {
        crown(self.size, &self.levels[self.levels.len() - 1][0])
    }

    /// The fewest hashes that tie these leaves to the root.
    fn path(&self, picks: &[u64]) -> Vec<Bytes> {
        let mut out = Vec::new();
        climb(leaf_count(self.size), picks, |level, i| {
            out.push(self.levels[level][i as usize]);
        });
        out
    }
}

/// Walk from some leaves to the top, bottom up and left to right, and name each neighbour that has to be supplied.
fn climb(leaves: u64, picks: &[u64], mut supply: impl FnMut(usize, u64)) {
    let (mut known, mut wide, mut level) = (picks.to_vec(), leaves, 0);
    while wide > 1 {
        for (at, i) in known.iter().enumerate() {
            let beside = i ^ 1;
            let before = at > 0 && known[at - 1] == beside;
            let after = known.get(at + 1) == Some(&beside);
            if beside < wide && !before && !after {
                supply(level, beside);
            }
        }
        known.iter_mut().for_each(|i| *i /= 2);
        known.dedup();
        (wide, level) = (wide.div_ceil(2), level + 1);
    }
}

/// The root these leaves lead to. `path` has exactly the hashes that [`climb`] names.
fn root_of(size: u64, mut known: Vec<(u64, Bytes)>, path: &[Bytes]) -> Bytes {
    let (mut wide, mut spare) = (leaf_count(size), path.iter());
    let mut next = || spare.next().expect("as many hashes as the walk names");
    while wide > 1 {
        let mut above: Vec<(u64, Bytes)> = Vec::with_capacity(known.len());
        let mut rest = known.into_iter().peekable();
        while let Some((i, value)) = rest.next() {
            let whole = if i ^ 1 >= wide {
                value
            } else if i % 2 == 1 {
                join(next(), &value)
            } else if let Some((_, right)) = rest.next_if(|(beside, _)| *beside == i + 1) {
                join(&value, &right)
            } else {
                join(&value, next())
            };
            above.push((i / 2, whole));
        }
        (known, wide) = (above, wide.div_ceil(2));
    }
    crown(size, &known[0].1)
}

// --- questions and answers -----------------------------------------------------------------------------------------

/// The leaves to show, in rising order. A file of [`COUNT`] leaves or fewer is shown whole.
#[must_use]
pub fn pick(question: &Bytes, root: &Bytes, window: u64, leaves: u64) -> Vec<u64> {
    let luck = hash(
        "popperpad/commons/shelf/pick/1",
        &object! {"question" => hex::encode(question), "root" => hex::encode(root), "window" => window},
    );
    let mut picks = numbers(&luck.0, leaves, COUNT);
    picks.sort_unstable();
    picks
}

/// The first question is the order's own name, so the keeper can show the file without waiting for the owner.
#[must_use]
pub fn opening(order: &Ref) -> Bytes {
    order.0
}

/// What the keeper publishes: the bytes of the leaves, then the hashes, and nothing else. How long both parts are
/// follows from the question, so there is one way to write an answer and nothing to parse.
///
/// `leaf` reads leaf `i`, which is [`leaf_size`] bytes at `i * LEAF`.
pub fn answer<E>(
    tree: &Tree,
    question: &Bytes,
    window: u64,
    mut leaf: impl FnMut(u64) -> Result<Vec<u8>, E>,
) -> Result<Vec<u8>, E> {
    let picks = pick(question, &tree.root(), window, leaf_count(tree.size));
    let mut out = Vec::with_capacity(COUNT * LEAF);
    for i in &picks {
        out.extend(leaf(*i)?);
    }
    out.extend(tree.path(&picks).concat());
    Ok(out)
}

/// The number of leaves this answer proves. An error for anything but the one exact answer.
pub fn verify(kept: &Keep, question: &Bytes, window: u64, raw: &[u8]) -> Result<u64> {
    let leaves = leaf_count(kept.size);
    let picks = pick(question, &kept.root, window, leaves);
    let shown: usize = picks.iter().map(|i| leaf_size(kept.size, *i)).sum();
    let mut hashes = 0;
    climb(leaves, &picks, |_, _| hashes += 1);
    if raw.len() != shown + hashes * 32 {
        return bad("an answer has exactly the leaves that were asked for and their hashes");
    }
    let (data, path) = raw.split_at(shown);
    let path: Vec<Bytes> = path
        .chunks(32)
        .map(|part| part.try_into().expect("32 bytes"))
        .collect();
    // Only the last leaf of a file can be short, and it is also the last one shown.
    let shown = data.chunks(LEAF).map(leaf_hash);
    let known = picks.iter().copied().zip(shown).collect();
    if root_of(kept.size, known, &path) != kept.root {
        return bad("these are not leaves of that file");
    }
    Ok(picks.len() as u64)
}

// --- how much a question finds -------------------------------------------------------------------------------------

/// How often fresh questions all hit intact leaves by bad luck: once in this many times, rounded down. `None` if that
/// cannot happen.
pub fn once_in(leaves: u64, damaged: u64, questions: u64) -> Result<Option<u64>> {
    uint(&leaves.into(), leaf_count(MAX_SIZE))?;
    uint(&questions.into(), MAX_TIMES)?;
    if leaves == 0 || damaged > leaves {
        return bad("no such file");
    }
    if questions == 0 {
        return Ok(Some(1));
    }
    let count = leaves.min(COUNT as u64);
    if leaves - damaged < count {
        return Ok(None);
    }
    // Drawing without putting back: the chance of one question is a product of `count` fractions.
    let product = |of: u64| (0..count).fold(BigInt::from(1), |all, i| all * (of - i));
    let times = u32::try_from(questions).expect("at most ten years of days");
    let odds = product(leaves).pow(times) / product(leaves - damaged).pow(times);
    Ok(Some(u64::try_from(odds).unwrap_or(u64::MAX)))
}
