//! Problems: the list, one problem with its picture, and taking part.

use super::{field, thin, unknown, with, Answer, LocalDesk, Refuse};
use crate::engine::{best_answer, dealt_to, seal_from, Best, Known, View};
use crate::events::{broke, grouped};
use popperpad_commons::moves;
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::pages::{First, Scored, Settle, Void};
use popperpad_commons::rounds::{round_at, window, Step, World};
use popperpad_commons::seats::MOST_NEW;
use popperpad_commons::terms::{Play, Reward, Terms};
use popperpad_commons::{object, Error, Json};
use popperpad_kernels::{proof, read_answer, write_answer, Family};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Patches drawn on the lake. More would be thinner than a pixel, so of a longer problem the part around the edge of
/// what is done is shown.
const MOST_TILES: u64 = 640;
/// Rows of the neighbour board above and below the owner.
const NEAR: usize = 2;
/// Rounds listed on the page of a problem.
const PAST_ROUNDS: usize = 6;
const CAUSE: &str = "Good for: ";
/// Problems whose answers people write as Metamath text.
const PROOF: &str = "proof";

/// The good cause travels as the last line of the description, so that the terms need no field for it.
fn cause(about: &str) -> Option<&str> {
    about
        .lines()
        .last()
        .and_then(|line| line.strip_prefix(CAUSE))
}

/// A host who writes the check says what it is good for, and nobody else can.
fn good_cause(terms: &Terms) -> Option<&str> {
    let usual = popperpad_kernels::get(&terms.family).map(Family::cause);
    let said = cause(&terms.about).or(usual);
    said.filter(|said| terms.family != "pocket" || Some(*said) != usual)
}

#[must_use]
pub fn with_cause(about: &str, cause: &str) -> String {
    if cause.is_empty() {
        return about.to_owned();
    }
    format!("{about}\n{CAUSE}{cause}").trim_start().to_owned()
}

fn unit_word(terms: &Terms) -> &str {
    if terms.unit == "credits" {
        "units"
    } else {
        &terms.unit
    }
}

#[must_use]
pub fn pay_text(terms: &Terms) -> String {
    let unit = unit_word(terms);
    match terms.reward {
        Reward::Dealt { rate: 0, .. } => "nothing, only thanks".into(),
        Reward::Dealt { rate, .. } => {
            let piece = popperpad_kernels::get(&terms.family).map_or("piece", Family::piece);
            let unit = if rate == 1 && unit == "units" {
                "unit"
            } else {
                unit
            };
            format!("{} {unit} for every {piece} checked", grouped(rate))
        }
        Reward::Sealed(prices) if prices.pot == 0 => "nothing, only standing".into(),
        Reward::Sealed(prices) if terms.play == Play::Duel => {
            format!("{} {unit} to whoever settles it first", grouped(prices.pot))
        }
        Reward::Sealed(prices) => format!(
            "{} {unit} for the whole way to the goal",
            grouped(prices.pot)
        ),
    }
}

/// Patches that are looked at to say how long one takes. They can differ a lot.
const SAMPLE: u64 = 64;

/// Seconds that a patch takes one core on average.
fn usual(terms: &Terms, family: &dyn Family) -> u64 {
    let count = terms.count.min(SAMPLE);
    let patch = |n: u64| n * (terms.count / count);
    let sum: u64 = (0..count)
        .map(|n| family.estimate(&terms.params, Some(patch(n))))
        .sum();
    sum.div_ceil(count)
}

/// Everything about a problem that follows from its terms and, if this computer has read it, its rounds.
struct Standing {
    state: &'static str,
    round: Option<u64>,
    closes_at: u64,
    done: u64,
    total: u64,
    pot_left: u64,
    record: Option<u64>,
    /// Whether the last round has closed, so that nobody can send anything in any more.
    late: bool,
}

