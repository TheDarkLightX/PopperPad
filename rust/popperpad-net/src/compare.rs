//! Find which feeds two computers have differently, without sending the whole list.
//!
//! One side asks about ranges of keys. The other answers a short range with its rows and a long one with parts of it,
//! each with a fingerprint. Whoever asks compares the fingerprints with their own and asks again about the parts that
//! differ. The side that answers remembers nothing between two questions.

use crate::store::Row;
use popperpad_commons::name::{bytes32, Key};
use popperpad_commons::value::{bad, key, list, reference, rising, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use sha2::{Digest, Sha256};

/// Up to this many feeds the whole list is sent at once. It is 60 kB, less than what a second question costs in time.
pub const PLAIN: usize = 400;
/// A longer range is cut into this many parts, and a part of at most [`SHORT`] feeds is listed. Finer cuts save a
/// question now and then and cost more bytes every time, coarser ones the other way round. The test compares them.
pub const PARTS: usize = 32;
pub const SHORT: usize = 8;
/// Ranges in one question. The longest answer to them is 400 kB.
pub const MOST_RANGES: usize = 256;

/// A random number from each side makes the fingerprints of one session useless in any other, so nobody can prepare
/// feeds that hide behind an equal fingerprint.
pub type Session = [u8; 16];
/// The first 128 bits of a SHA-256.
pub type Print = [u8; 16];

/// Every key from `from` up to, but not including, `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub from: Key,
    pub to: Option<Key>,
}

/// How long ranges are cut and listed.
#[derive(Debug, Clone, Copy)]
pub struct Cut {
    pub plain: usize,
    pub parts: usize,
    pub short: usize,
}

pub const CUT: Cut = Cut {
    plain: PLAIN,
    parts: PARTS,
    short: SHORT,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Rows(Vec<Row>),
    /// Where each part begins, and its fingerprint. A part ends where the next begins.
    Parts(Vec<(Key, Print)>),
}

/// A feed that the two sides have differently, or that only one of them has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    pub ours: Option<Row>,
    pub theirs: Option<Row>,
}

impl Range {
    pub const ALL: Self = Self {
        from: Key([0; 32]),
        to: None,
    };

    fn holds(&self, key: &Key) -> bool {
        self.from <= *key && self.to.is_none_or(|to| *key < to)
    }

    /// The rows in this range. `rows` are in the order of their keys.
    fn of<'a>(&self, rows: &'a [Row]) -> &'a [Row] {
        let from = rows.partition_point(|row| row.feed < self.from);
        let to = self
            .to
            .map_or(rows.len(), |to| rows.partition_point(|row| row.feed < to));
        &rows[from..to.max(from)]
    }

    pub fn json(&self) -> Json {
        vec![
            Json::Str(bound(&self.from)),
            self.to.as_ref().map(bound).into(),
        ]
        .into()
    }
}

/// Ranges from a stranger, in rising order and without overlap, so that no row is counted twice.
pub fn read_ranges(value: &Json) -> Result<Vec<Range>> {
    let rows = list(value)?;
    if rows.len() > MOST_RANGES {
        return bad("too many ranges");
    }
    let mut found: Vec<Range> = Vec::new();
    for row in rows {
        let [from, to] = popperpad_commons::value::row(row)?;
        let range = Range {
            from: read_bound(from)?,
            to: match to {
                Json::Null => None,
                to => Some(read_bound(to)?),
            },
        };
        let after = found
            .last()
            .is_none_or(|last| last.to.is_some_and(|end| end <= range.from));
        if !after || range.to.is_some_and(|to| to <= range.from) {
            return bad("ranges overlap or run backwards");
        }
        found.push(range);
    }
    Ok(found)
}

/// The digits of a key without the zeros at its end. Bounds need only a few digits to fall between two feeds.
fn bound(key: &Key) -> String {
    key.to_string().trim_end_matches('0').to_owned()
}

fn read_bound(value: &Json) -> Result<Key> {
    match value.as_str() {
        Some(digits) if digits.len() <= 64 && !digits.ends_with('0') && digits.is_ascii() => {
            bytes32(&format!("{digits:0<64}")).map(Key)
        }
        _ => bad("wrong bound"),
    }
}

/// The shortest bound above `low` that is not above `high`.
fn between(low: &Key, high: &Key) -> Key {
    let mut out = [0; 32];
    for (i, (a, b)) in low.0.iter().zip(high.0).enumerate() {
        out[i] = b;
        if *a != b {
            if a >> 4 != b >> 4 {
                out[i] = b & 0xf0;
            }
            break;
        }
    }
    Key(out)
}

