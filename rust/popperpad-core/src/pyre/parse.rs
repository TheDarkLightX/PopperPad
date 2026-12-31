//! A pattern's text as a tree.

use super::characters::{is_identifier, is_letter, Category, Item};
use super::Refused;
use crate::pyrepr::repr_str;
use num_bigint::BigInt;
use std::collections::BTreeMap;

type Parsed<T> = Result<T, Refused>;

/// Python allows about as many before its own stack is full.
pub const MAX_NESTED_GROUPS: usize = 490;
/// Python's `MAXREPEAT`: the largest count that a repetition cannot have, and the one of `*` and `+`.
pub const NO_LIMIT: u32 = u32::MAX;
/// Python counts the width of a match only up to here.
const MAX_WIDTH: u128 = 1 << 64;
/// Python reads no longer number.
const MAX_DIGITS: usize = 4_300;

/// The flags that a pattern can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags(u8);

impl Flags {
    pub const IGNORE_CASE: Self = Self(1);
    pub const MULTILINE: Self = Self(2);
    pub const DOT_ALL: Self = Self(4);
    pub const VERBOSE: Self = Self(8);
    pub const ASCII: Self = Self(16);
    pub const UNICODE: Self = Self(32);
    /// Those of which only one can hold.
    const KINDS: Self = Self(16 | 32);

    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The flags inside a group that changes some.
    #[must_use]
    pub const fn changed(self, group: &Group) -> Self {
        let outer = if group.set.has(Self::KINDS) {
            self.without(Self::KINDS)
        } else {
            self
        };
        outer.with(group.set).without(group.cleared)
    }

