//! Which jobs the helper gets, and what becomes of their answers.
//!
//! The helper only ever proposes. Every answer is checked here again before it is published, so a broken or tampered
//! search can waste time but not say anything wrong in the owner's name.

use crate::engine::{best_answer, lock, Best, Engine, View};
use crate::events::Event;
use popperpad_commons::name::Ref;
use popperpad_commons::plan::{self, Task};
use popperpad_commons::rounds::World;
use popperpad_commons::terms::Terms;
use popperpad_commons::value::encode;
use popperpad_commons::{object, Json, Result};
use popperpad_core::json::loads;
use popperpad_helper::policy::{decide, unable, Hold, Rules, Situation, State, Unable};
use popperpad_helper::sensors::{second_of_day, sensors, Sensors};
use popperpad_helper::worker::{End, Job, Limits, Note, Report, Workers};
use popperpad_kernels::read_answer;
use popperpad_net::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// Work that would end closer to its deadline than this is not started: it would only be thrown away.
const LAST_CALL: u64 = 5;
/// Seconds of processor time after which a job is ended. A search that found nothing in a day is started afresh.
const LONGEST: u64 = 86_400;
/// One job may use this much memory. Every search in the kernels stays far below it.
const MEMORY: u64 = 512 << 20;
/// Seconds for which a held job keeps its place and its memory: somebody who closed the page by mistake opens it again
/// within minutes.
const LONGEST_PAUSE: u64 = 600;
/// A core that is busy draws about this much more than an idle one, in an ordinary laptop or desktop.
const WATTS_PER_CORE: u64 = 15;

/// What a running job is for.
#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    Shard(Task),
    /// Looking for a better answer in a game with sealed answers, until its round closes.
    Record {
        game: Ref,
        until: u64,
    },
    /// Help that somebody asked this person for.
    Order(Ref),
}

#[derive(Debug, Clone)]
pub struct Running {
    pub purpose: Purpose,
    pub title: String,
    pub done: u64,
    pub total: u64,
    /// The best answer so far that passed our own check.
    pub best: Option<(u64, Vec<u8>)>,
}

struct Inside {
    rules: Rules,
    state: State,
    sensors: Sensors,
    jobs: BTreeMap<String, Running>,
    page_open: bool,
    /// Whether there was something to start at the last turn.
    more: bool,
    /// Searches that ended without a better answer: game -> the round they were for.
    fruitless: BTreeMap<Ref, u64>,
    /// Answers that were found and are not published yet, by the name of their job.
    found: BTreeMap<String, (Purpose, Vec<u8>)>,
    /// Dealt work and requests whose search came to its end without a whole answer. It would find nothing again.
    spent: BTreeSet<String>,
    /// Seconds of work before this start.
    seconds: u64,
    closed: bool,
    /// Since when nothing may run.
    idle: Option<u64>,
    workers: Workers,
}

/// Everything is under one lock, and nothing outside this file is called while it is held.
pub struct Crew(Mutex<Inside>);

/// What the page shows about the helper.
pub struct Look {
    pub rules: Rules,
    pub state: State,
    pub sensors: Sensors,
    /// Why this computer cannot run jobs at all.
    pub cannot: Option<Unable>,
    pub protections: Vec<String>,
    pub jobs: Vec<Running>,
}

/// Something a helper could do now, best first.
struct Choice {
    id: String,
    purpose: Purpose,
    title: String,
    job: Job,
}

impl Inside {
    /// Stop searches for records until at most `most` jobs are left.
    fn keep_dealt(&mut self, most: usize) {
        let records = self
            .jobs
            .iter()
            .filter(|(_, job)| matches!(job.purpose, Purpose::Record { .. }))
            .map(|(id, _)| id.clone())
            .take(self.jobs.len().saturating_sub(most))
            .collect::<Vec<_>>();
        for id in records {
            self.workers.stop(&id);
            self.jobs.remove(&id);
        }
    }

