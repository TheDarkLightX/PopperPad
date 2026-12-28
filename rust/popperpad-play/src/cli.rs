//! `popperpad play` opens the commons in the browser. `popperpad commons` does the same things in a terminal.

use crate::app::{open_page, open_running, App};
use crate::clock::Clock;
use crate::counter;
use crate::crew::Crew;
use crate::demo::Pond;
use crate::desk::meet::here;
use crate::desk::LocalDesk;
use crate::engine::{is_open, Engine};
use crate::events::grouped;
use crate::node::{Node, Pace};
use crate::people;
use crate::say::{Desk, Refuse};
use clap::{Args, Subcommand};
use popperpad_commons::{object, Error, Json, Result};
use popperpad_core::json::{dumps, loads, loads_utf8, Layout};
use popperpad_kernels::{proof, templates};
use popperpad_net::address::Address;
use popperpad_net::{file, open_home};
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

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
        /// Where others reach it, like http://lake.example:4747. It goes into your invitations. The address in your own
        /// network if left out
        #[arg(long)]
        address: Option<String>,
    },
    /// Who this computer is and what it knows
    Status(View1),
    /// The problems this computer has heard of
    Games(View1),
    /// Everything about one problem: its settings, the rules, the record, and when what is due
    Show {
        #[command(flatten)]
        view: View1,
        game: String,
    },
    /// Take part in a problem
    Join {
        #[command(flatten)]
        view: View1,
        game: String,
        /// Patches to ask for in every round
        #[arg(long, default_value_t = 4)]
        patches: u64,
    },
    /// Take no new work from a problem. What was dealt already is still finished
    Leave {
        #[command(flatten)]
        view: View1,
        game: String,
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
    /// Search the library of theorems that proofs may use: a name, names with stars like '*imp*', or symbols that stand
    /// together like '( ? -> ? )', where ? is anything
    Theorems {
        query: String,
        #[arg(long, default_value_t = 20)]
        most: usize,
        /// JSON for programs
        #[arg(long)]
        json: bool,
    },
    /// Anything else that the page can do, for agents: `api /api/swaps`, or `api /api/swaps/ask '{"…": …}'` to change
    /// something
    Api {
        #[command(flatten)]
        view: View1,
        path: String,
        /// JSON to send, or @FILE. Without it the path is only read
        body: Option<String>,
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
    // Only a new code or a new page gets in, so an address alone would lead to a locked door.
    if let Some(running) = open_running(&home) {
        line(out, "PopperPad is already open.")?;
        return line(
            out,
            &format!(
                "If no page appeared, open {} and type this code: {}",
                running.url, running.code
            ),
        );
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
    counter::open(&desk)?;
    let app = App::start(desk.clone(), &home, options.port)?;
    // Some browsers cannot read the file that lets them in, and a computer may have no browser at all.
    let opened = !options.no_browser && open_page(&app, &home).is_ok();
    let when = if opened {
        "If no page appeared, open"
    } else {
        "Open"
    };
    line(
        out,
        &format!("{when} {} and type this code: {}", app.url(), app.code()),
    )?;
    line(
        out,
        "Press Ctrl+C to stop. Closing the page stops the helper.",
    )?;
    app.wait();
    Ok(())
}

pub fn commons(command: &Commons, out: Out<'_>) -> Result<()> {
    match command {
        Commons::Relay { home, listen, address } => relay(home, *listen, address.as_deref(), out),
        Commons::Status(view) => view.show(out, |engine| {
            let heads = engine.store.heads()?;
            Ok(object! {
                "me" => engine.me(), "name" => people::name(&engine.store, &engine.me()), "people" => heads.len(),
                "games" => engine.games().len(), "relays" => engine.store.peers()?.len(),
            })
        }),
        Commons::Games(view) => view.games(out),
        Commons::Show { view, game } => view.act(out, "show", &object! {"game" => game.as_str()}),
        Commons::Join { view, game, patches } => {
            view.act(out, "join", &object! {"game" => game.as_str(), "patches" => *patches})
        }
        Commons::Leave { view, game } => view.act(out, "leave", &object! {"game" => game.as_str()}),
        Commons::Enter { view, game, file, check } => {
            let raw = std::fs::read(file).map_err(|error| io(&error))?;
            // A program is text that no reader of JSON would take.
            let answer = match loads_utf8(&raw) {
                Ok(answer) => object! {"answer" => answer},
                Err(_) => object! {"source" => String::from_utf8_lossy(&raw).into_owned()},
            };
            let what = if *check { "try" } else { "enter" };
            view.act(out, what, &object! {"game" => game.as_str(), "answer" => answer})
        }
        Commons::Watch { view, game, stop } => {
            view.act(out, "watch", &object! {"game" => game.as_str(), "yes" => !stop})
        }
        Commons::Theorems { query, most, json } => theorems(query, *most, *json, out),
        Commons::Api { view, path, body: None } => view.act(out, "get", &object! {"path" => path.as_str()}),
        Commons::Api { view, path, body: Some(body) } => {
            let sent = match body.strip_prefix('@') {
                Some(file) => loads_utf8(&std::fs::read(file).map_err(|error| io(&error))?)?,
                None => loads(body)?,
            };
            view.act(out, "post", &object! {"path" => path.as_str(), "body" => sent})
        }
        Commons::Run { home, cores, gently } => {
            let node = Node::start(&home.path()?, Pace::real(), None)?;
            node.engine.crew.change(&node.engine.store, |rules| {
                (rules.on, rules.keep_going) = (true, true);
                rules.unwatched |= *gently;
                rules.cores = cores.unwrap_or(rules.cores).clamp(1, popperpad_helper::sensors::cores());
            })?;
            let desk = Arc::new(LocalDesk::new(node.engine.clone(), false));
            counter::open(&desk)?;
            help_out(&node.engine, out)
        }
        Commons::Check { view, game } => view.act(out, "check", &object! {"game" => game.as_str()}),
        Commons::Host { view, what: None, .. } => view.show(out, |_| {
            let rows = templates::all().into_iter().map(|item| object! {"name" => item.name, "title" => item.title});
            Ok(object! {"templates" => rows.collect::<Vec<_>>()})
        }),
        Commons::Host { view, what: Some(what), witnesses } => {
            let body = if templates::all().iter().any(|template| template.name == what) {
                object! {"name" => what.as_str(), "witnesses" => witnesses.clone()}
            } else {
                object! {"body" => loads_utf8(&std::fs::read(what).map_err(|error| io(&error))?)?}
            };
            view.act(out, "host", &body)
        }
        Commons::Payouts { view, game, csv } => {
            let found = view.ask("payouts", &object! {"game" => game.as_str()})?;
            if *csv { table(out, &found) } else { show(out, &found, true) }
        }
        Commons::Invite(view) => view.act(out, "invite", &Json::Null),
        Commons::Accept { view, link } => view.act(out, "accept", &object! {"link" => link.as_str()}),
        Commons::Connect { view, address } => view.act(out, "connect", &object! {"address" => address.as_str()}),
        Commons::Sync(view) => view.act(out, "sync", &Json::Null),
        Commons::Export { view, file } => view.show(out, |engine| {
            let lines = file::export_file(&engine.store, file)?;
            Ok(object! {"lines" => lines, "file" => file.display().to_string()})
        }),
        Commons::Import { view, file } => {
            // The program that takes it in may run in another folder.
            let file = std::fs::canonicalize(file).map_err(|error| io(&error))?;
            view.act(out, "import", &object! {"file" => file.display().to_string()})
        }
    }
}

/// Statements that a proof may use.
fn theorems(query: &str, most: usize, json: bool, out: Out<'_>) -> Result<()> {
    let found = proof::lookup(None, query, most)?;
    if json {
        let rows = found.into_iter().map(|one| {
            object! {"name" => one.name, "kind" => one.kind, "text" => one.text, "needs" => one.needs}
        });
        return show(out, &Json::Array(rows.collect()), true);
    }
    if found.is_empty() {
        return line(out, "Nothing in the library looks like this.");
    }
    for one in found {
        line(out, one.text.trim())?;
        line(
            out,
            &format!("  a {}, needs {}", one.kind, one.needs.join(", ")),
        )?;
    }
    Ok(())
}

/// Pass lines on until the terminal is closed.
fn relay(home: &Home, listen: SocketAddr, address: Option<&str>, out: Out<'_>) -> Result<()> {
    let node = Node::start(&home.path()?, Pace::real(), Some(listen))?;
    let bound = node.address().expect("a node with a listener is a relay");
    let own: Option<Address> = match address {
        Some(address) => Some(address.parse()?),
        None if bound.ip().is_unspecified() => here(bound.port()),
        None => format!("http://{bound}").parse().ok(),
    };
    // A restored or copied folder may not write yet. It can pass lines on all the same, and that is how it hears more.
    let announced =
        popperpad_net::sync::announce(&node.engine.store, own.as_ref(), node.engine.now());
    if let Err(error) = &announced {
        line(
            out,
            &format!("Your address is not in your invitations yet: {error}"),
        )?;
    }
    line(
        out,
        &format!("Passing lines on at http://{bound}. Press Ctrl+C to stop."),
    )?;
    if let Some(own) = own.filter(|_| announced.is_ok()) {
        line(
            out,
            &format!("Your invitations tell people to meet at {own}."),
        )?;
    }
    let desk = Arc::new(LocalDesk::new(node.engine.clone(), false));
    counter::open(&desk)?;
    loop {
        std::thread::park();
    }
}

/// What a game owes as comma-separated values.
fn table(out: Out<'_>, payouts: &Json) -> Result<()> {
    line(out, "person,amount,unit,game")?;
    let sheet = payouts.get("sheet");
    let text = |name: &str| {
        sheet
            .and_then(|sheet| sheet.get(name))
            .map_or_else(String::new, scalar)
    };
    let paid = sheet
        .and_then(|sheet| sheet.get("paid"))
        .and_then(Json::as_array);
    for row in paid.unwrap_or_default() {
        let cell = |name: &str| row.get(name).map_or_else(String::new, scalar);
        line(
            out,
            &format!(
                "{},{},{},{}",
                cell("to"),
                cell("amount"),
                quoted(&text("unit")),
                text("game")
            ),
        )?;
    }
    Ok(())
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

impl View1 {
    /// An engine that looks and writes nothing.
    fn reader(&self) -> Result<Arc<Engine>> {
        let store = Arc::new(open_home(&self.home.path()?)?);
        let crew = Crew::new(&store)?;
        let engine = Arc::new(Engine::reader(store, Clock::real(), crew)?);
        engine.crew.page(false);
        engine.tick()?;
        Ok(engine)
    }

    /// Do something here, or let the program do it that is open with this folder. A look at a game is taken here in any
    /// case, and never signs anything.
    fn ask(&self, what: &str, body: &Json) -> Result<Json> {
        let looks = ["show", "check", "payouts", "try"].contains(&what);
        if looks || (what == "get" && !is_open(&self.home.path()?)?) {
            return counter::perform(&LocalDesk::new(self.reader()?, false), what, body);
        }
        let store = Arc::new(open_home(&self.home.path()?)?);
        let crew = Crew::new(&store)?;
        let engine = Arc::new(Engine::new(store, Clock::real(), crew)?);
        if !engine.acts() {
            return counter::ask(&engine.store, what, body);
        }
        engine.crew.page(false);
        engine.tick()?;
        let said = counter::perform(&LocalDesk::new(engine.clone(), false), what, body)?;
        engine.tick()?;
        Ok(said)
    }

    fn act(&self, out: Out<'_>, what: &str, body: &Json) -> Result<()> {
        show(out, &self.ask(what, body)?, self.json)
    }

    fn show(&self, out: Out<'_>, make: impl FnOnce(&Arc<Engine>) -> Result<Json>) -> Result<()> {
        show(out, &make(&self.reader()?)?, self.json)
    }

    fn games(&self, out: Out<'_>) -> Result<()> {
        let list = LocalDesk::new(self.reader()?, false)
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