fn standing(known: &Known, now: u64) -> Standing {
    let (terms, view) = (&known.terms, known.view.as_deref());
    let last = terms.clock.rounds - 1;
    let round = round_at(terms, now);
    let over = now >= window(terms, last).due;
    let span = window(
        terms,
        round.unwrap_or(if now < terms.clock.opens { 0 } else { last }),
    );
    let history = view.map(|view| &view.game.history);
    let settled = view.map_or(0, |view| {
        view.game
            .rounds
            .iter()
            .filter(|round| round.settle.is_some())
            .count() as u64
    });
    let (done, total, pot_left, record) = match terms.reward {
        Reward::Dealt { rate, budget } => {
            let done = history.map_or(0, |history| history.low + history.done.len() as u64);
            let left = (terms.count - done)
                .min(budget * (terms.clock.rounds - settled.min(terms.clock.rounds)));
            (done, terms.count, left * terms.size * rate, None)
        }
        Reward::Sealed(prices) => {
            let record = history
                .and_then(|history| history.record)
                .unwrap_or(prices.start);
            let whole = prices.target - prices.start;
            (
                record - prices.start,
                whole,
                prices.pot - prices.at(record),
                Some(record),
            )
        }
    };
    let finished = done >= total && !terms.drawn();
    let state = if view.is_some_and(|view| view.game.halted) {
        "stopped"
    } else if over || finished {
        "done"
    } else if now < terms.clock.opens {
        "soon"
    } else if now >= seal_from(terms, round.unwrap_or(last)) && now < span.close.max(span.start + 1)
    {
        "closing"
    } else {
        "open"
    };
    let closes_at = if state == "done" || state == "stopped" {
        let last = view.and_then(|view| {
            view.game
                .rounds
                .iter()
                .filter(|round| round.settle.is_some())
                .map(|round| round.n)
                .max()
        });
        window(
            terms,
            last.unwrap_or(round.unwrap_or(terms.clock.rounds - 1)),
        )
        .due
        .min(now)
    } else if now < terms.clock.opens {
        terms.clock.opens
    } else if terms.dealt() {
        span.start + terms.clock.work
    } else {
        span.close
    };
    Standing {
        state,
        round,
        closes_at,
        done,
        total,
        pot_left,
        record,
        late: !terms.dealt() && now >= window(terms, last).close,
    }
}

pub(super) fn everybody(view: &View) -> BTreeSet<Key> {
    let facts = &view.facts;
    let asked = facts.asks.values().flat_map(BTreeMap::keys);
    asked
        .chain(facts.seals.values().flat_map(BTreeMap::keys))
        .copied()
        .collect()
}

/// Games of people the owner does not know that the list shows, and how many of them one person may have there.
const STRANGE_GAMES: usize = 60;
const GAMES_EACH: usize = 3;

impl LocalDesk {
    pub(super) fn game_list(&self) -> Answer {
        let now = self.engine.now();
        let mut games = self.engine.games();
        // What is open comes first, then what begins soon, then what is over. Inside each group the newest leads.
        let rank = |known: &Known| match standing(known, now).state {
            "closing" | "open" => 0,
            "soon" => 1,
            _ => 2,
        };
        games.sort_by_key(|known| {
            (
                rank(known),
                std::cmp::Reverse(known.announced),
                known.terms.id,
            )
        });
        // Anybody can announce games without end. Those of strangers are only shown in part, and nobody fills the list
        // alone.
        let contacts = self.engine.contacts();
        let hidden = thin(&mut games, GAMES_EACH, STRANGE_GAMES, |known| {
            let host = known.terms.host;
            let ours = host == self.engine.me()
                || contacts.contains(&host)
                || self.engine.follows(&known.terms);
            (!ours).then_some(host)
        });
        Ok(object! {
            "games" => games.iter().map(|known| self.brief(known, now)).collect::<Vec<_>>(),
            "hidden" => hidden,
        })
    }

