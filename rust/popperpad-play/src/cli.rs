//! `popperpad play` opens the commons in the browser. `popperpad commons` does the same things in a terminal.

use crate::app::{open_page, App};
use crate::demo::Pond;
use crate::desk::LocalDesk;
use crate::engine::{Engine, View};
use crate::events::{broke, grouped};
use crate::node::{Node, Pace};
use crate::people;
use crate::say::{Desk, Refuse};
use clap::{Args, Subcommand};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::{object, Error, Json, Result};
use popperpad_core::json::{dumps, Layout};
use popperpad_kernels::templates;
use popperpad_net::{file, invite, open_home};
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Args)]
pub struct Home {
    /// Where this computer keeps its key and what it heard from others
    #[arg(long, value_name = "FOLDER")]
    home: Option<PathBuf>,
}

impl Home {
    fn path(&self) -> Result<PathBuf> {
        let usual = || std::env::home_dir().map(|home| home.join(".popperpad").join("commons"));
        self.home
            .clone()
            .or_else(usual)
            .ok_or_else(|| Error::value("no home folder: give one with --home"))
    }
}

/// Open the pond: help with science, play fair games and swap computer time
#[derive(Debug, Args)]
pub struct Play {
    #[command(flatten)]
    home: Home,
    /// Port of the page on this computer. Any free one if left out
    #[arg(long)]
    port: Option<u16>,
    /// Practice with made-up birds that play by the real rules on this computer only
    #[arg(long)]
    demo: bool,
    /// Print the address instead of opening a browser
    #[arg(long)]
    no_browser: bool,
}

#[derive(Debug, Subcommand)]
pub enum Commons {
    /// Pass lines on for others. Anybody can run one, and nobody has to trust it
    Relay {
        #[command(flatten)]
        home: Home,
        /// Address to listen on, like 0.0.0.0:4747
        #[arg(long)]
        listen: SocketAddr,
    },
    /// Who this computer is and what it knows
    Status(View1),
    /// The problems this computer has heard of
    Games(View1),
    /// Take part in a problem
    Join {
        #[command(flatten)]
        view: View1,
        game: String,
        /// Patches to ask for in every round
        #[arg(long, default_value_t = 4)]
        patches: u64,
    },
    /// Hand in an answer (a file with JSON) or a program for a level field. It is checked here first. Keep `play` or
    /// `run` going until the answers open
    Enter {
        #[command(flatten)]
        view: View1,
        game: String,
        file: PathBuf,
        /// Only check it, and send nothing
        #[arg(long)]
        check: bool,
    },
    /// Keep time for a problem whose host named this computer as a witness
    Watch {
        #[command(flatten)]
        view: View1,
        game: String,
        /// Stop doing so
        #[arg(long)]
        stop: bool,
    },
    /// Help without the page, for a computer without a screen: works on the problems you joined until you stop it
    Run {
        #[command(flatten)]
        home: Home,
        /// Cores to use. The saved number if left out, one on a new computer
        #[arg(long)]
        cores: Option<u64>,
        /// Also run on a computer that doesn't tell its temperature: one core, a quarter of the time
        #[arg(long)]
        gently: bool,
    },
    /// Work a problem out again from the public record: who is owed what, and who broke a rule
    Check {
        #[command(flatten)]
        view: View1,
        game: String,
    },
    /// Post a ready-made problem, or list them
    Host {
        #[command(flatten)]
        view: View1,
        /// Name of a ready-made problem, or a file with the body of a game
        what: Option<String>,
        /// Key of somebody who keeps time, three times for three people. People you know if left out
        #[arg(long = "witness", value_name = "KEY")]
        witnesses: Vec<String>,
    },
    /// A sheet of what a game owes, for settling outside PopperPad
    Payouts {
        #[command(flatten)]
        view: View1,
        game: String,
        /// Comma-separated values instead of JSON
        #[arg(long)]
        csv: bool,
    },
    /// Make a link that lets somebody know you
    Invite(View1),
    /// Accept somebody's link
    Accept {
        #[command(flatten)]
        view: View1,
        link: String,
    },
    /// Add the address of a relay
    Connect {
        #[command(flatten)]
        view: View1,
        address: String,
    },
    /// Exchange lines with the relays this computer knows, once
    Sync(View1),
    /// Write everything this computer may pass on into one file
    Export {
        #[command(flatten)]
        view: View1,
        file: PathBuf,
    },
    /// Take in a file that somebody exported
    Import {
        #[command(flatten)]
        view: View1,
        file: PathBuf,
    },
}