/// One fingerprint for all of these rows.
#[must_use]
pub fn print(rows: &[Row], sides: &[Session; 2]) -> Print {
    let mut all = Sha256::new();
    all.update(sides[0]);
    all.update(sides[1]);
    for row in rows {
        all.update(row.feed.0);
        all.update(row.mark.0);
    }
    let mut out = Print::default();
    out.copy_from_slice(&all.finalize()[..16]);
    out
}

/// What one side says about one range. The second value is the number of rows that were read for it.
#[must_use]
pub fn answer(rows: &[Row], range: &Range, sides: &[Session; 2], cut: Cut) -> (Answer, usize) {
    let found = range.of(rows);
    if rows.len() <= cut.plain || found.len() <= cut.short {
        return (Answer::Rows(found.to_vec()), found.len());
    }
    let part = found.len().div_ceil(cut.parts);
    let starts = (0..found.len()).step_by(part);
    let parts = starts.map(|at| {
        let from = match at {
            0 => range.from,
            _ => between(&found[at - 1].feed, &found[at].feed),
        };
        let end = (at + part).min(found.len());
        (from, print(&found[at..end], sides))
    });
    (Answer::Parts(parts.collect()), found.len())
}

/// Compare an answer with our own rows. Gives the parts to ask about next, and adds what is certain to differ.
pub fn compare(
    ours: &[Row],
    range: &Range,
    answer: &Answer,
    sides: &[Session; 2],
    differ: &mut Vec<Difference>,
) -> Result<Vec<Range>> {
    match answer {
        Answer::Rows(theirs) => {
            let keys: Vec<Key> = theirs.iter().map(|row| row.feed).collect();
            rising(&keys)?;
            if !keys.iter().all(|key| range.holds(key)) {
                return bad("an answer about other feeds");
            }
            merge(range.of(ours), theirs, differ);
            Ok(Vec::new())
        }
        Answer::Parts(parts) => {
            let starts: Vec<Key> = parts.iter().map(|(from, _)| *from).collect();
            rising(&starts)?;
            // A single part would say nothing new, and the questions would never end.
            let inside = starts.iter().all(|from| range.holds(from));
            if starts.len() < 2 || starts[0] != range.from || !inside {
                return bad("an answer about another range");
            }
            let ends = starts[1..].iter().copied().map(Some).chain([range.to]);
            let ranges = parts.iter().zip(ends).map(|((from, theirs), to)| {
                let part = Range { from: *from, to };
                (part, *theirs != print(part.of(ours), sides))
            });
            Ok(ranges
                .filter(|(_, differs)| *differs)
                .map(|(part, _)| part)
                .collect())
        }
    }
}

/// Both lists are in the order of their keys.
fn merge(ours: &[Row], theirs: &[Row], differ: &mut Vec<Difference>) {
    let (mut ours, mut theirs) = (ours.iter().peekable(), theirs.iter().peekable());
    while let Some(next) = [ours.peek(), theirs.peek()]
        .into_iter()
        .flatten()
        .map(|row| row.feed)
        .min()
    {
        let pair = Difference {
            ours: ours.next_if(|row| row.feed == next).copied(),
            theirs: theirs.next_if(|row| row.feed == next).copied(),
        };
        if pair.ours.map(|row| row.mark) != pair.theirs.map(|row| row.mark) {
            differ.push(pair);
        }
    }
}

// --- as they travel --------------------------------------------------------------------------------------------------

impl Answer {
    #[must_use]
    pub fn json(&self) -> Json {
        match self {
            Self::Rows(rows) => object! {"rows" => rows.iter().map(row_json).collect::<Vec<_>>()},
            Self::Parts(parts) => {
                let part = |(from, print): &(Key, Print)| {
                    Json::from(vec![bound(from), hex::encode(print)])
                };
                object! {"parts" => parts.iter().map(part).collect::<Vec<_>>()}
            }
        }
    }

    pub fn read(value: &Json) -> Result<Self> {
        if let Ok(fields) = Fields::of(value, &["rows"], "answer") {
            let rows = fields.list("rows")?;
            return Ok(Self::Rows(
                rows.iter().map(read_row).collect::<Result<_>>()?,
            ));
        }
        let fields = Fields::of(value, &["parts"], "answer")?;
        let read = |part: &Json| {
            let [from, print] = popperpad_commons::value::row(part)?;
            Ok((read_bound(from)?, read_session(print)?))
        };
        let parts = fields.list("parts")?.iter().map(read);
        Ok(Self::Parts(parts.collect::<Result<_>>()?))
    }
}