    fn of(letter: char) -> Option<Self> {
        Some(match letter {
            'i' => Self::IGNORE_CASE,
            'm' => Self::MULTILINE,
            's' => Self::DOT_ALL,
            'x' => Self::VERBOSE,
            'a' => Self::ASCII,
            'u' => Self::UNICODE,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
    WordEdge,
    NoWordEdge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Greedy,
    Lazy,
    Possessive,
}

#[derive(Debug)]
pub struct Group {
    /// None if nothing refers to it.
    pub number: Option<usize>,
    pub set: Flags,
    pub cleared: Flags,
    pub body: Sequence,
}

impl Group {
    fn only_groups(&self) -> bool {
        self.number.is_none() && self.set.0 == 0 && self.cleared.0 == 0
    }
}

#[derive(Debug)]
pub enum Node {
    /// Any character, apart from the line feed unless the flags say so.
    Any,
    Set {
        items: Vec<Item>,
        negate: bool,
    },
    At(Place),
    Branch(Vec<Sequence>),
    Group(Group),
    Atomic(Sequence),
    Repeat {
        kind: Kind,
        min: u32,
        max: u32,
        body: Sequence,
    },
    Look {
        /// How far back it starts.
        behind: bool,
        negate: bool,
        body: Sequence,
    },
    /// What a group matched, and how wide the group is.
    Same(usize, Width),
    /// One of two ways, by whether a group matched.
    IfMatched {
        group: usize,
        yes: Sequence,
        no: Option<Sequence>,
    },
}

/// The fewest and the most characters of a match.
pub type Width = (u128, u128);

/// Nodes that match one after the other.
#[derive(Debug, Default)]
pub struct Sequence {
    pub nodes: Vec<Node>,
    width: Width,
}

impl Sequence {
    fn push(&mut self, node: Node) {
        let (least, most) = node.width();
        self.width = (self.width.0 + least, self.width.1 + most);
        self.nodes.push(node);
    }

    fn pop(&mut self) -> Option<Node> {
        let node = self.nodes.pop()?;
        let (least, most) = node.width();
        self.width = (self.width.0 - least, self.width.1 - most);
        Some(node)
    }

    #[must_use]
    pub fn width(&self) -> Width {
        (self.width.0.min(MAX_WIDTH), self.width.1.min(MAX_WIDTH))
    }
}

impl Node {
    fn width(&self) -> Width {
        let either = |ways: &mut dyn Iterator<Item = Width>| {
            let wider = |all: Width, one: Width| (all.0.min(one.0), all.1.max(one.1));
            ways.reduce(wider).unwrap_or((0, 0))
        };
        match self {
            Self::Any | Self::Set { .. } => (1, 1),
            Self::At(_) | Self::Look { .. } => (0, 0),
            Self::Branch(ways) => either(&mut ways.iter().map(Sequence::width)),
            Self::Group(Group { body, .. }) | Self::Atomic(body) => body.width(),
            Self::Repeat { min, max, body, .. } => {
                let (least, most) = body.width();
                let most = match *max {
                    NO_LIMIT if most > 0 => MAX_WIDTH,
                    max => most * u128::from(max),
                };
                (least * u128::from(*min), most)
            }
            Self::Same(_, width) => *width,
            Self::IfMatched { yes, no, .. } => {
                let no = no.as_ref().map_or((0, 0), Sequence::width);
                either(&mut [yes.width(), no].into_iter())
            }
        }
    }
}

/// The tree of a pattern, and the flags that hold for all of it.
pub fn parse(pattern: &str) -> Parsed<(Sequence, Flags)> {
    let mut parser = Parser {
        pattern: pattern.chars().collect(),
        end: 0,
        next: None,
        widths: vec![None],
        names: BTreeMap::new(),
        flags: Flags::default(),
        behind: None,
        asked: Vec::new(),
    };
    parser.advance()?;
    let sequence = parser.alternatives(false, 0)?;
    if !parser.flags.has(Flags::ASCII) {
        parser.flags = parser.flags.with(Flags::UNICODE);
    } else if parser.flags.has(Flags::UNICODE) {
        let text = "ASCII and UNICODE flags are incompatible";
        return Err(Refused::Raised(text.to_owned()));
    }
    if parser.next.is_some() {
        return Err(parser.error("unbalanced parenthesis", 0));
    }
    let groups = parser.widths.len();
    match parser.asked.iter().find(|(group, _)| *group >= groups) {
        Some((group, place)) => {
            let problem = format!("invalid group reference {group}");
            Err(parser.error_at(&problem, *place))
        }
        None => Ok((sequence, parser.flags)),
    }
}

struct Parser {
    pattern: Vec<char>,
    /// Where the next part ends.
    end: usize,
    /// The next part: a character, or a backslash and the character after it.
    next: Option<String>,
    /// The width of each group once it is closed. The first one stands for the whole pattern.
    widths: Vec<Option<Width>>,
    names: BTreeMap<String, usize>,
    flags: Flags,
    /// Inside of a look behind, how many groups there were before it.
    behind: Option<usize>,
    /// The groups by which a condition decides, and where it names them.
    asked: Vec<(usize, usize)>,
}

fn length(text: &str) -> usize {
    text.chars().count()
}

fn is_octal(one: char) -> bool {
    one.is_digit(8)
}

/// The value of digits that the caller has checked.
fn number(digits: &str, base: u32) -> u32 {
    u32::from_str_radix(digits, base).expect("a few digits")
}

fn one(code: u32) -> Item {
    Item::Range(code, code)
}

/// `\d` and the like.
fn category(escape: &str) -> Option<Item> {
    let (kind, negate) = match escape {
        r"\d" => (Category::Digit, false),
        r"\D" => (Category::Digit, true),
        r"\s" => (Category::Space, false),
        r"\S" => (Category::Space, true),
        r"\w" => (Category::Word, false),
        r"\W" => (Category::Word, true),
        _ => return None,
    };
    Some(Item::Category { kind, negate })
}

/// `\n` and the like.
fn control(escape: &str) -> Option<u32> {
    Some(match escape {
        r"\a" => 7,
        r"\b" => 8,
        r"\f" => 12,
        r"\n" => 10,
        r"\r" => 13,
        r"\t" => 9,
        r"\v" => 11,
        _ => return None,
    })
}

fn place(escape: &str) -> Option<Place> {
    Some(match escape {
        r"\A" => Place::TextStart,
        r"\Z" => Place::TextEnd,
        r"\b" => Place::WordEdge,
        r"\B" => Place::NoWordEdge,
        _ => return None,
    })
}

fn is_one_letter(part: &str) -> bool {
    let mut letters = part.chars();
    letters.next().is_some_and(is_letter) && letters.next().is_none()
}

impl Parser {
    // --- parts ---

    /// Find the part after the current one.
    fn advance(&mut self) -> Parsed<()> {
        let Some(&first) = self.pattern.get(self.end) else {
            self.next = None;
            return Ok(());
        };
        self.end += 1;
        let mut part = String::from(first);
        if first == '\\' {
            let Some(&second) = self.pattern.get(self.end) else {
                let place = self.pattern.len() - 1;
                return Err(self.error_at("bad escape (end of pattern)", place));
            };
            self.end += 1;
            part.push(second);
        }
        self.next = Some(part);
        Ok(())
    }

    fn get(&mut self) -> Parsed<Option<String>> {
        let this = self.next.take();
        self.advance()?;
        Ok(this)
    }

    fn is_next(&self, part: &str) -> bool {
        self.next.as_deref() == Some(part)
    }

    fn accept(&mut self, part: &str) -> Parsed<bool> {
        let is_next = self.is_next(part);
        if is_next {
            self.advance()?;
        }
        Ok(is_next)
    }

    /// The next character, if it is of some kind.
    fn next_if(&self, is_wanted: fn(char) -> bool) -> Option<char> {
        let mut next = self.next.as_deref()?.chars();
        next.next().filter(|one| is_wanted(*one))
    }

    /// Add the next characters of some kind, at most so many.
    fn take_while(
        &mut self,
        most: usize,
        wanted: fn(char) -> bool,
        into: &mut String,
    ) -> Parsed<()> {
        for _ in 0..most {
            let Some(one) = self.next_if(wanted) else {
                break;
            };
            into.push(one);
            self.advance()?;
        }
        Ok(())
    }

    fn take_until(&mut self, end: &str, what: &str) -> Parsed<String> {
        let mut taken = String::new();
        loop {
            match self.get()? {
                None if taken.is_empty() => return Err(self.error(&format!("missing {what}"), 0)),
                None => {
                    let problem = format!("missing {end}, unterminated name");
                    return Err(self.error(&problem, length(&taken)));
                }
                Some(part) if part == end => break,
                Some(part) => taken.push_str(&part),
            }
        }
        if taken.is_empty() {
            return Err(self.error(&format!("missing {what}"), 1));
        }
        Ok(taken)
    }

    /// Where the next part starts.
    fn place(&self) -> usize {
        self.end - self.next.as_deref().map_or(0, length)
    }

    fn return_to(&mut self, place: usize) -> Parsed<()> {
        self.end = place;
        self.advance()
    }

    /// An error so many characters before the next part.
    fn error(&self, problem: &str, back: usize) -> Refused {
        self.error_at(problem, self.place() - back)
    }

    fn error_at(&self, problem: &str, place: usize) -> Refused {
        let mut text = format!("{problem} at position {place}");
        if self.pattern.contains(&'\n') {
            let before = &self.pattern[..place];
            let line = 1 + before.iter().filter(|one| **one == '\n').count();
            let start = before.iter().rposition(|one| *one == '\n');
            let column = place - start.map_or(0, |start| start + 1) + 1;
            text += &format!(" (line {line}, column {column})");
        }
        Refused::Invalid(text)
    }

    // --- groups ---

    fn require_name(&self, name: &str) -> Parsed<()> {
        if is_identifier(name) {
            return Ok(());
        }
        let problem = format!("bad character in group name {}", repr_str(name));
        Err(self.error(&problem, length(name) + 1))
    }

    fn named_group(&self, name: &str) -> Parsed<usize> {
        self.require_name(name)?;
        self.names.get(name).copied().ok_or_else(|| {
            let problem = format!("unknown group name {}", repr_str(name));
            self.error(&problem, length(name) + 1)
        })
    }

    /// A reference to a group that is there, `back` characters before the next part.
    fn reference(&self, group: usize, back: usize) -> Parsed<Node> {
        let open = || self.error("cannot refer to an open group", back);
        let width = self.widths[group].ok_or_else(open)?;
        self.check_behind(group)?;
        Ok(Node::Same(group, width))
    }

    /// Inside of a look behind, only groups before it can be named.
    fn check_behind(&self, group: usize) -> Parsed<()> {
        let Some(before) = self.behind else {
            return Ok(());
        };
        if !self.widths.get(group).is_some_and(Option::is_some) {
            return Err(self.error("cannot refer to an open group", 0));
        }
        if group >= before {
            let problem = "cannot refer to group defined in the same lookbehind subpattern";
            return Err(self.error(problem, 0));
        }
        Ok(())
    }

    fn open_group(&mut self, name: Option<&str>) -> Parsed<usize> {
        let group = self.widths.len();
        self.widths.push(None);
        if let Some(name) = name {
            if let Some(known) = self.names.get(name) {
                let shown = repr_str(name);
                let problem = format!(
                    "redefinition of group name {shown} as group {group}; was group {known}"
                );
                return Err(self.error(&problem, length(name) + 1));
            }
            self.names.insert(name.to_owned(), group);
        }
        Ok(group)
    }

    // --- sequences ---

    /// Ways with `|` between them. `depth` is how many groups are open.
    fn alternatives(&mut self, mut verbose: bool, depth: usize) -> Parsed<Sequence> {
        let mut ways = Vec::new();
        loop {
            ways.push(self.sequence(verbose, depth, depth == 0 && ways.is_empty())?);
            if !self.accept("|")? {
                break;
            }
            if depth == 0 {
                verbose = self.flags.has(Flags::VERBOSE);
            }
        }
        if ways.len() == 1 {
            return Ok(ways.remove(0));
        }
        let mut sequence = Sequence::default();
        sequence.push(Node::Branch(ways));
        Ok(sequence)
    }

    /// `is_first` if flags for the whole pattern can still come.
    fn sequence(&mut self, mut verbose: bool, depth: usize, is_first: bool) -> Parsed<Sequence> {
        let mut sequence = Sequence::default();
        while !self.is_next("|") && !self.is_next(")") {
            let Some(this) = self.get()? else {
                break;
            };
            if verbose && matches!(&*this, " " | "\t" | "\n" | "\r" | "\x0b" | "\x0c") {
                continue;
            }
            if verbose && this == "#" {
                while self.get()?.is_some_and(|part| part != "\n") {}
                continue;
            }
            match &*this {
                escape if escape.starts_with('\\') => sequence.push(self.escape(&this)?),
                "[" => sequence.push(self.set()?),
                "*" | "+" | "?" | "{" => self.repeat(&this, &mut sequence)?,
                "." => sequence.push(Node::Any),
                "(" => match self.group(verbose, depth, is_first && sequence.nodes.is_empty())? {
                    Some(node) => sequence.push(node),
                    None if depth == 0 => {
                        verbose = verbose || self.flags.has(Flags::VERBOSE);
                    }
                    None => {}
                },
                "^" => sequence.push(Node::At(Place::LineStart)),
                "$" => sequence.push(Node::At(Place::LineEnd)),
                other => sequence.push(literal(other.chars().next().expect("a character"))),
            }
        }
        Ok(sequence)
    }

    /// A character by its number, with `digits` digits, or an octal one.
    fn numbered(&mut self, escape: &str) -> Parsed<Option<u32>> {
        let mut escape = escape.to_owned();
        let digits = match escape.as_bytes()[1] {
            b'x' => 2,
            b'u' => 4,
            b'U' => 8,
            _ => return Ok(None),
        };
        self.take_while(digits, |one| one.is_ascii_hexdigit(), &mut escape)?;
        let back = length(&escape);
        if back != digits + 2 {
            return Err(self.error(&format!("incomplete escape {escape}"), back));
        }
        let code = number(&escape[2..], 16);
        if code > 0x10_ffff {
            return Err(self.error(&format!("bad escape {escape}"), back));
        }
        Ok(Some(code))
    }

    /// Characters by their names need a table of all names, which this program does not have. No name is known.
    fn named(&mut self) -> Refused {
        let name = self.accept("{").and_then(|has_name| {
            if !has_name {
                return Err(self.error("missing {", 0));
            }
            self.take_until("}", "character name")
        });
        match name {
            Ok(name) => {
                let problem = format!("undefined character name {}", repr_str(&name));
                self.error(&problem, length(&name) + r"\N{}".len())
            }
            Err(refused) => refused,
        }
    }

    fn octal(&self, escape: &str) -> Parsed<u32> {
        let code = number(&escape[1..], 8);
        if code > 0o377 {
            let problem = format!("octal escape value {escape} outside of range 0-0o377");
            return Err(self.error(&problem, length(escape)));
        }
        Ok(code)
    }

    /// What a backslash means outside of a set.
    fn escape(&mut self, escape: &str) -> Parsed<Node> {
        if let Some(place) = place(escape) {
            return Ok(Node::At(place));
        }
        if let Some(category) = category(escape) {
            return Ok(set_of(category));
        }
        if let Some(code) = control(escape) {
            return Ok(set_of(one(code)));
        }
        if let Some(code) = self.numbered(escape)? {
            return Ok(set_of(one(code)));
        }
        let mut escape = escape.to_owned();
        match escape.chars().nth(1).expect("a character after it") {
            'N' => Err(self.named()),
            '0' => {
                self.take_while(2, is_octal, &mut escape)?;
                Ok(set_of(one(number(&escape[1..], 8))))
            }
            '1'..='9' => {
                self.take_while(1, |one| one.is_ascii_digit(), &mut escape)?;
                let is_octal_so_far = escape.len() == 3 && escape[1..].chars().all(is_octal);
                if is_octal_so_far && self.next_if(is_octal).is_some() {
                    self.take_while(1, is_octal, &mut escape)?;
                    return Ok(set_of(one(self.octal(&escape)?)));
                }
                let group = number(&escape[1..], 10);
                let known = usize::try_from(group).ok();
                match known.filter(|group| *group < self.widths.len()) {
                    Some(group) => self.reference(group, escape.len()),
                    None => {
                        let problem = format!("invalid group reference {group}");
                        Err(self.error(&problem, escape.len() - 1))
                    }
                }
            }
            letter if letter.is_ascii_alphabetic() => {
                Err(self.error(&format!("bad escape {escape}"), escape.len()))
            }
            other => Ok(literal(other)),
        }
    }

    // --- sets ---

    fn set(&mut self) -> Parsed<Node> {
        let start = self.place() - 1;
        let unended = |parser: &Self| parser.error_at("unterminated character set", start);
        let negate = self.accept("^")?;
        let mut items = Vec::new();
        loop {
            let this = self.get()?.ok_or_else(|| unended(self))?;
            if this == "]" && !items.is_empty() {
                break;
            }
            let first = self.set_item(&this)?;
            if !self.accept("-")? {
                items.push(first);
                continue;
            }
            let that = self.get()?.ok_or_else(|| unended(self))?;
            if that == "]" {
                items.extend([first, one('-'.into())]);
                break;
            }
            let last = self.set_item(&that)?;
            match (first, last) {
                (Item::Range(first, _), Item::Range(last, _)) if first <= last => {
                    items.push(Item::Range(first, last));
                }
                _ => {
                    let problem = format!("bad character range {this}-{that}");
                    let back = length(&this) + 1 + length(&that);
                    return Err(self.error(&problem, back));
                }
            }
        }
        Ok(Node::Set { items, negate })
    }

    /// One character of a set, or a category.
    fn set_item(&mut self, this: &str) -> Parsed<Item> {
        let Some(after) = this.strip_prefix('\\') else {
            return Ok(one(this.chars().next().expect("a character").into()));
        };
        if let Some(code) = control(this) {
            return Ok(one(code));
        }
        if let Some(category) = category(this) {
            return Ok(category);
        }
        if let Some(code) = self.numbered(this)? {
            return Ok(one(code));
        }
        let mut escape = this.to_owned();
        match after.chars().next().expect("a character after it") {
            'N' => Err(self.named()),
            '0'..='7' => {
                self.take_while(2, is_octal, &mut escape)?;
                self.octal(&escape).map(one)
            }
            wrong if wrong.is_ascii_alphanumeric() => {
                Err(self.error(&format!("bad escape {escape}"), escape.len()))
            }
            other => Ok(one(other.into())),
        }
    }

    // --- repetitions ---

    fn repeat(&mut self, this: &str, sequence: &mut Sequence) -> Parsed<()> {
        let start = self.place();
        let (min, max) = match this {
            "?" => (0, 1),
            "*" => (0, NO_LIMIT),
            "+" => (1, NO_LIMIT),
            _ => match self.counts(start)? {
                Some(counts) => counts,
                None => {
                    sequence.push(literal('{'));
                    return Ok(());
                }
            },
        };
        let refused = |parser: &Self, problem| Err(parser.error_at(problem, start - 1));
        let body = match sequence.nodes.last() {
            None | Some(Node::At(_)) => return refused(self, "nothing to repeat"),
            Some(Node::Repeat { .. }) => return refused(self, "multiple repeat"),
            Some(_) => match sequence.pop().expect("the last node") {
                Node::Group(group) if group.only_groups() => group.body,
                node => {
                    let mut body = Sequence::default();
                    body.push(node);
                    body
                }
            },
        };
        let kind = if self.accept("?")? {
            Kind::Lazy
        } else if self.accept("+")? {
            Kind::Possessive
        } else {
            Kind::Greedy
        };
        sequence.push(Node::Repeat {
            kind,
            min,
            max,
            body,
        });
        Ok(())
    }

    /// What stands in braces that start before `start`. Nothing if they are only characters.
    fn counts(&mut self, start: usize) -> Parsed<Option<(u32, u32)>> {
        if self.is_next("}") {
            return Ok(None);
        }
        let is_digit = |one: char| one.is_ascii_digit();
        let (mut least, mut most) = (String::new(), String::new());
        self.take_while(usize::MAX, is_digit, &mut least)?;
        if self.accept(",")? {
            self.take_while(usize::MAX, is_digit, &mut most)?;
        } else {
            most.clone_from(&least);
        }
        if !self.accept("}")? {
            self.return_to(start)?;
            return Ok(None);
        }
        let min = count(&least)?.unwrap_or(0);
        let max = count(&most)?.unwrap_or(NO_LIMIT);
        if max < min {
            return Err(self.error_at("min repeat greater than max repeat", start));
        }
        Ok(Some((min, max)))
    }

    // --- parentheses ---

    /// What a parenthesis starts. Nothing for a comment, or for flags of the whole pattern.
    fn group(&mut self, verbose: bool, depth: usize, can_set: bool) -> Parsed<Option<Node>> {
        let start = self.place() - 1;
        let (mut name, mut is_counted) = (None, true);
        let (mut set, mut cleared) = (Flags::default(), Flags::default());
        let mut is_atomic = false;
        if self.accept("?")? {
            is_counted = false;
            let ended = |parser: &Self| parser.error("unexpected end of pattern", 0);
            let this = self.get()?.ok_or_else(|| ended(self))?;
            match &*this {
                "P" if self.accept("<")? => {
                    let given = self.take_until(">", "group name")?;
                    self.require_name(&given)?;
                    (name, is_counted) = (Some(given), true);
                }
                "P" if self.accept("=")? => {
                    let name = self.take_until(")", "group name")?;
                    let group = self.named_group(&name)?;
                    return self.reference(group, length(&name) + 1).map(Some);
                }
                "P" => {
                    let wrong = self.get()?.ok_or_else(|| ended(self))?;
                    let problem = format!("unknown extension ?P{wrong}");
                    return Err(self.error(&problem, length(&wrong) + 2));
                }
                ":" => {}
                "#" => {
                    while self
                        .get()?
                        .ok_or_else(|| self.error_at("missing ), unterminated comment", start))?
                        != ")"
                    {}
                    return Ok(None);
                }
                "=" | "!" => {
                    return self
                        .look(false, this == "!", verbose, depth, start)
                        .map(Some)
                }
                "<" => {
                    let this = self.get()?.ok_or_else(|| ended(self))?;
                    if this != "=" && this != "!" {
                        let problem = format!("unknown extension ?<{this}");
                        return Err(self.error(&problem, length(&this) + 2));
                    }
                    return self
                        .look(true, this == "!", verbose, depth, start)
                        .map(Some);
                }
                "(" => return self.condition(verbose, depth, start).map(Some),
                ">" => is_atomic = true,
                letter if letter == "-" || is_flag(letter) => match self.flags_of_group(letter)? {
                    Some(flags) => (set, cleared) = flags,
                    None if can_set => return Ok(None),
                    None => {
                        let problem = "global flags not at the start of the expression";
                        return Err(self.error_at(problem, start));
                    }
                },
                other => {
                    let problem = format!("unknown extension ?{other}");
                    return Err(self.error(&problem, length(other) + 1));
                }
            }
        }
        let number = is_counted.then(|| self.open_group(name.as_deref()));
        let number = number.transpose()?;
        let verbose = (verbose || set.has(Flags::VERBOSE)) && !cleared.has(Flags::VERBOSE);
        let body = self.alternatives(verbose, deeper(depth)?)?;
        self.close(start)?;
        if let Some(number) = number {
            self.widths[number] = Some(body.width());
        }
        if is_atomic {
            return Ok(Some(Node::Atomic(body)));
        }
        Ok(Some(Node::Group(Group {
            number,
            set,
            cleared,
            body,
        })))
    }

    fn close(&mut self, start: usize) -> Parsed<()> {
        if self.accept(")")? {
            return Ok(());
        }
        Err(self.error_at("missing ), unterminated subpattern", start))
    }

    fn look(
        &mut self,
        behind: bool,
        negate: bool,
        verbose: bool,
        depth: usize,
        start: usize,
    ) -> Parsed<Node> {
        let outer = self.behind;
        if behind && outer.is_none() {
            self.behind = Some(self.widths.len());
        }
        let body = self.alternatives(verbose, deeper(depth)?)?;
        self.behind = outer;
        self.close(start)?;
        Ok(Node::Look {
            behind,
            negate,
            body,
        })
    }

    /// `(?(group)yes|no)`
    fn condition(&mut self, verbose: bool, depth: usize, start: usize) -> Parsed<Node> {
        let name = self.take_until(")", "group name")?;
        let back = length(&name) + 1;
        let group = if name.bytes().all(|one| one.is_ascii_digit()) {
            let group = read_number(&name)?;
            if group == BigInt::ZERO {
                return Err(self.error("bad group number", back));
            }
            // Python's `MAXGROUPS`. No pattern that fits in memory has as many.
            let few = usize::try_from(&group).ok();
            let Some(group) = few.filter(|group| *group < 1_073_741_823) else {
                return Err(self.error(&format!("invalid group reference {group}"), back));
            };
            if self.asked.iter().all(|(known, _)| *known != group) {
                self.asked.push((group, self.place() - back));
            }
            group
        } else {
            self.named_group(&name)?
        };
        self.check_behind(group)?;
        let depth = deeper(depth)?;
        let yes = self.sequence(verbose, depth, false)?;
        let no = if self.accept("|")? {
            let no = self.sequence(verbose, depth, false)?;
            if self.is_next("|") {
                let problem = "conditional backref with more than two branches";
                return Err(self.error(problem, 0));
            }
            Some(no)
        } else {
            None
        };
        self.close(start)?;
        Ok(Node::IfMatched { group, yes, no })
    }

    /// The flags that a group sets and clears. Nothing if they are for the whole pattern, which then has them.
    fn flags_of_group(&mut self, first: &str) -> Parsed<Option<(Flags, Flags)>> {
        let (mut set, mut cleared) = (Flags::default(), Flags::default());
        let mut this = first.to_owned();
        while this != "-" {
            if this == "L" {
                let problem = "bad inline flags: cannot use 'L' flag with a str pattern";
                return Err(self.error(problem, 0));
            }
            let flag = Flags::of(this.chars().next().expect("a letter")).expect("a flag");
            set = set.with(flag);
            if flag.has(Flags::KINDS) && set.has(Flags::KINDS.without(flag)) {
                let problem = "bad inline flags: flags 'a', 'u' and 'L' are incompatible";
                return Err(self.error(problem, 0));
            }
            this = self.flag("missing -, : or )", &[")", "-", ":"])?;
            if this == ")" {
                self.flags = self.flags.with(set);
                return Ok(None);
            }
            if this == ":" {
                return Ok(Some((set, cleared)));
            }
        }
        this = self.flag("missing flag", &[])?;
        while this != ":" {
            if matches!(&*this, "a" | "u" | "L") {
                let problem = "bad inline flags: cannot turn off flags 'a', 'u' and 'L'";
                return Err(self.error(problem, 0));
            }
            let flag = Flags::of(this.chars().next().expect("a letter"));
            cleared = cleared.with(flag.expect("a flag"));
            this = self.flag("missing :", &[":"])?;
        }
        if set.has(cleared) {
            let problem = "bad inline flags: flag turned on and off";
            return Err(self.error(problem, 1));
        }
        Ok(Some((set, cleared)))
    }

    /// The next flag, or one of the signs that can end the flags.
    fn flag(&mut self, missing: &str, ends: &[&str]) -> Parsed<String> {
        let this = self.get()?.ok_or_else(|| self.error(missing, 0))?;
        if ends.contains(&&*this) || is_flag(&this) {
            return Ok(this);
        }
        let problem = if is_one_letter(&this) {
            "unknown flag"
        } else {
            missing
        };
        Err(self.error(problem, length(&this)))
    }
}

/// One more open group, unless there are too many.
fn deeper(depth: usize) -> Parsed<usize> {
    if depth < MAX_NESTED_GROUPS {
        return Ok(depth + 1);
    }
    let text = "maximum recursion depth exceeded";
    Err(Refused::Invalid(text.to_owned()))
}

fn is_flag(part: &str) -> bool {
    matches!(part, "i" | "L" | "m" | "s" | "x" | "a" | "u")
}

fn set_of(item: Item) -> Node {
    Node::Set {
        items: vec![item],
        negate: false,
    }
}

fn literal(character: char) -> Node {
    set_of(one(character.into()))
}

fn read_number(digits: &str) -> Parsed<BigInt> {
    if digits.len() > MAX_DIGITS {
        let count = digits.len();
        return Err(Refused::Raised(format!(
            "Exceeds the limit ({MAX_DIGITS} digits) for integer string conversion: value has {count} digits; \
             use sys.set_int_max_str_digits() to increase the limit"
        )));
    }
    Ok(digits.parse().expect("digits"))
}

/// How often something repeats, or nothing where no number is given.
fn count(digits: &str) -> Parsed<Option<u32>> {
    if digits.is_empty() {
        return Ok(None);
    }
    let too_large = || Refused::Invalid("the repetition number is too large".to_owned());
    let number = u32::try_from(&read_number(digits)?).ok();
    let number = number.filter(|number| *number != NO_LIMIT);
    number.map(Some).ok_or_else(too_large)
}