#[derive(Debug, Args)]
pub struct View1 {
    #[command(flatten)]
    home: Home,
    /// JSON for programs
    #[arg(long)]
    json: bool,
}

pub type Out<'a> = &'a mut dyn Write;

fn io(error: &std::io::Error) -> Error {
    Error::new("OSError", error.to_string())
}

fn line(out: Out<'_>, text: &str) -> Result<()> {
    writeln!(out, "{text}").map_err(|error| io(&error))
}

/// Runs until the terminal is closed or interrupted.
pub fn play(options: &Play, out: Out<'_>) -> Result<()> {
    let home = options.home.path()?;
    let home = if options.demo {
        home.join("practice")
    } else {
        home
    };
    if let Some(url) = crate::app::find_running(&home) {
        return line(out, &format!("PopperPad is already open: {url}"));
    }
    let (pond, node);
    let engine: Arc<Engine> = if options.demo {
        pond = Pond::open(&home)?;
        line(
            out,
            "A practice pond with made-up birds. Nothing leaves this computer.",
        )?;
        pond.mine.engine.clone()
    } else {
        node = Node::start(&home, Pace::real(), None)?;
        node.engine.clone()
    };
    let desk = Arc::new(LocalDesk::new(engine, options.demo));
    if let Err(error) = desk.resume_meeting() {
        line(
            out,
            &format!("The meeting place could not be opened: {error}"),
        )?;
    }
    let app = App::start(desk, &home, options.port)?;
    if options.no_browser {
        line(
            out,
            &format!("Open {} and type this code: {}", app.url(), app.code()),
        )?;
    } else {
        open_page(&app, &home)?;
        line(out, &format!("PopperPad is open at {}", app.url()))?;
    }
    line(
        out,
        "Press Ctrl+C to stop. Closing the page stops the helper.",
    )?;
    app.wait();
    Ok(())
}