    pub(super) fn brief(&self, known: &Known, now: u64) -> Json {
        let (terms, stands) = (&known.terms, standing(known, now));
        let view = known.view.as_deref();
        object! {
            "ref" => terms.id, "title" => terms.title.as_str(), "play" => terms.play.name(),
            "family" => terms.family.as_str(), "host" => self.person(&terms.host),
            "joined" => self.engine.joined(&terms.id), "state" => stands.state, "opens" => terms.clock.opens,
            "round" => stands.round.map_or(-1, |n| i64::try_from(n).unwrap_or(-1)), "rounds" => terms.clock.rounds,
            "closes_at" => stands.closes_at, "late" => stands.late, "unit" => terms.unit.as_str(), "pay_text" => pay_text(terms),
            "pot_left" => stands.pot_left, "progress" => object! {"done" => stands.done, "total" => stands.total},
            "record" => stands.record,
            "target" => match terms.reward { Reward::Sealed(prices) => Some(prices.target), Reward::Dealt { .. } => None },
            "people" => view.map_or(0, |view| everybody(view).len()), "cause" => good_cause(terms),
            "piece" => popperpad_kernels::get(&terms.family).map(Family::piece),
            "measure" => popperpad_kernels::get(&terms.family).map(Family::measure),
            // When the next patches are handed out.
            "next_round" => match stands.round {
                Some(n) if n + 1 < terms.clock.rounds => Some(window(terms, n + 1).start),
                None if now < terms.clock.opens => Some(terms.clock.opens),
                _ => None,
            },
            // The host asks this computer to keep time. For people the owner knows it does so by itself.
            "watch" => terms.witnesses.contains(&self.engine.me()).then(|| self.engine.speaks(terms)),
        }
    }

    fn known(&self, id: &Ref) -> Result<Arc<Known>, Refuse> {
        self.engine.game(id).ok_or_else(unknown)
    }

    pub(super) fn game(&self, id: &Ref, whole_board: bool) -> Answer {
        let known = self.known(id)?;
        let now = self.engine.now();
        if known.view.is_none() {
            self.engine.follow(id)?; // read it in full from now on
        }
        let terms = &known.terms;
        let about = match cause(&terms.about) {
            Some(_) => terms
                .about
                .lines()
                .rev()
                .skip(1)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n"),
            None => terms.about.clone(),
        };
        let clock = terms.clock;
        let family = popperpad_kernels::admit(terms).ok();
        let more = object! {
            "about" => about, "rules" => rules(terms), "steps" => steps(terms, now),
            "clock" => object! {
                "opens" => clock.opens, "ask" => clock.ask, "work" => clock.work, "open" => clock.open,
                "rounds" => clock.rounds,
            },
            "pay" => match terms.reward {
                Reward::Dealt { rate, budget } => object! {
                    "rate" => rate, "size" => terms.size, "budget" => budget, "count" => terms.count,
                    "seconds" => popperpad_kernels::get(&terms.family).map(|family| usual(terms, family)),
                },
                Reward::Sealed(prices) => object! {
                    "pot" => prices.pot, "start" => prices.start, "target" => prices.target,
                },
            },
            "source" => format!("{} · {}", terms.id, terms.family),
            // What the host wrote, as text. Everybody can read the check before they start.
            "programs" => popperpad_kernels::listing(&terms.params).into_iter()
                .map(|(name, source)| object! {"name" => name, "source" => source}).collect::<Vec<_>>(),
            // For somebody the owner knows, this computer keeps time by itself and there is nothing to stop.
            "stranger" => self.engine.part(id).is_some_and(|part| part.watch) && !self.knows(&terms.host),
            "readable" => family.is_some(), "witnesses" => terms.witnesses.iter().map(|key| self.person(key)).collect::<Vec<_>>(),
        };
        let page = with(self.brief(&known, now), more);
        let Some(view) = &known.view else {
            let empty = object! {"faults" => Vec::<Json>::new(), "rounds" => Vec::<Json>::new(), "board" => Vec::<Json>::new(), "map" => Json::Null, "waiting" => true};
            return Ok(with(page, empty));
        };
        Ok(with(
            page,
            object! {
                "faults" => self.faults(view), "rounds" => self.past(view), "board" => self.board(view, whole_board),
                "map" => self.map(view, family), "waiting" => !view.whole(),
                "held_back" => view.held_back(now),
                "mine" => self.engine.best(id).map(|best| object! {"score" => best.score, "by_hand" => best.by_hand}),
                "place" => self.place(view), "no_room" => self.no_room(view),
            },
        ))
    }