    /// Stop all but `most` jobs, searches for records first. Dealt work is started again later if there is still time.
    fn keep(&mut self, most: usize) {
        let record = |job: &Running| matches!(job.purpose, Purpose::Record { .. });
        let mut ids: Vec<(bool, String)> = self
            .jobs
            .iter()
            .map(|(id, job)| (record(job), id.clone()))
            .collect();
        ids.sort_unstable();
        for (_, id) in ids.into_iter().skip(most) {
            self.workers.stop(&id);
            self.jobs.remove(&id);
        }
    }
}

impl Crew {
    pub fn new(store: &Store) -> Result<Self> {
        let saved = store.setting("helper")?.and_then(|text| loads(&text).ok());
        let rules = saved
            .and_then(|value| Rules::read(&value).ok())
            .unwrap_or_default();
        let seconds = store
            .setting("seconds")?
            .and_then(|text| text.parse::<u64>().ok())
            .unwrap_or(0);
        let inside = Inside {
            rules,
            state: State::default(),
            sensors: sensors(),
            jobs: BTreeMap::new(),
            page_open: false,
            more: false,
            fruitless: BTreeMap::new(),
            found: BTreeMap::new(),
            spent: BTreeSet::new(),
            seconds,
            closed: false,
            idle: None,
            workers: Workers::new(),
        };
        Ok(Self(Mutex::new(inside)))
    }

    pub fn change(&self, store: &Store, edit: impl FnOnce(&mut Rules)) -> Result<()> {
        let text = {
            let mut inside = lock(&self.0);
            edit(&mut inside.rules);
            if !inside.rules.on || inside.rules.paused_until.is_some() {
                inside.workers.pause(); // at once, and the next look decides what else to do
            }
            encode(&inside.rules.json())?
        };
        store.set_setting(
            "helper",
            Some(&String::from_utf8(text).expect("JSON is text")),
        )
    }

    /// The helper stops with the page unless its owner chose otherwise.
    pub fn page(&self, open: bool) {
        let mut inside = lock(&self.0);
        inside.page_open = open;
        if !open && !inside.rules.keep_going {
            inside.workers.pause();
        }
    }

    #[must_use]
    pub fn look(&self) -> Look {
        let mut inside = lock(&self.0);
        Look {
            rules: inside.rules.clone(),
            state: inside.state.clone(),
            sensors: inside.sensors,
            cannot: unable(&inside.rules, &inside.sensors),
            protections: inside.workers.protections(),
            jobs: inside.jobs.values().cloned().collect(),
        }
    }

    /// Seconds of work so far and what they cost, in watt-hours.
    #[must_use]
    pub fn effort(&self) -> (u64, u64) {
        let mut inside = lock(&self.0);
        let seconds = inside.seconds + inside.workers.spent().as_secs();
        (seconds, seconds * WATTS_PER_CORE / 3_600)
    }

    pub fn close(&self) {
        let mut inside = lock(&self.0);
        inside.closed = true;
        inside.workers.close();
    }

    /// Decide whether the helper may run now, and make it so. This has a thread of its own, because stopping must never
    /// wait for anything else that this program does.
    pub fn mind(&self, now: u64, online: bool) {
        let mut inside = lock(&self.0);
        if inside.closed {
            return;
        }
        inside.sensors = sensors();
        let situation = Situation {
            now,
            second_of_day: second_of_day(now),
            page_open: inside.page_open,
            has_job: inside.more || !inside.jobs.is_empty(),
            online,
        };
        inside.state = decide(&inside.rules, &inside.sensors, &situation, &inside.state);
        let (cores, share) = inside.rules.allowed(&inside.sensors);
        inside.workers.share(share);
        if inside.state.may_run {
            inside.workers.resume();
            inside.idle = None;
        } else {
            inside.workers.pause();
        }
        // A paused job keeps its memory. That is fine for a few minutes, unless somebody else needs it now.
        let may_run = inside.state.may_run;
        let idle = now.saturating_sub(*inside.idle.get_or_insert(now));
        let long = !may_run && (idle >= LONGEST_PAUSE || !inside.rules.on);
        if long || inside.state.hold == Some(Hold::Memory) {
            inside.keep(0);
        } else {
            inside.keep(usize::try_from(cores).unwrap_or(1));
        }
    }

