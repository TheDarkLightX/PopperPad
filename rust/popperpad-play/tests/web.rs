//! The real page in a real browser, against the real local server with sample data behind it.
//!
//! ```text
//! cargo test -p popperpad-play --test web -- --ignored
//! WEB_ONLY="first minute" cargo test -p popperpad-play --test web -- --ignored
//! ```

#[path = "../examples/lake/sample/mod.rs"]
mod sample;

use popperpad_commons::pay::Prices;
use popperpad_commons::value::MAX_INT;
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_core::{object, Json};
use popperpad_play::app::App;
use sample::Lake;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use tempfile::TempDir;

/// One browser window at a time on each. More would wait for processors on a small machine.
const APPS: usize = 4;

struct Site {
    app: App,
    lake: Arc<Lake>,
    _home: TempDir,
}

impl Site {
    fn new() -> Self {
        let lake = Arc::new(Lake::new("working").expect("a state"));
        let home = tempfile::tempdir().expect("a folder");
        let app = App::start(lake.clone(), home.path(), Some(0)).expect("a running app");
        Self {
            app,
            lake,
            _home: home,
        }
    }

    /// Another state and a link that opens it, or a code to type.
    fn answer(&self, question: &Json) -> Json {
        match question.get("state").and_then(Json::as_str) {
            Some(state) => {
                self.lake.set(state).expect("a state");
                object! {"link" => format!("{}#ticket={}", self.app.url(), self.app.ticket())}
            }
            None => object! {"code" => self.app.code()},
        }
    }
}

fn line(value: &Json) -> String {
    dumps(value, Layout::Canonical).expect("whole numbers and text") + "\n"
}

#[test]
#[ignore = "needs Node with its playwright package and a browser"]
fn every_browser_check_passes() {
    let sites = [(); APPS].map(|()| Site::new());
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/web/check.mjs");
    let only = std::env::var("WEB_ONLY").ok();
    let job = object! {"apps" => APPS, "sums" => sums(), "only" => only.clone()};
    let mut node = Command::new("node")
        .arg(&script)
        .arg(line(&job))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("node is installed");
    let mut answers = node.stdin.take().expect("a pipe");
    let lines = BufReader::new(node.stdout.take().expect("a pipe")).lines();
    let (mut passed, mut failed) = (Vec::new(), Vec::new());
    for told in lines {
        let told = loads(&told.expect("a line")).expect("a line of JSON");
        if let Some(app) = told.get("app").and_then(Json::as_u64) {
            let answer = sites[usize::try_from(app).expect("a small number")].answer(&told);
            answers
                .write_all(line(&answer).as_bytes())
                .expect("node listens");
            continue;
        }
        let name = told
            .get("name")
            .and_then(Json::as_str)
            .expect("a job")
            .to_owned();
        match told.get("error").and_then(Json::as_str) {
            Some(error) => failed.push(format!("{name}\n{error}")),
            None => passed.push(name),
        }
    }
    let end = node.wait().expect("node ends");
    assert!(failed.is_empty(), "\n{}", failed.join("\n\n"));
    assert!(end.success() && !passed.is_empty());
    let script = fs::read_to_string(script).expect("the checks");
    let made =
        |name: &&String| !name.starts_with("home when") && !name.starts_with("every page at");
    let wanted = script.matches("\njob(\"").count();
    assert!(
        only.is_some() || passed.iter().filter(made).count() == wanted,
        "some were left out"
    );
    println!("{} browser checks", passed.len());
}

/// Pay worked out by the rules themselves, for the page to reach on its own.
fn sums() -> Vec<Json> {
    let mut sums = Vec::new();
    for (start, target, pot) in [(0, 9, 9_000), (3, 1_000, 99_991), (0, 7, MAX_INT)] {
        let prices = Prices::new(start, target, pot).expect("prices");
        for (from, to) in [
            (start, start + 1),
            (start + 1, target),
            (target - 1, target),
            (target, target + 5),
            (start + 2, start + 2),
        ] {
            let pay = object! {"start" => start, "target" => target, "pot" => pot};
            let paid = prices.at(to) - prices.at(from);
            sums.push(object! {"pay" => pay, "from" => from, "to" => to, "paid" => paid});
        }
    }
    let sweep = |count: u32| {
        object! {
            "play" => "sweep", "rate" => 2, "size" => 7, "count" => count, "budget" => 3, "rounds" => 10,
        }
    };
    // In ten rounds of three patches, thirty can be handed out.
    for (form, most) in [
        (sweep(100), 2 * 7 * 30),
        (sweep(20), 2 * 7 * 20),
        (object! {"play" => "duel", "pot" => 500}, 500),
        (object! {"play" => "field", "pot" => 500}, 500),
    ] {
        sums.push(object! {"form" => form, "most" => most});
    }
    sums
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).expect("a folder").flatten();
    let below = |path: PathBuf| {
        if path.is_dir() {
            files(&path)
        } else {
            vec![path]
        }
    };
    entries.flat_map(|entry| below(entry.path())).collect()
}

/// A link or a picture from another place would tell that place who is here, and markup from text would run.
#[test]
fn the_page_needs_nothing_from_elsewhere() {
    let files = files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("web"));
    assert!(files.len() > 3);
    for file in files {
        let text = fs::read_to_string(&file).expect("text");
        let text = text
            .replace("http://www.w3.org/2000/svg", "")
            .replace("popperpad://", "");
        for never in ["://", "style=", "innerHTML", "eval("] {
            assert!(!text.contains(never), "{} has {never}", file.display());
        }
    }
}