    /// Which place the owner has: one of their own, one that a friend shares with them, or one for newcomers.
    fn place(&self, view: &View) -> Json {
        let me = self.engine.me();
        // The next round that people can ask for.
        let n = view.game.rounds.len() as u64;
        let seat = moves::known_seats(&view.facts, &view.game, n, [me].iter()).remove(&me);
        let holder = seat.and_then(|seat| Key::parse(&seat).ok());
        match holder {
            Some(who) if who == me => object! {"kind" => "own"},
            Some(who) => object! {"kind" => "friend", "who" => self.person(&who)},
            // Work in frontiers that this game counts. The host shows it when it is needed.
            None if self.engine.earned_elsewhere(&view.facts.terms) => object! {"kind" => "own"},
            None => {
                let terms = &view.facts.terms;
                let earned = view.game.history.earned.get(&me).copied().unwrap_or(0);
                // Patches still to be checked before they have a place of their own. In a sealed game prizes count.
                let left = terms.bar.saturating_sub(earned).div_ceil(terms.size);
                let resting = view.game.history.rests(&me, n);
                object! {
                    "kind" => "new", "places" => if terms.dealt() { terms.lobby } else { MOST_NEW as u64 }, "patches" => terms.dealt().then_some(left),
                    "resting" => resting, "counts" => !terms.honors.is_empty(),
                }
            }
        }
    }

    /// The last closed round, if the owner's answer arrived for it and all the places were taken, and whether that
    /// answer can still go in again.
    fn no_room(&self, view: &View) -> Option<Json> {
        let me = self.engine.me();
        let locked = view
            .game
            .rounds
            .iter()
            .rev()
            .find_map(|round| match &round.first {
                First::Lock(page) => Some(page),
                First::Deal(_) => None,
            })?;
        let close = window(&view.facts.terms, locked.round).close;
        // Only what most witnesses saw before the close had a claim to a place.
        let mut sent = view.facts.sealed.values().filter(|said| {
            said.mark.by == me
                && said.what.round == locked.round
                && view.facts.seen_by_most(&said.mark.id, close)
        });
        let taken = locked.seals.iter().any(|(who, _)| *who == me);
        if taken || sent.next().is_none() {
            return None;
        }
        let terms = &view.facts.terms;
        let more = self.engine.now() < window(terms, terms.clock.rounds - 1).close;
        let best = self.engine.best(&terms.id);
        let good = best.is_some_and(|best| best.score > self.engine.record(view));
        Some(object! {"round" => locked.round, "again" => more && good})
    }

    fn faults(&self, view: &View) -> Vec<Json> {
        let when = |line: &Ref| view.facts.lines.get(line).map_or(0, |mark| mark.at);
        let stops = view.game.faults.iter().filter(|fault| fault.what.stops());
        stops
            .map(|fault| {
                let line = fault.lines.first().copied();
                object! {
                    "who" => self.person(&fault.who), "say" => broke(fault.what), "round" => fault.round,
                    "at" => line.as_ref().map_or(0, when), "ref" => line,
                }
            })
            .collect()
    }