pub fn commons(command: &Commons, out: Out<'_>) -> Result<()> {
    match command {
        Commons::Relay { home, listen } => {
            let node = Node::start(&home.path()?, Pace::real(), Some(*listen))?;
            let address = node.address().expect("a node with a listener is a relay");
            line(out, &format!("Passing lines on at http://{address}. Press Ctrl+C to stop."))?;
            loop {
                std::thread::park();
            }
        }
        Commons::Status(view) => view.show(out, |engine| {
            let heads = engine.store.heads()?;
            Ok(object! {
                "me" => engine.me(), "name" => people::name(&engine.store, &engine.me()), "people" => heads.len(),
                "games" => engine.games().len(), "relays" => engine.store.peers()?.len(),
            })
        }),
        Commons::Games(view) => view.games(out),
        Commons::Join { view, game, patches } => view.act(out, |engine| {
            let id = Ref::parse(game)?;
            engine.join(&id, *patches)?;
            Ok(object! {"joined" => id, "patches" => *patches})
        }),
        Commons::Enter { view, game, file, check } => view.act(out, |engine| {
            let raw = std::fs::read(file).map_err(|error| io(&error))?;
            // A program is text that no reader of JSON would take.
            let body = match popperpad_core::json::loads_utf8(&raw) {
                Ok(answer) => object! {"answer" => answer},
                Err(_) => object! {"source" => String::from_utf8_lossy(&raw).into_owned()},
            };
            let what = if *check { "try" } else { "enter" };
            engine.follow(&Ref::parse(game)?)?;
            engine.tick()?;
            let desk = LocalDesk::new(engine.clone(), false);
            let said = desk.post(&format!("/api/games/{game}/{what}"), &body).map_err(plain)?;
            engine.tick()?;
            Ok(said)
        }),
        Commons::Watch { view, game, stop } => view.act(out, |engine| {
            let id = Ref::parse(game)?;
            engine.watch(&id, !stop)?;
            Ok(object! {"game" => id, "keeps_time" => !stop})
        }),
        Commons::Run { home, cores, gently } => {
            let node = Node::start(&home.path()?, Pace::real(), None)?;
            node.engine.crew.change(&node.engine.store, |rules| {
                (rules.on, rules.keep_going) = (true, true);
                rules.unwatched |= *gently;
                rules.cores = cores.unwrap_or(rules.cores).clamp(1, popperpad_helper::sensors::cores());
            })?;
            help_out(&node.engine, out)
        }
        Commons::Check { view, game } => view.show(out, |engine| {
            let view = read(engine, &Ref::parse(game)?)?;
            Ok(verdict(engine, &view))
        }),
        Commons::Host { view, what: None, .. } => view.show(out, |_| {
            let rows = templates::all().into_iter().map(|item| object! {"name" => item.name, "title" => item.title});
            Ok(object! {"templates" => rows.collect::<Vec<_>>()})
        }),
        Commons::Host { view, what: Some(what), witnesses } => view.act(out, |engine| {
            let body = match templates::all().into_iter().find(|template| template.name == what) {
                Some(template) => {
                    let named = match witnesses.is_empty() {
                        true => LocalDesk::new(engine.clone(), false).witnesses()?,
                        false => witnesses.iter().map(|key| Key::parse(key)).collect::<Result<_>>()?,
                    };
                    template.body(engine.now(), &named).map_err(|error| match named.is_empty() {
                        true => Error::value(format!("{}. Invite a friend, or name somebody with --witness", error.message)),
                        false => error,
                    })?
                }
                None => {
                    let raw = std::fs::read(what).map_err(|error| io(&error))?;
                    popperpad_core::json::loads_utf8(&raw)?
                }
            };
            engine.rehearse(&body)?;
            Ok(object! {"game" => engine.host(body)?.id})
        }),
        Commons::Payouts { view, game, csv } => {
            let engine = view.engine()?;
            let read = read(&engine, &Ref::parse(game)?)?;
            if !*csv {
                return show(out, &payouts(&engine, &read), true);
            }
            line(out, "person,amount,unit,game")?;
            for (who, amount) in &read.game.owed {
                line(out, &format!("{who},{amount},{},{}", quoted(&read.facts.terms.unit), read.facts.terms.id))?;
            }
            Ok(())
        }
        Commons::Invite(view) => {
            view.act(out, |engine| Ok(object! {"link" => invite::make(&engine.store, engine.now())?}))
        }
        Commons::Accept { view, link } => view.act(out, |engine| {
            let desk = LocalDesk::new(engine.clone(), false);
            desk.post("/api/people/accept", &object! {"link" => link.as_str()}).map_err(plain)
        }),
        Commons::Connect { view, address } => view.act(out, |engine| {
            engine.store.add_peer(address, "hand", engine.now())?;
            Ok(object! {"relay" => address.as_str()})
        }),
        Commons::Sync(view) => view.act(out, |engine| {
            let report = popperpad_net::sync::Sync::new(engine.store.clone()).once(engine.now())?;
            engine.tick()?;
            Ok(object! {"answered" => report.answered, "lines" => report.added, "files" => report.blobs})
        }),
        Commons::Export { view, file } => view.show(out, |engine| {
            let lines = file::export_file(&engine.store, file)?;
            Ok(object! {"lines" => lines, "file" => file.display().to_string()})
        }),
        Commons::Import { view, file } => view.act(out, |engine| {
            let taken = file::import_file(&engine.store, file, engine.now())?;
            engine.tick()?;
            Ok(object! {"lines" => taken.lines, "files" => taken.blobs, "refused" => taken.refused})
        }),
    }
}