    /// One turn: take in what the helper found, and give it something to do if it may run.
    pub fn turn(&self, engine: &Engine) -> Result<()> {
        let choices = self.choices(engine);
        lock(&self.0).more = !choices.is_empty();
        self.mind(engine.now(), engine.online());
        let notes = lock(&self.0).workers.poll();
        // Trouble with one job must not lose the news of another.
        let mut done = self.hand_in(engine);
        for note in notes {
            let heard = self.hear(engine, note);
            done = done.and(heard);
        }
        done.and(self.drop_stale(engine))?;
        self.fill(&choices)
    }

    /// Give up jobs whose time is over. The best answer of a record search is kept as it is found.
    fn drop_stale(&self, engine: &Engine) -> Result<()> {
        let now = engine.now();
        let stale: Vec<String> = lock(&self.0)
            .jobs
            .iter()
            .filter(|(_, job)| match &job.purpose {
                Purpose::Shard(task) => now >= task.due,
                Purpose::Record { game, until } => now >= *until || !engine.joined(game),
                Purpose::Order(order) => !engine.wants_order(order),
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.finish(engine, &id)?;
        }
        Ok(())
    }

    fn fill(&self, choices: &[Choice]) -> Result<()> {
        let mut inside = lock(&self.0);
        if inside.closed || !inside.state.may_run {
            return Ok(());
        }
        let (cores, share) = inside.rules.allowed(&inside.sensors);
        let cores = usize::try_from(cores).unwrap_or(1);
        for choice in choices {
            let known =
                inside.jobs.contains_key(&choice.id) || inside.found.contains_key(&choice.id);
            if known || inside.spent.contains(&choice.id) {
                continue;
            }
            if inside.jobs.len() >= cores {
                // Somebody waits for dealt work, and a search for a record goes on from its best answer later.
                if matches!(choice.purpose, Purpose::Record { .. }) {
                    break;
                }
                inside.keep_dealt(cores - 1);
                if inside.jobs.len() >= cores {
                    break;
                }
            }
            inside.workers.start(
                choice.job.clone(),
                Limits {
                    cpu_seconds: LONGEST,
                    memory: MEMORY,
                    share,
                },
            )?;
            let running = Running {
                purpose: choice.purpose.clone(),
                title: choice.title.clone(),
                done: 0,
                total: 0,
                best: None,
            };
            inside.jobs.insert(choice.id.clone(), running);
        }
        Ok(())
    }

    fn hear(&self, engine: &Engine, note: Note) -> Result<()> {
        let id = note.id.clone();
        let progress = |done, total| {
            if let Some(job) = lock(&self.0).jobs.get_mut(&id) {
                (job.done, job.total) = (done, total);
            }
        };
        match note.report {
            Report::Progress { done, total } => {
                progress(done, total);
                Ok(())
            }
            Report::Answer {
                done,
                total,
                answer,
                ..
            } => {
                progress(done, total);
                self.weigh(engine, &id, answer)
            }
            Report::Ended(end) => {
                if !matches!(end, End::Over | End::Time) {
                    engine.trouble(&popperpad_commons::Error::value(format!(
                        "a search stopped: {}",
                        end.say()
                    )));
                }
                if end == End::Over && !id.starts_with("record ") {
                    lock(&self.0).spent.insert(id.clone());
                }
                self.finish(engine, &id)
            }
        }
    }

    /// Check an answer from the helper and keep it if it is better than what is here.
    fn weigh(&self, engine: &Engine, id: &str, raw: Vec<u8>) -> Result<()> {
        let Some(purpose) = lock(&self.0).jobs.get(id).map(|job| job.purpose.clone()) else {
            return Ok(());
        };
        let score = match &purpose {
            Purpose::Shard(task) => engine
                .game(&task.game)
                .map(|known| engine.score(&known.terms, Some(task.shard), &raw, None)),
            Purpose::Record { game, .. } => engine
                .game(game)
                .map(|known| popperpad_kernels::score(&known.terms, None, &raw, None)),
            Purpose::Order(order) => Some(engine.check_order(order, &raw)),
        };
        let score = match score {
            Some(Ok(score)) if score > 0 => score,
            Some(Err(_)) => {
                let text =
                    "The answer our tool gave didn't pass our own check, so we threw it away."
                        .to_owned();
                let event = Event {
                    at: engine.now(),
                    kind: "trouble".into(),
                    text,
                    about: None,
                    big: false,
                };
                return engine.events.tell(&engine.store, event);
            }
            _ => return Ok(()),
        };
        if let Purpose::Record { game, .. } = &purpose {
            let answer = read_answer(&raw)?;
            engine.offer(
                game,
                &Best {
                    score,
                    by_hand: false,
                    answer,
                },
            )?;
        }
        let whole = {
            let mut inside = lock(&self.0);
            let Some(job) = inside.jobs.get_mut(id) else {
                return Ok(());
            };
            if job.best.as_ref().is_none_or(|(old, _)| score > *old) {
                job.best = Some((score, raw));
            }
            match &purpose {
                Purpose::Shard(task) => engine
                    .game(&task.game)
                    .is_some_and(|known| score >= known.terms.size),
                Purpose::Order(_) => true,
                Purpose::Record { .. } => false,
            }
        };
        if whole {
            self.finish(engine, id)
        } else {
            Ok(())
        }
    }

    /// Stop a job and publish what it found.
    fn finish(&self, engine: &Engine, id: &str) -> Result<()> {
        let job = {
            let mut inside = lock(&self.0);
            inside.workers.stop(id);
            inside.jobs.remove(id)
        };
        engine
            .store
            .set_setting("seconds", Some(&self.effort().0.to_string()))?;
        let Some(job) = job else { return Ok(()) };
        match (job.purpose, job.best) {
            (Purpose::Record { game, until }, _) => {
                lock(&self.0).fruitless.insert(game, until);
                Ok(())
            }
            (purpose, Some((_, raw))) => {
                lock(&self.0).found.insert(id.to_owned(), (purpose, raw));
                self.hand_in(engine)
            }
            _ => Ok(()),
        }
    }

    /// Publish answers that were found. What cannot be written right now, because the disk is full or the clock is
    /// wrong, waits here for the next turn, and nobody searches for it again.
    fn hand_in(&self, engine: &Engine) -> Result<()> {
        if !engine.steady(engine.now()) {
            return Ok(());
        }
        let found: Vec<(String, (Purpose, Vec<u8>))> = {
            let inside = lock(&self.0);
            let rows = inside.found.iter();
            rows.map(|(id, what)| (id.clone(), what.clone())).collect()
        };
        let mut done = Ok(());
        for (id, (purpose, raw)) in found {
            let said = match purpose {
                Purpose::Shard(task) if engine.now() < task.due => {
                    let body = object! {
                        "game" => task.game, "round" => task.round, "shard" => task.shard, "answer" => Ref::of(&raw),
                    };
                    engine.say("result", body, &[raw], &[]).map(|_| ())
                }
                Purpose::Order(order) if engine.wants_order(&order) => {
                    engine.deliver(&order, Some(raw), None)
                }
                _ => Ok(()), // nobody needs it any more
            };
            if said.is_ok() {
                // The game is read again a moment later. Until then the same work still looks open.
                let mut inside = lock(&self.0);
                inside.found.remove(&id);
                inside.spent.insert(id);
            }
            done = done.and(said);
        }
        done
    }

    // --- choosing ---------------------------------------------------------------------------------------------------

    /// Everything that could be worked on, soonest deadline first. Searches for records fill the time that is left.
    fn choices(&self, engine: &Engine) -> Vec<Choice> {
        let (now, me) = (engine.now(), engine.me());
        let mut dealt: Vec<(u64, Choice)> = Vec::new();
        let mut open: Vec<Choice> = Vec::new();
        for known in engine.games() {
            let (Some(view), true) = (&known.view, engine.joined(&known.terms.id)) else {
                continue;
            };
            let Ok(family) = popperpad_kernels::admit(&known.terms) else {
                continue;
            };
            let terms = &known.terms;
            for task in plan::work(&view.facts, &view.game, me, now) {
                if task.due <= now + LAST_CALL {
                    continue;
                }
                let id = format!("shard {} {} {}", task.game, task.round, task.shard);
                let title = family.describe(&terms.params, Some(task.shard));
                let job = job(
                    &id,
                    terms,
                    Some(task.shard),
                    None,
                    task.shard ^ u64::from(me.0[0]),
                );
                dealt.push((
                    task.due,
                    Choice {
                        id,
                        purpose: Purpose::Shard(task),
                        title,
                        job,
                    },
                ));
            }
            open.extend(self.record_choice(engine, terms, view));
        }
        dealt.extend(engine.order_choices(now).into_iter().map(
            |(due, order, family, params, shard)| {
                let id = format!("order {order}");
                let title = popperpad_kernels::get(&family)
                    .map_or_else(String::new, |kernel| kernel.describe(&params, shard));
                let seed = u64::from_be_bytes(order.0[..8].try_into().expect("8 bytes"));
                let job = Job {
                    id: id.clone(),
                    family,
                    params,
                    shard,
                    start: None,
                    seed,
                };
                (
                    due,
                    Choice {
                        id,
                        purpose: Purpose::Order(order),
                        title,
                        job,
                    },
                )
            },
        ));
        dealt.sort_by_key(|(due, _)| *due);
        dealt
            .into_iter()
            .map(|(_, choice)| choice)
            .chain(open)
            .collect()
    }

    fn record_choice(&self, engine: &Engine, terms: &Terms, view: &View) -> Option<Choice> {
        // A program for a level field has to be written by somebody, so there is nothing to search for.
        if terms.dealt() || terms.drawn() || view.game.halted {
            return None;
        }
        let round = plan::sealing(&view.facts, &view.game, engine.me(), engine.now())?;
        let until = crate::engine::seal_from(terms, round);
        let done = lock(&self.0).fruitless.get(&terms.id) == Some(&until);
        let over = view
            .game
            .history
            .record
            .is_some_and(|record| engine.goal(terms) <= record);
        if done || over || engine.now() + LAST_CALL >= until {
            return None;
        }
        let family = popperpad_kernels::admit(terms).ok()?;
        // From whichever is better: what this computer has, or the best answer in public.
        let own = engine
            .best(&terms.id)
            .filter(|best| best.score > engine.record(view));
        let start = own
            .map(|best| best.answer)
            .or_else(|| published(engine, view));
        let id = format!("record {} {round}", terms.id);
        // Every computer searches from its own seed, so that many of them do not do the same work.
        let mine = engine
            .store
            .me()
            .private(&format!("search {} {round}", terms.id));
        let job = job(
            &id,
            terms,
            None,
            start,
            u64::from_be_bytes(mine[..8].try_into().expect("8 bytes")),
        );
        let title = family.describe(&terms.params, None);
        Some(Choice {
            id,
            purpose: Purpose::Record {
                game: terms.id,
                until,
            },
            title,
            job,
        })
    }
}

/// The best answer that was opened so far. Everybody goes on from it.
pub fn published(engine: &Engine, view: &View) -> Option<Json> {
    let (_, _, name) = best_answer(view)?;
    read_answer(&engine.blob(&name)?).ok()
}

fn job(id: &str, terms: &Terms, shard: Option<u64>, start: Option<Json>, seed: u64) -> Job {
    let (family, params) = (terms.family.clone(), terms.params.clone());
    Job {
        id: id.to_owned(),
        family,
        params,
        shard,
        start,
        seed,
    }
}