    fn past(&self, view: &View) -> Vec<Json> {
        let terms = &view.facts.terms;
        let settled: Vec<_> = view
            .game
            .rounds
            .iter()
            .filter(|round| round.settle.is_some())
            .collect();
        let latest = settled
            .iter()
            .skip(settled.len().saturating_sub(PAST_ROUNDS));
        latest
            .map(|round| {
                let settle = round.settle.as_ref().expect("only settled rounds are listed");
                let paid: u64 = settle.paid().iter().map(|(_, amount)| amount).sum();
                // Without a pot nobody is paid, and the best score leads.
                let leads = |page: &Scored| page.scores.iter().max_by_key(|row| row.2).filter(|_| terms.drawn()).map(|row| row.0);
                let (by, best, units, note) = match (settle, &round.first) {
                    (Settle::Paid(page), First::Deal(deal)) => {
                        let given: usize = deal.dealt.iter().map(|(_, shards)| shards.len()).sum();
                        let note = match given {
                            0 => "No patches were handed out".to_owned(),
                            _ => format!("{} of {given} patches came back", page.results.len()),
                        };
                        (None, None, page.results.iter().map(|row| row.3).sum(), Some(note))
                    }
                    (Settle::Scored(page), _) => {
                        let winner = page.paid.first().map(|(who, _)| *who).or_else(|| leads(page));
                        let winner = winner.map(|who| self.person(&who));
                        let best = page.scores.iter().map(|row| row.2).max();
                        let note = match page.void {
                            Some(Void::Lock) => {
                                Some("Too few witnesses were heard in time, so this round didn't count".to_owned())
                            }
                            Some(Void::Draw) => {
                                Some("No draw was made, so this round didn't count. Its programs play again".to_owned())
                            }
                            None if winner.is_some() => None,
                            None if page.scores.is_empty() => Some("Nobody sent an answer".to_owned()),
                            None if terms.play == Play::Duel => Some("Nobody settled it".to_owned()),
                            None => Some("Nobody beat the record".to_owned()),
                        };
                        (winner, best, 0, note)
                    }
                    (Settle::Paid(_), First::Lock(_)) => (None, None, 0, None),
                };
                object! {
                    "n" => round.n, "state" => "done", "close" => window(terms, round.n).due, "by" => by, "best" => best,
                    "units" => units, "paid" => paid, "note" => note, "sharing" => settle.paid().len(),
                }
            })
            .collect()
    }

    /// The owner with a few people above and below. The whole board only on request.
    fn board(&self, view: &View, whole: bool) -> Vec<Json> {
        let mut rows: BTreeMap<Key, (u64, u64, Option<u64>)> = everybody(view)
            .into_iter()
            .map(|who| (who, (0, 0, None)))
            .collect();
        for settle in view
            .game
            .rounds
            .iter()
            .filter_map(|round| round.settle.as_ref())
        {
            match settle {
                Settle::Paid(page) => page
                    .results
                    .iter()
                    .for_each(|row| rows.entry(row.0).or_default().0 += row.3),
                Settle::Scored(page) => page.scores.iter().for_each(|row| {
                    let best = &mut rows.entry(row.0).or_default().2;
                    *best = (*best).max(Some(row.2));
                }),
            }
        }
        for (who, amount) in &view.game.owed {
            rows.entry(*who).or_default().1 = *amount;
        }
        let mut rows: Vec<_> = rows.into_iter().collect();
        rows.sort_by_key(|(who, row)| (std::cmp::Reverse((row.2, row.0, row.1)), *who));
        let me = self.engine.me();
        let mine = rows.iter().position(|(who, _)| *who == me);
        let shown = match mine {
            _ if whole => 0..rows.len(),
            Some(at) => at.saturating_sub(NEAR)..(at + NEAR + 1).min(rows.len()),
            // Somebody who has not played yet sees people near the middle, not the few at the top.
            None => {
                (rows.len() / 2).saturating_sub(NEAR)..(rows.len() / 2 + NEAR + 1).min(rows.len())
            }
        };
        rows[shown]
            .iter()
            .map(|(who, (units, paid, best))| {
                object! {"who" => self.person(who), "units" => *units, "paid" => *paid, "best" => *best}
            })
            .collect()
    }