/// Say what the helper does whenever that changes, for as long as the terminal is open.
fn help_out(engine: &Engine, out: Out<'_>) -> Result<()> {
    let look = engine.crew.look();
    for sentence in &look.protections {
        line(out, sentence)?;
    }
    if let Some(missing) = look.cannot {
        let hint = if missing.unwatched_helps() {
            " Add --gently to help anyway."
        } else {
            ""
        };
        line(out, &format!("{}{hint}", missing.say()))?;
    }
    if !engine
        .followed()
        .iter()
        .any(|known| engine.joined(&known.terms.id))
    {
        line(out, "You have not joined a problem yet. See `popperpad commons games` and `popperpad commons join`.")?;
    }
    line(out, "Press Ctrl+C to stop.")?;
    let (mut seen, mut last) = (0, String::new());
    loop {
        let look = engine.crew.look();
        let jobs: Vec<&str> = look.jobs.iter().map(|job| job.title.as_str()).collect();
        let mut now = look.state.name().to_owned();
        for part in look.state.why.as_deref().into_iter().chain(jobs) {
            now = format!("{now}. {part}");
        }
        let news = engine
            .events
            .latest(1)
            .first()
            .map(|event| event.text.clone())
            .unwrap_or_default();
        let now = format!("{now}\n{news}");
        if now != last {
            line(out, now.trim_end())?;
            last = now;
        }
        seen = engine.wait(seen, Duration::from_secs(5));
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// A text for a cell of comma-separated values. A leading sign could make a spreadsheet run it as a formula.
fn quoted(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!(
        "\"{guard}{}\"",
        text.replace('"', "\"\"").replace('\n', " ")
    )
}

fn plain(refuse: Refuse) -> Error {
    Error::value(refuse.say)
}

/// A game read in full from what is on this computer.
fn read(engine: &Engine, id: &Ref) -> Result<Arc<View>> {
    engine.follow(id)?;
    engine.tick()?;
    engine
        .game(id)
        .and_then(|known| known.view.clone())
        .ok_or_else(|| Error::value("this game can't be read yet"))
}

fn verdict(engine: &Engine, view: &View) -> Json {
    let name = |who| people::name(&engine.store, who);
    let owed = view
        .game
        .owed
        .iter()
        .map(|(who, amount)| object! {"who" => *who, "name" => name(who), "amount" => *amount});
    let faults = view.game.faults.iter().map(|fault| {
        object! {
            "who" => fault.who, "name" => name(&fault.who), "what" => broke(fault.what), "round" => fault.round,
            "lines" => fault.lines.clone(), "ends_the_game" => fault.what.stops(),
        }
    });
    object! {
        "game" => view.facts.terms.id, "title" => view.facts.terms.title.as_str(), "unit" => view.facts.terms.unit.as_str(),
        "rounds_settled" => view.game.rounds.iter().filter(|round| round.settle.is_some()).count(),
        "owed" => owed.collect::<Vec<_>>(), "faults" => faults.collect::<Vec<_>>(), "stopped" => view.game.halted,
        "complete" => view.game.needs.is_empty(),
    }
}

/// What a host pays outside PopperPad, with the lines that prove each amount.
fn payouts(engine: &Engine, view: &View) -> Json {
    let settles: Vec<Ref> = view.facts.host.values().map(|said| said.mark.id).collect();
    let paid = view
        .game
        .owed
        .iter()
        .map(|(who, amount)| object! {"to" => *who, "amount" => *amount});
    let body = object! {
        "schema" => "popperpad/commons/payouts/1", "game" => view.facts.terms.id, "host" => view.facts.terms.host,
        "unit" => view.facts.terms.unit.as_str(), "paid" => paid.collect::<Vec<_>>(), "pages" => settles,
        "stopped" => view.game.halted, "read_by" => engine.me(),
    };
    let raw = popperpad_commons::value::encode(&body).expect("whole numbers and texts");
    object! {"sheet" => body, "signature" => hex::encode(engine.store.me().sign(&raw))}
}

/// A short time for one-off commands: enough to read what is here, without waiting for others.
const ONE_LOOK: Duration = Duration::from_secs(30);

impl View1 {
    fn engine(&self) -> Result<Arc<Engine>> {
        let store = Arc::new(open_home(&self.home.path()?)?);
        let crew = crate::crew::Crew::new(&store)?;
        let engine = Arc::new(Engine::new(store, crate::clock::Clock::real(), crew)?);
        engine.crew.page(false);
        let began = Instant::now();
        engine.tick()?;
        debug_assert!(
            began.elapsed() < ONE_LOOK,
            "reading what is on the disk is quick"
        );
        Ok(engine)
    }

    /// The same for commands that change something, which only one program at a time may do.
    fn act(&self, out: Out<'_>, make: impl FnOnce(&Arc<Engine>) -> Result<Json>) -> Result<()> {
        let engine = self.engine()?;
        if !engine.acts() {
            return Err(Error::value(
                "PopperPad is open with this folder. Do it on its page, or close it first",
            ));
        }
        show(out, &make(&engine)?, self.json)
    }

    fn show(&self, out: Out<'_>, make: impl FnOnce(&Arc<Engine>) -> Result<Json>) -> Result<()> {
        show(out, &make(&self.engine()?)?, self.json)
    }

    fn games(&self, out: Out<'_>) -> Result<()> {
        let list = LocalDesk::new(self.engine()?, false)
            .get("/api/games", &[])
            .map_err(plain)?;
        if self.json {
            return show(out, &list, true);
        }
        let games = list
            .get("games")
            .and_then(Json::as_array)
            .unwrap_or_default();
        if games.is_empty() {
            return line(
                out,
                "No problems yet. Connect to a relay, accept an invitation, or post one yourself.",
            );
        }
        for game in games {
            let text = |name: &str| game.get(name).map_or_else(String::new, scalar);
            let host = game
                .get("host")
                .and_then(|host| host.get("name"))
                .map_or_else(String::new, scalar);
            let mine = if game.get("joined") == Some(&Json::Bool(true)) {
                ", joined"
            } else {
                ""
            };
            line(
                out,
                &format!(
                    "{}\n  {}, {}{mine}. From {host}. {}.",
                    text("title"),
                    text("play"),
                    text("state"),
                    text("pay_text")
                ),
            )?;
            line(out, &format!("  {}", text("ref")))?;
        }
        Ok(())
    }
}

fn show(out: Out<'_>, value: &Json, json: bool) -> Result<()> {
    if json {
        return line(out, &dumps(value, Layout::Canonical)?);
    }
    let mut text = String::new();
    write_plain(&mut text, value, 0);
    out.write_all(text.as_bytes()).map_err(|error| io(&error))
}

/// Indented lines that a person can read. Control characters from strangers never reach the terminal.
fn write_plain(text: &mut String, value: &Json, depth: usize) {
    let pad = "  ".repeat(depth);
    match value {
        Json::Object(map) => {
            for (key, item) in map {
                match item {
                    Json::Object(inner) if !inner.is_empty() => {
                        text.push_str(&format!("{pad}{key}:\n"));
                        write_plain(text, item, depth + 1);
                    }
                    Json::Array(items) if !items.is_empty() => {
                        text.push_str(&format!("{pad}{key}:\n"));
                        write_plain(text, item, depth + 1);
                    }
                    _ => text.push_str(&format!("{pad}{key}: {}\n", scalar(item))),
                }
            }
        }
        Json::Array(items) => {
            for item in items {
                match item {
                    Json::Object(_) => {
                        text.push_str(&format!("{pad}-\n"));
                        write_plain(text, item, depth + 1);
                    }
                    _ => text.push_str(&format!("{pad}- {}\n", scalar(item))),
                }
            }
        }
        _ => text.push_str(&format!("{pad}{}\n", scalar(value))),
    }
}

fn scalar(value: &Json) -> String {
    match value {
        Json::Null => "none".into(),
        Json::Bool(yes) => if *yes { "yes" } else { "no" }.into(),
        Json::Int(number) => value.as_u64().map_or_else(|| number.to_string(), grouped),
        Json::Str(words) => words
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect(),
        Json::Array(_) | Json::Object(_) => "none".into(),
        Json::Float(number) => number.to_string(),
    }
}
