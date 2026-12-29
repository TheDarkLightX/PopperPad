//! The pages a host publishes: who works on what, which answers are locked in, and what each round pays.

//!
//! A page names every line it counts, so a reader who lacks one can tell that from a wrong page.

use crate::facts::Upto;
use crate::name::{Key, Ref};
use crate::seed::Bytes;
use crate::terms::MAX_BUDGET;
use crate::value::{bad, key, list, reference, rising, row, text, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};

/// What a page rests on, so that every reader can compute it again.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Basis {
    pub upto: Upto,
    /// Invitations that lead from a player to a seat: the guest and who brought them.
    pub invites: Vec<(Key, Bond)>,
    /// Settlements by other hosts that count toward a seat.
    pub elsewhere: Vec<(Key, Vec<Ref>)>,
}

/// Who brought a guest, and the two lines in which the guest and they vouch for each other. A page names the lines, so
/// that whoever lacks one can ask for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bond {
    pub by: Key,
    pub guests: Ref,
    pub theirs: Ref,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deal {
    pub game: Ref,
    pub round: u64,
    /// (player, shards wanted, the line that asked), by player.
    pub asks: Vec<(Key, u64, Ref)>,
    pub seats: Vec<(Key, String)>,
    /// In the page itself, neighbouring shards are written as (first, how many).
    pub dealt: Vec<(Key, Vec<u64>)>,
    pub basis: Basis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lock {
    pub game: Ref,
    pub round: u64,
    pub seals: Vec<(Key, Ref)>,
    /// The pledges a draw rests on: (witness, the line with the pledge). They are fixed before anybody drops a value.
    pub pledges: Vec<(Key, Ref)>,
    pub basis: Basis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum First {
    Deal(Deal),
    Lock(Lock),
}

/// The settlement of a dealt round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paid {
    pub game: Ref,
    pub round: u64,
    /// (player, shard, the line with the answer, checked units).
    pub results: Vec<(Key, u64, Ref, u64)>,
    /// Answers that failed the check: (player, the line with the answer).
    pub missed: Vec<(Key, Ref)>,
    /// Lines whose answer never reached the host.
    pub missing: Vec<Ref>,
    pub paid: Vec<(Key, u64)>,
    /// The host says that its deal was shown too late, so nobody is held to the work. What comes after depends on this
    /// word and not on what a reader makes of the stamps: readers learn more later, and nothing that was settled may
    /// change by that. Who sees a late deal that is not called one marks the host.
    pub late: bool,
    pub upto: Upto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Void {
    /// Most witnesses did not see the lock in time.
    Lock,
    /// No pledged value was dropped, so there is no draw.
    Draw,
}

/// The settlement of a sealed round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scored {
    pub game: Ref,
    pub round: u64,
    pub void: Option<Void>,
    /// The drops that count: (witness, the line with the value).
    pub drops: Vec<(Key, Ref)>,
    /// Witnesses who pledged a value and did not show it in time.
    pub struck: Vec<Key>,
    pub seed: Option<Bytes>,
    /// (player, seat, score, the line that opened the answer), in the shuffled order of the round.
    pub scores: Vec<(Key, String, u64, Ref)>,
    pub missed: Vec<(Key, Ref)>,
    pub missing: Vec<Ref>,
    pub paid: Vec<(Key, u64)>,
    pub record: u64,
    pub upto: Upto,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settle {
    Paid(Paid),
    Scored(Scored),
}

impl First {
    #[must_use]
    pub fn basis(&self) -> &Basis {
        match self {
            Self::Deal(page) => &page.basis,
            Self::Lock(page) => &page.basis,
        }
    }

    #[must_use]
    pub fn json(&self) -> Json {
        match self {
            Self::Deal(page) => with_basis(
                object! {
                    "game" => page.game, "round" => page.round,
                    "asks" => rows(&page.asks, |(who, wanted, line)| vec![(*who).into(), (*wanted).into(), (*line).into()]),
                    "seats" => rows(&page.seats, |(who, seat)| vec![(*who).into(), seat.into()]),
                    "dealt" => rows(&page.dealt, |(who, shards)| vec![(*who).into(), ranges(shards)]),
                },
                &page.basis,
            ),
            Self::Lock(page) => with_basis(
                object! {
                    "game" => page.game, "round" => page.round,
                    "seals" => named(&page.seals), "pledges" => named(&page.pledges),
                },
                &page.basis,
            ),
        }
    }

    pub fn read(value: &Json) -> Result<Self> {
        let names = ["game", "round", "upto", "invites", "elsewhere"];
        if value.get("asks").is_some() {
            let page = Fields::of(
                value,
                &[&names[..], &["asks", "seats", "dealt"]].concat(),
                "deal",
            )?;
            return Ok(Self::Deal(Deal {
                game: page.reference("game")?,
                round: page.uint("round")?,
                asks: each(page.at("asks"), |item| {
                    let [who, wanted, line] = row(item)?;
                    Ok((key(who)?, uint(wanted, MAX_INT)?, reference(line)?))
                })?,
                seats: each(page.at("seats"), |item| {
                    let [who, seat] = row(item)?;
                    Ok((key(who)?, text(seat, 1, 64)?))
                })?,
                dealt: read_dealt(page.at("dealt"))?,
                basis: read_basis(&page)?,
            }));
        }
        let page = Fields::of(value, &[&names[..], &["seals", "pledges"]].concat(), "lock")?;
        Ok(Self::Lock(Lock {
            game: page.reference("game")?,
            round: page.uint("round")?,
            seals: each(page.at("seals"), pair(key, reference))?,
            pledges: each(page.at("pledges"), pair(key, reference))?,
            basis: read_basis(&page)?,
        }))
    }
}

impl Settle {
    #[must_use]
    pub fn upto(&self) -> &Upto {
        match self {
            Self::Paid(page) => &page.upto,
            Self::Scored(page) => &page.upto,
        }
    }

    #[must_use]
    pub fn missing(&self) -> &[Ref] {
        match self {
            Self::Paid(page) => &page.missing,
            Self::Scored(page) => &page.missing,
        }
    }

    #[must_use]
    pub fn paid(&self) -> &[(Key, u64)] {
        match self {
            Self::Paid(page) => &page.paid,
            Self::Scored(page) => &page.paid,
        }
    }

    #[must_use]
    pub fn missed(&self) -> &[(Key, Ref)] {
        match self {
            Self::Paid(page) => &page.missed,
            Self::Scored(page) => &page.missed,
        }
    }

    #[must_use]
    pub fn json(&self) -> Json {
        let amounts = |items: &[(Key, u64)]| {
            rows(items, |(who, amount)| vec![(*who).into(), (*amount).into()])
        };
        match self {
            Self::Paid(page) => object! {
                "game" => page.game, "round" => page.round,
                "results" => rows(&page.results, |(who, shard, line, units)| {
                    vec![(*who).into(), (*shard).into(), (*line).into(), (*units).into()]
                }),
                "missed" => named(&page.missed), "missing" => page.missing.clone(), "paid" => amounts(&page.paid),
                "late" => page.late, "upto" => upto_json(&page.upto),
            },
            Self::Scored(page) => object! {
                "game" => page.game, "round" => page.round,
                "void" => page.void.map(|why| if why == Void::Lock { "lock" } else { "draw" }),
                "drops" => named(&page.drops), "struck" => page.struck.clone(),
                "seed" => page.seed.map(hex::encode),
                "scores" => rows(&page.scores, |(who, seat, score, line)| {
                    vec![(*who).into(), seat.into(), (*score).into(), (*line).into()]
                }),
                "missed" => named(&page.missed), "missing" => page.missing.clone(), "paid" => amounts(&page.paid),
                "record" => page.record, "upto" => upto_json(&page.upto),
            },
        }
    }

    pub fn read(value: &Json) -> Result<Self> {
        let names = ["game", "round", "missed", "missing", "paid", "upto"];
        if value.get("results").is_some() {
            let page = Fields::of(
                value,
                &[&names[..], &["results", "late"]].concat(),
                "settlement",
            )?;
            return Ok(Self::Paid(Paid {
                game: page.reference("game")?,
                round: page.uint("round")?,
                results: each(page.at("results"), |item| {
                    let [who, shard, line, units] = row(item)?;
                    Ok((
                        key(who)?,
                        uint(shard, MAX_INT)?,
                        reference(line)?,
                        uint(units, MAX_INT)?,
                    ))
                })?,
                missed: each(page.at("missed"), pair(key, reference))?,
                missing: each(page.at("missing"), reference)?,
                paid: read_amounts(page.at("paid"))?,
                late: page.flag("late")?,
                upto: read_upto(page.at("upto"))?,
            }));
        }
        let page = Fields::of(
            value,
            &[
                &names[..],
                &["void", "drops", "struck", "seed", "scores", "record"],
            ]
            .concat(),
            "settlement",
        )?;
        Ok(Self::Scored(Scored {
            game: page.reference("game")?,
            round: page.uint("round")?,
            void: match page.at("void") {
                Json::Null => None,
                other => match other.as_str() {
                    Some("lock") => Some(Void::Lock),
                    Some("draw") => Some(Void::Draw),
                    _ => return bad("unknown reason for a void round"),
                },
            },
            drops: each(page.at("drops"), pair(key, reference))?,
            struck: each(page.at("struck"), key)?,
            seed: match page.at("seed") {
                Json::Null => None,
                other => Some(crate::name::bytes32(other.as_str().unwrap_or_default())?),
            },
            scores: each(page.at("scores"), |item| {
                let [who, seat, score, line] = row(item)?;
                Ok((
                    key(who)?,
                    text(seat, 1, 64)?,
                    uint(score, MAX_INT)?,
                    reference(line)?,
                ))
            })?,
            missed: each(page.at("missed"), pair(key, reference))?,
            missing: each(page.at("missing"), reference)?,
            paid: read_amounts(page.at("paid"))?,
            record: page.uint("record")?,
            upto: read_upto(page.at("upto"))?,
        }))
    }
}

/// Every line that a page of a host names, with its author where the page says who that is. A reader needs them all.
#[must_use]
pub fn lines_named(page: &Json) -> Vec<(Option<Key>, Ref)> {
    fn by<T>(rows: &[T], of: impl Fn(&T) -> (Key, Ref)) -> Vec<(Option<Key>, Ref)> {
        let row = |item| {
            let (who, line) = of(item);
            (Some(who), line)
        };
        rows.iter().map(row).collect()
    }
    let pair = |row: &(Key, Ref)| *row;
    let nobody = |lines: &[Ref]| -> Vec<(Option<Key>, Ref)> {
        lines.iter().map(|line| (None, *line)).collect()
    };
    let (mut out, upto) =
        if let Ok(first) = First::read(page) {
            let mut out = match &first {
                First::Deal(page) => by(&page.asks, |(who, _, line)| (*who, *line)),
                First::Lock(page) => [by(&page.seals, pair), by(&page.pledges, pair)].concat(),
            };
            let elsewhere = &first.basis().elsewhere;
            out.extend(elsewhere.iter().flat_map(|(_, lines)| nobody(lines)));
            let bonds = first.basis().invites.iter();
            out.extend(bonds.flat_map(|(guest, bond)| {
                [(Some(*guest), bond.guests), (Some(bond.by), bond.theirs)]
            }));
            (out, first.basis().upto.clone())
        } else if let Ok(settle) = Settle::read(page) {
            let mut out = match &settle {
                Settle::Paid(page) => by(&page.results, |(who, _, line, _)| (*who, *line)),
                Settle::Scored(page) => {
                    let scores = by(&page.scores, |(who, _, _, line)| (*who, *line));
                    [scores, by(&page.drops, pair)].concat()
                }
            };
            out.extend(by(settle.missed(), pair));
            out.extend(nobody(settle.missing()));
            (out, settle.upto().clone())
        } else {
            return Vec::new();
        };
    out.extend(upto.into_iter().map(|(who, (_, line))| (Some(who), line)));
    out
}

fn rows<T>(items: &[T], cells: impl Fn(&T) -> Vec<Json>) -> Json {
    Json::Array(items.iter().map(|item| Json::Array(cells(item))).collect())
}

fn each<T>(value: &Json, read: impl Fn(&Json) -> Result<T>) -> Result<Vec<T>> {
    list(value)?.iter().map(read).collect()
}

fn pair<A, B>(
    first: impl Fn(&Json) -> Result<A>,
    second: impl Fn(&Json) -> Result<B>,
) -> impl Fn(&Json) -> Result<(A, B)> {
    move |item| {
        let [a, b] = row(item)?;
        Ok((first(a)?, second(b)?))
    }
}

fn read_amounts(value: &Json) -> Result<Vec<(Key, u64)>> {
    each(value, pair(key, |amount| uint(amount, MAX_INT)))
}

fn named(items: &[(Key, Ref)]) -> Json {
    rows(items, |(who, line)| vec![(*who).into(), (*line).into()])
}

/// Neighbours as one range. The numbers are rising.
fn ranges(shards: &[u64]) -> Json {
    let mut out: Vec<[u64; 2]> = Vec::new();
    for shard in shards {
        match out.last_mut() {
            Some([first, count]) if *first + *count == *shard => *count += 1,
            _ => out.push([*shard, 1]),
        }
    }
    rows(&out, |[first, count]| {
        vec![(*first).into(), (*count).into()]
    })
}

/// Ranges as short as they can be, so that a deal has one spelling, and never more shards than a host can deal.
fn read_dealt(value: &Json) -> Result<Vec<(Key, Vec<u64>)>> {
    let (mut out, mut left) = (Vec::new(), MAX_BUDGET);
    for item in list(value)? {
        let [who, ranges] = row(item)?;
        let mut shards: Vec<u64> = Vec::new();
        for range in list(ranges)? {
            let [first, count] = row(range)?;
            let (first, count) = (uint(first, MAX_INT)?, uint(count, left)?);
            if count == 0 || shards.last().is_some_and(|last| first <= last + 1) {
                return bad("the shards of a deal are not written as rising ranges");
            }
            left -= count;
            shards.extend(first..first + count);
        }
        out.push((key(who)?, shards));
    }
    Ok(out)
}

fn read_upto(value: &Json) -> Result<Upto> {
    let rows = each(value, |item| {
        let [who, seq, line] = row(item)?;
        Ok((key(who)?, (uint(seq, MAX_INT)?, reference(line)?)))
    })?;
    rising(&rows.iter().map(|(who, _)| *who).collect::<Vec<_>>())?;
    Ok(rows.into_iter().collect())
}

fn upto_json(upto: &Upto) -> Json {
    let cells = |(who, (seq, line)): (&Key, &(u64, Ref))| {
        Json::Array(vec![(*who).into(), (*seq).into(), (*line).into()])
    };
    Json::Array(upto.iter().map(cells).collect())
}

fn read_basis(page: &Fields<'_>) -> Result<Basis> {
    let basis = Basis {
        upto: read_upto(page.at("upto"))?,
        invites: each(page.at("invites"), |item| {
            let [guest, by, guests, theirs] = row(item)?;
            let bond = Bond {
                by: key(by)?,
                guests: reference(guests)?,
                theirs: reference(theirs)?,
            };
            Ok((key(guest)?, bond))
        })?,
        elsewhere: each(page.at("elsewhere"), |item| {
            let [who, lines] = row(item)?;
            let lines = each(lines, reference)?;
            rising(&lines)?;
            Ok((key(who)?, lines))
        })?,
    };
    rising(&firsts(&basis.invites))?;
    rising(&firsts(&basis.elsewhere))?;
    Ok(basis)
}

fn firsts<T>(rows: &[(Key, T)]) -> Vec<Key> {
    rows.iter().map(|(who, _)| *who).collect()
}

fn with_basis(page: Json, basis: &Basis) -> Json {
    let Json::Object(mut map) = page else {
        unreachable!("both pages are objects")
    };
    map.insert("upto".to_owned(), upto_json(&basis.upto));
    map.insert(
        "invites".to_owned(),
        rows(&basis.invites, |(guest, bond)| {
            let Bond { by, guests, theirs } = *bond;
            vec![(*guest).into(), by.into(), guests.into(), theirs.into()]
        }),
    );
    map.insert(
        "elsewhere".to_owned(),
        rows(&basis.elsewhere, |(who, lines)| {
            vec![(*who).into(), lines.clone().into()]
        }),
    );
    Json::Object(map)
}