    fn picture(&self, terms: &Terms, family: Option<&dyn Family>, answer: &Ref) -> Json {
        let Some((family, raw)) = family.zip(self.engine.blob(answer)) else {
            return Json::Null;
        };
        let drawn =
            read_answer(&raw).and_then(|answer| family.picture(&terms.params, None, &answer));
        drawn.unwrap_or(Json::Null)
    }

    fn map(&self, view: &View, family: Option<&'static dyn Family>) -> Json {
        let terms = &view.facts.terms;
        match (terms.play, terms.reward) {
            (Play::Sweep, _) => self.tiles(view),
            (Play::Relay, Reward::Sealed(prices)) => {
                let best =
                    best_answer(view).map(|(_, _, answer)| self.picture(terms, family, &answer));
                object! {
                    "kind" => "record", "start" => prices.start, "target" => prices.target, "label" => family.map(Family::measure),
                    "points" => self.climb(view), "best" => best,
                }
            }
            (Play::Field, _) => object! {
                "kind" => "field", "budget" => terms.params.get("fuel").cloned().unwrap_or(Json::Null),
                "starter" => terms.params.get("starter").cloned().unwrap_or(Json::Null), "note" => Json::Null,
                "replay" => best_answer(view).map(|(_, _, answer)| self.picture(terms, family, &answer)),
            },
            _ => {
                let best = best_answer(view).filter(|(_, score, _)| *score > 0);
                // A proof says so itself. Everything else that settles a claim is a case that breaks it.
                let read = |name: &Ref| read_answer(&self.engine.blob(name)?).ok();
                let proved = best.as_ref().is_some_and(|(_, _, name)| {
                    read(name).is_some_and(|answer| answer.get("proof").is_some())
                });
                let settled = best.map(|(who, _, answer)| {
                    let at = self.climb(view).last().and_then(|point| point.get("at").cloned()).unwrap_or(Json::Null);
                    object! {
                        "by" => self.person(&who), "at" => at, "text" => "Checked on this computer.",
                        "picture" => self.picture(terms, family, &answer),
                    }
                });
                object! {
                    "kind" => "sides", "claim" => terms.title.as_str(), "tries" => everybody(view).len(),
                    "proof" => settled.clone().filter(|_| proved), "counter" => settled.filter(|_| !proved),
                }
            }
        }
    }

    /// Every step of the public record, with who took it.
    fn climb(&self, view: &View) -> Vec<Json> {
        let mut out = Vec::new();
        let mut record = match view.facts.terms.reward {
            Reward::Sealed(prices) => prices.start,
            Reward::Dealt { .. } => 0,
        };
        for round in &view.game.rounds {
            let Some(Settle::Scored(page)) = &round.settle else {
                continue;
            };
            if page.record > record {
                record = page.record;
                let at = view
                    .facts
                    .host
                    .get(&(Step::Settle, round.n))
                    .map_or(0, |said| said.mark.at);
                out.push(object! {
                    "round" => round.n, "score" => record, "by" => page.paid.first().map(|(who, _)| self.person(who)),
                    "at" => at, "text" => popperpad_kernels::get(&view.facts.terms.family).map(|family| family.words(&view.facts.terms.params, record)),
                });
            }
        }
        out
    }

    fn tiles(&self, view: &View) -> Json {
        let (terms, history, me) = (&view.facts.terms, &view.game.history, self.engine.me());
        let edge = history.low.saturating_sub(MOST_TILES / 2);
        let first = edge.min(terms.count.saturating_sub(MOST_TILES));
        let last = (first + MOST_TILES).min(terms.count);
        let mut by_me = BTreeSet::new();
        for settle in view
            .game
            .rounds
            .iter()
            .filter_map(|round| round.settle.as_ref())
        {
            if let Settle::Paid(page) = settle {
                by_me.extend(
                    page.results
                        .iter()
                        .filter(|row| row.0 == me && row.3 > 0)
                        .map(|row| row.1),
                );
            }
        }
        let with_me = dealt_to(view, me);
        let state = |shard: u64| match shard {
            shard if by_me.contains(&shard) => 'y',
            shard if shard < history.low || history.done.contains(&shard) => 'd',
            shard if with_me.contains(&shard) => 'm',
            shard if history.out.contains_key(&shard) => 'w',
            _ => '.',
        };
        object! {
            "kind" => "tiles", "count" => terms.count, "first" => first, "size" => terms.size,
            "states" => (first..last).map(state).collect::<String>(), "finds" => Vec::<Json>::new(),
        }
    }