/// `[feed, number, name]`, and for a split feed also where the split begins.
fn row_json(row: &Row) -> Json {
    let mut out: Vec<Json> = vec![row.feed.into(), row.seq.into(), row.mark.into()];
    out.extend(row.split.map(Json::from));
    out.into()
}

fn read_row(value: &Json) -> Result<Row> {
    let (feed, seq, mark, split) = match list(value)? {
        [feed, seq, mark] => (feed, seq, mark, None),
        [feed, seq, mark, split] => (feed, seq, mark, Some(split)),
        _ => return bad("a row has the wrong length"),
    };
    Ok(Row {
        feed: key(feed)?,
        seq: uint(seq, MAX_INT)?,
        mark: reference(mark)?,
        split: split.map(|split| uint(split, MAX_INT)).transpose()?,
    })
}

/// 16 bytes as 32 digits.
pub fn read_session(value: &Json) -> Result<Session> {
    let digits = value.as_str().unwrap_or_default();
    let mut out = Session::default();
    if hex::decode_to_slice(digits, &mut out).is_err() || hex::encode(out) != digits {
        return bad("expected 32 lowercase hexadecimal digits");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_commons::name::Ref;
    use popperpad_commons::value::encode;

    const SIDES: [Session; 2] = [[1; 16], [2; 16]];

    fn row(i: u32, seq: u64) -> Row {
        let feed = Key(Ref::of(&i.to_be_bytes()).0);
        let mark = Ref::of(format!("{i} {seq}").as_bytes());
        Row {
            feed,
            seq,
            mark,
            split: None,
        }
    }

    fn table(count: u32, seq: impl Fn(u32) -> u64) -> Vec<Row> {
        let mut rows: Vec<Row> = (0..count).map(|i| row(i, seq(i))).collect();
        rows.sort_by_key(|row| row.feed);
        rows
    }

    struct Cost {
        messages: usize,
        bytes: usize,
    }

    /// A whole comparison as it travels, with every answer written and read again.
    fn run(ours: &[Row], theirs: &[Row], cut: Cut) -> (Vec<Difference>, Cost) {
        let (mut differ, mut open) = (Vec::new(), vec![Range::ALL]);
        let mut cost = Cost {
            messages: 0,
            bytes: 0,
        };
        while !open.is_empty() {
            let some: Vec<Range> = open.drain(..open.len().min(MOST_RANGES)).collect();
            let question = Json::from(some.iter().map(Range::json).collect::<Vec<_>>());
            let answers: Vec<Json> = some
                .iter()
                .map(|range| answer(theirs, range, &SIDES, cut).0.json())
                .collect();
            cost.messages += 2;
            cost.bytes += encode(&question).expect("a value").len();
            cost.bytes += encode(&answers.clone().into()).expect("a value").len();
            assert_eq!(read_ranges(&question).expect("our own question"), some);
            for (range, answer) in some.iter().zip(&answers) {
                let answer = Answer::read(answer).expect("our own answer");
                let more =
                    compare(ours, range, &answer, &SIDES, &mut differ).expect("a fair answer");
                open.extend(more);
            }
        }
        differ.sort_by_key(|pair| pair.ours.or(pair.theirs).map(|row| row.feed));
        (differ, cost)
    }

    fn plainly(ours: &[Row], theirs: &[Row]) -> Vec<Difference> {
        let mut differ = Vec::new();
        merge(ours, theirs, &mut differ);
        differ
    }

    #[test]
    fn every_difference_is_found_whatever_the_sizes() {
        for (mine, yours) in [
            (0, 0),
            (0, 5),
            (5, 0),
            (400, 400),
            (401, 401),
            (3_000, 10),
            (10, 3_000),
            (3_000, 3_001),
        ] {
            let ours = table(mine, |i| u64::from(i % 97 == 0));
            let theirs = table(yours, |i| u64::from(i % 101 == 0));
            let (differ, _) = run(&ours, &theirs, CUT);
            assert_eq!(differ, plainly(&ours, &theirs), "{mine} and {yours}");
        }
        let (rows, all) = (table(400, |_| 0), table(400, |_| 0));
        assert_eq!(
            run(&rows, &all, CUT).1.messages,
            2,
            "a short list needs one question"
        );
    }

    /// Messages and bytes for each cut, over some numbers of feeds and changes.
    fn costs(cases: &[(u32, u32)], cuts: [(usize, usize); 2]) -> [Cost; 2] {
        cuts.map(|(parts, short)| {
            let mut sum = Cost {
                messages: 0,
                bytes: 0,
            };
            for (feeds, changes) in cases {
                let ours = table(*feeds, |_| 7);
                let every = feeds / changes;
                let theirs = table(*feeds, |i| if i % every == 0 { 8 } else { 7 });
                let cut = Cut {
                    plain: PLAIN,
                    parts,
                    short,
                };
                let (differ, cost) = run(&ours, &theirs, cut);
                assert_eq!(differ.len(), *changes as usize);
                sum.messages += cost.messages;
                sum.bytes += cost.bytes;
            }
            println!(
                "{parts} parts, lists up to {short}: {} messages, {} bytes",
                sum.messages, sum.bytes
            );
            sum
        })
    }

    #[test]
    fn a_comparison_costs_little_of_what_the_whole_list_would() {
        // 20 changes among 20,000 feeds take 8 messages either way, and here the coarser cut needs a few bytes less.
        let [ours, other] = costs(&[(20_000, 20)], [(PARTS, SHORT), (16, 32)]);
        assert_eq!((ours.messages, other.messages), (8, 8));
        let whole = encode(&Answer::Rows(table(20_000, |_| 7)).json())
            .expect("a value")
            .len();
        println!("the whole list: {whole} bytes");
        assert!(ours.bytes < whole / 50 && other.bytes < whole / 50);
        // Over the sizes that a home sees, ours needs a third less.
        let sizes = [(500, 5), (1_000, 40), (5_000, 5), (5_000, 100)];
        let [ours, other] = costs(&sizes, [(PARTS, SHORT), (16, 32)]);
        assert!(ours.bytes * 3 < other.bytes * 2);
    }

    #[test]
    fn equal_tables_are_told_apart_from_different_ones_by_every_field() {
        let one = Row {
            split: None,
            ..row(1, 5)
        };
        let same = print(&[one], &SIDES);
        assert_ne!(
            same,
            print(
                &[Row {
                    mark: Ref([0; 32]),
                    ..one
                }],
                &SIDES
            )
        );
        assert_ne!(
            same,
            print(
                &[Row {
                    feed: Key([0; 32]),
                    ..one
                }],
                &SIDES
            )
        );
        assert_ne!(same, print(&[one], &[SIDES[0], [3; 16]]), "another session");
        assert_ne!(same, print(&[], &SIDES));
    }

    #[test]
    fn bounds_are_short_and_fall_between_two_keys() {
        let rows = table(20_000, |_| 0);
        for pair in rows.windows(2) {
            let cut = between(&pair[0].feed, &pair[1].feed);
            assert!(pair[0].feed < cut && cut <= pair[1].feed);
            assert!(bound(&cut).len() <= 12);
            assert_eq!(read_bound(&bound(&cut).into()), Ok(cut));
        }
        assert_eq!(read_bound(&"".into()), Ok(Key([0; 32])));
        for wrong in ["0", "10", "A", "g", &"1".repeat(65), "é1"] {
            read_bound(&wrong.into()).expect_err(wrong);
        }
    }

    #[test]
    fn a_liar_cannot_make_the_questions_go_on_for_ever() {
        let ours = table(1_000, |_| 0);
        let range = Range {
            from: ours[10].feed,
            to: Some(ours[900].feed),
        };
        let mut differ = Vec::new();
        let mut tell = |answer| compare(&ours, &range, &answer, &SIDES, &mut differ);
        let part = |i: usize| (ours[i].feed, [0; 16]);
        tell(Answer::Parts(vec![part(10), part(500)])).expect("a possible answer");
        for lie in [
            Answer::Parts(vec![]),
            Answer::Parts(vec![part(10)]),
            Answer::Parts(vec![part(11), part(500)]),
            Answer::Parts(vec![part(10), part(900)]),
            Answer::Parts(vec![part(10), part(500), part(499)]),
            Answer::Parts(vec![part(10), part(10)]),
            Answer::Rows(vec![ours[9]]),
            Answer::Rows(vec![ours[900]]),
            Answer::Rows(vec![ours[20], ours[20]]),
        ] {
            tell(lie).expect_err("a lie");
        }
        let wide = |from: &str, to: &str| Json::from(vec![Json::from(from), Json::from(to)]);
        for wrong in [
            vec![wide("1", "3"), wide("2", "4")],
            vec![wide("3", "1")],
            vec![wide("1", "1")],
        ] {
            read_ranges(&wrong.into()).expect_err("ranges that overlap");
        }
        let open = Json::from(vec![Range::ALL.json(), wide("1", "2")]);
        read_ranges(&open).expect_err("nothing comes after a range without an end");
        read_ranges(&vec![wide("1", "2"); MOST_RANGES + 1].into()).expect_err("too many");
    }
}
