//! The pages a host publishes: who works on what, which answers are locked in, and what each round pays.

use crate::name::{Key, Ref};
use crate::seed::Bytes;
use crate::value::{bad, key, list, reference, row, text, uint, Fields, MAX_INT};
use popperpad_core::{object, Json, Result};
use std::collections::BTreeMap;

/// How much of each stamper's feed a page was based on. Time never runs backwards in a feed, so once a stamper has a
/// line dated at or after a deadline, no stamp from before the deadline can still turn up.
pub type Upto = BTreeMap<Key, u64>;

/// What a page rests on, so that every reader can compute it again.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Basis {
    pub upto: Upto,
    /// Invitations that lead from a player to a seat: (guest, who brought them).
    pub invites: Vec<(Key, Key)>,
    /// Settlements by other hosts that count toward a seat.
    pub elsewhere: Vec<(Key, Vec<Ref>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deal {
    pub game: Ref,
    pub round: u64,
    /// (player, shards wanted, the line that asked), by player.
    pub asks: Vec<(Key, u64, Ref)>,
    pub seats: Vec<(Key, String)>,
    pub dealt: Vec<(Key, Vec<u64>)>,
    pub basis: Basis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lock {
    pub game: Ref,
    pub round: u64,
    pub seals: Vec<(Key, Ref)>,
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
    /// Answers that failed the check, by player.
    pub missed: Vec<(Key, u64)>,
    /// Lines whose answer never reached the host.
    pub missing: Vec<Ref>,
    pub paid: Vec<(Key, u64)>,
    pub upto: Upto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Void {
    /// Most witnesses did not see the lock in time.
    Lock,
    /// A pledged value was not dropped, so there is no fair draw.
    Draw,
}

/// The settlement of a sealed round.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scored {
    pub game: Ref,
    pub round: u64,
    pub void: Option<Void>,
    pub struck: Vec<Key>,
    pub seed: Option<Bytes>,
    /// (player, seat, score, the line that opened the answer), in the shuffled order of the round.
    pub scores: Vec<(Key, String, u64, Ref)>,
    pub missed: Vec<(Key, u64)>,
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
                    "dealt" => rows(&page.dealt, |(who, shards)| vec![(*who).into(), shards.clone().into()]),
                },
                &page.basis,
            ),
            Self::Lock(page) => with_basis(
                object! {
                    "game" => page.game, "round" => page.round,
                    "seals" => rows(&page.seals, |(who, line)| vec![(*who).into(), (*line).into()]),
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
                dealt: each(page.at("dealt"), |item| {
                    let [who, shards] = row(item)?;
                    Ok((key(who)?, each(shards, |shard| uint(shard, MAX_INT))?))
                })?,
                basis: read_basis(&page)?,
            }));
        }
        let page = Fields::of(value, &[&names[..], &["seals"]].concat(), "lock")?;
        Ok(Self::Lock(Lock {
            game: page.reference("game")?,
            round: page.uint("round")?,
            seals: each(page.at("seals"), pair(key, reference))?,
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
    pub fn missed(&self) -> &[(Key, u64)] {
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
                "missed" => amounts(&page.missed), "missing" => page.missing.clone(), "paid" => amounts(&page.paid),
                "upto" => upto_json(&page.upto),
            },
            Self::Scored(page) => object! {
                "game" => page.game, "round" => page.round,
                "void" => page.void.map(|why| if why == Void::Lock { "lock" } else { "draw" }),
                "struck" => page.struck.clone(), "seed" => page.seed.map(hex::encode),
                "scores" => rows(&page.scores, |(who, seat, score, line)| {
                    vec![(*who).into(), seat.into(), (*score).into(), (*line).into()]
                }),
                "missed" => amounts(&page.missed), "missing" => page.missing.clone(), "paid" => amounts(&page.paid),
                "record" => page.record, "upto" => upto_json(&page.upto),
            },
        }
    }

    pub fn read(value: &Json) -> Result<Self> {
        let names = ["game", "round", "missed", "missing", "paid", "upto"];
        if value.get("results").is_some() {
            let page = Fields::of(value, &[&names[..], &["results"]].concat(), "settlement")?;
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
                missed: read_amounts(page.at("missed"))?,
                missing: each(page.at("missing"), reference)?,
                paid: read_amounts(page.at("paid"))?,
                upto: read_upto(page.at("upto"))?,
            }));
        }
        let page = Fields::of(
            value,
            &[&names[..], &["void", "struck", "seed", "scores", "record"]].concat(),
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
            missed: read_amounts(page.at("missed"))?,
            missing: each(page.at("missing"), reference)?,
            paid: read_amounts(page.at("paid"))?,
            record: page.uint("record")?,
            upto: read_upto(page.at("upto"))?,
        }))
    }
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

fn read_upto(value: &Json) -> Result<Upto> {
    let rows = read_amounts(value)?;
    crate::value::rising(&rows.iter().map(|(who, _)| *who).collect::<Vec<_>>())?;
    Ok(rows.into_iter().collect())
}

fn upto_json(upto: &Upto) -> Json {
    Json::Array(
        upto.iter()
            .map(|(who, seq)| Json::Array(vec![(*who).into(), (*seq).into()]))
            .collect(),
    )
}

fn read_basis(page: &Fields<'_>) -> Result<Basis> {
    Ok(Basis {
        upto: read_upto(page.at("upto"))?,
        invites: each(page.at("invites"), pair(key, key))?,
        elsewhere: each(page.at("elsewhere"), |item| {
            let [who, lines] = row(item)?;
            let lines = each(lines, reference)?;
            crate::value::rising(&lines)?;
            Ok((key(who)?, lines))
        })?,
    })
}

fn with_basis(page: Json, basis: &Basis) -> Json {
    let Json::Object(mut map) = page else {
        unreachable!("both pages are objects")
    };
    map.insert("upto".to_owned(), upto_json(&basis.upto));
    map.insert(
        "invites".to_owned(),
        rows(&basis.invites, |(guest, by)| {
            vec![(*guest).into(), (*by).into()]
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