    // --- taking part ------------------------------------------------------------------------------------------------

    pub(super) fn join(&self, id: &Ref, body: &Json) -> Answer {
        let known = self.known(id)?;
        let stands = standing(&known, self.engine.now());
        if matches!(stands.state, "done" | "stopped") {
            return Err(
                Refuse::new("over", "This one is finished, so nothing new counts.")
                    .act("Find another problem"),
            );
        }
        popperpad_kernels::admit(&known.terms)?;
        let shards = body.get("shards").and_then(Json::as_u64).unwrap_or(1);
        self.engine.join(id, shards)?;
        let say = if known.terms.dealt() {
            "You're in. Patches are handed out when the next round opens."
        } else {
            "You're in. Your computer looks for a better answer and seals the best one before the round closes."
        };
        Ok(object! {"ok" => true, "say" => say})
    }

    pub(super) fn leave(&self, id: &Ref) -> Answer {
        self.known(id)?;
        self.engine.leave(id)?;
        Ok(object! {"ok" => true, "say" => "You've left. Patches you already have still count."})
    }

    /// Keep time for a stranger's game, or stop.
    pub(super) fn watch(&self, id: &Ref, body: &Json) -> Answer {
        self.known(id)?;
        let yes = field(body, "yes")?.as_bool().unwrap_or(false);
        self.engine.watch(id, yes)?;
        let say = if yes {
            "Thank you. Your computer now notes what arrives in time, and nothing else."
        } else {
            "Your computer no longer keeps time for this one."
        };
        Ok(object! {"ok" => true, "say" => say})
    }

    /// Check an answer here. Nothing leaves this computer unless `enter` is set, and then only a seal does.
    pub(super) fn try_answer(&self, id: &Ref, body: &Json, enter: bool) -> Answer {
        let known = self.known(id)?;
        let terms = &known.terms;
        let family = popperpad_kernels::admit(terms)?;
        if terms.dealt() {
            return Err(Refuse::new(
                "dealt",
                "Here everybody works on the patches they are given.",
            )
            .act("Join instead"));
        }
        // A slip in what somebody typed is an answer like any other, and the page shows it next to the text.
        let no = |error: Error| {
            let say = Refuse::from(error).say;
            Ok(
                object! {"ok" => false, "score" => Json::Null, "say" => say, "picture" => Json::Null},
            )
        };
        let read = match body.get("source").and_then(Json::as_str) {
            Some(source) if terms.family == PROOF => proof::from_mm(&terms.params, None, source),
            Some(source) => popperpad_kernels::program(source),
            None => Ok(field(body, "answer")?.clone()),
        };
        let answer = match read {
            Ok(answer) => answer,
            Err(error) => return no(error),
        };
        let raw = match write_answer(&answer) {
            Ok(raw) => raw,
            Err(error) => return no(error),
        };
        // A practice draw, different from every draw that counts.
        let draw = terms.drawn().then(|| Ref::of(&raw).0);
        let score = match popperpad_kernels::score(terms, None, &raw, draw.as_ref()) {
            Ok(score) => score,
            Err(error) => return no(error),
        };
        let picture = family
            .picture(&terms.params, None, &answer)
            .unwrap_or(Json::Null);
        let record = known
            .view
            .as_deref()
            .map_or(0, |view| self.engine.record(view));
        let good = terms.drawn() || score > record;
        let (this, best) = (
            family.words(&terms.params, score),
            family.words(&terms.params, record),
        );
        let say = if !good {
            format!(
                "This is a valid answer: {this}. The record is {best}, so it would not move it."
            )
        } else if terms.play == Play::Duel {
            "It holds. This settles the claim.".to_owned()
        } else if terms.drawn() {
            format!("It runs, and scores {} on a practice draw.", grouped(score))
        } else {
            format!("It holds: {this}. The record was {best}.")
        };
        if enter && good && standing(&known, self.engine.now()).late {
            return Err(Refuse::new(
                "late",
                "The last round has closed, so nothing more can be sent in here.",
            ));
        }
        if enter && good {
            let kept = self.engine.offer(
                id,
                &Best {
                    score,
                    by_hand: true,
                    answer,
                },
            )?;
            if !self.engine.joined(id) {
                self.engine.follow(id)?;
            }
            let at = seal_from(terms, round_at(terms, self.engine.now()).unwrap_or(0));
            let say = if kept {
                "Saved, and it goes out sealed. Until the round closes you can still replace it with a better one."
            } else {
                "You already have a better answer waiting."
            };
            return Ok(
                object! {"ok" => true, "sent" => kept, "score" => score, "say" => say, "picture" => picture, "seals_at" => at},
            );
        }
        Ok(object! {"ok" => good, "score" => score, "say" => say, "picture" => picture})
    }
}

fn rules(terms: &Terms) -> Vec<String> {
    let piece = popperpad_kernels::get(&terms.family).map_or("piece", Family::piece);
    let rules: Vec<&str> = match terms.play {
        Play::Sweep => vec![
            "Ask for as many patches as you like before a round opens.",
            "If too many are asked for, seats share them out evenly, one patch at a time.",
            "Every checked PIECE pays the same, whoever checks it and however fast.",
            "Send a patch late and it goes back to the others. Nothing is taken from you.",
        ],
        Play::Relay => vec![
            "Send your best answer sealed. Nobody sees it, the host included, until the round closes.",
            "Then all answers open together, and the best one moves the record.",
            "Pay is for how far the record moves. The next round starts from that answer, in the open.",
            "Sending first earns nothing extra.",
        ],
        Play::Duel => vec![
            "The claim stands until somebody settles it.",
            match terms.family.as_str() {
                "sat" => "Send a proof, or one case that breaks it. Both are checked here on your computer.",
                "proof" => "Send a proof. It is checked here on your computer, step by step.",
                _ => "Send one case that breaks it. It is checked here on your computer.",
            },
            "The first round with a valid answer wins. Two valid answers in one round share.",
        ],
        Play::Field => vec![
            "Everyone's program gets the same number of steps.",
            "What the programs are tried on is drawn after all of them are sealed.",
            "Every program is published after the round, so you can learn from the best one.",
            "We can check the answer. We can't check what help someone had.",
        ],
    };
    rules
        .into_iter()
        .map(|rule| rule.replace("PIECE", piece))
        .collect()
}

fn steps(terms: &Terms, now: u64) -> Vec<Json> {
    let n = round_at(terms, now).unwrap_or(if now < terms.clock.opens {
        0
    } else {
        terms.clock.rounds - 1
    });
    let span = window(terms, n);
    let step =
        |name: &str, from: u64, to: u64| object! {"name" => name, "from" => from, "to" => to};
    if terms.dealt() {
        let end = span.start + terms.clock.work;
        return vec![
            step("Asking for patches", span.asks_from, span.start),
            step("Checking", span.start, end),
            step("Late results", end, span.due),
        ];
    }
    let middle = if terms.drawn() {
        "The draw is made"
    } else {
        "Witnesses confirm the list"
    };
    vec![
        step("Answers go in sealed", span.start, span.close),
        step(middle, span.close, span.drop),
        step("Everyone opens", span.drop, span.due),
    ]
}
