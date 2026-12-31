//! Opening the page in this person's browser, through a file that only they can read.

use super::{broken, App};
use popperpad_core::{Error, Result};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Programs that hand a file to the browser this person chose. The last one is for Linux inside Windows.
#[cfg(target_os = "macos")]
const OPENERS: &[&[&str]] = &[&["open"]];
#[cfg(not(target_os = "macos"))]
const OPENERS: &[&[&str]] = &[&["xdg-open"], &["gio", "open"], &["wslview"]];
/// An opener that finds no browser says so at once. One that is still busy after this is showing the page.
const VERDICT: Duration = Duration::from_secs(1);

/// Open the page with a new ticket. After an error, a printed code is the way in.
pub fn open_page(app: &App, home: &Path) -> Result<()> {
    let file = app.inner.door.file(home);
    browse(&file.map_err(|error| broken("The page cannot be opened from a file", &error))?)
}

pub fn browse(file: &Path) -> Result<()> {
    hand_over(OPENERS, file)
}

/// Try each opener until one does not fail.
pub fn hand_over(openers: &[&[&str]], file: &Path) -> Result<()> {
    let taken = openers.iter().any(|opener| {
        let mut command = Command::new(opener[0]);
        // A browser's own messages do not belong on this terminal.
        command
            .args(&opener[1..])
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let Ok(mut child) = command.spawn() else {
            return false;
        };
        let until = Instant::now() + VERDICT;
        while Instant::now() < until {
            match child.try_wait() {
                Ok(Some(end)) => return end.success(),
                Ok(None) => thread::sleep(Duration::from_millis(10)),
                Err(_) => return false,
            }
        }
        // Somebody has to wait for it, or its entry stays in the list of processes.
        thread::spawn(move || child.wait());
        true
    });
    if taken {
        Ok(())
    } else {
        Err(Error::new("OSError", "No browser could be opened"))
    }
}

pub fn file_name(drawn: &[u8; 32]) -> String {
    format!("open-{}.html", hex::encode(&drawn[..8]))
}

pub fn is_file_name(name: &str) -> bool {
    let middle = name
        .strip_prefix("open-")
        .and_then(|name| name.strip_suffix(".html"));
    middle.is_some_and(|name| name.len() == 16 && name.bytes().all(|c| c.is_ascii_hexdigit()))
}

/// Remove the files a crash left behind. Their tickets ended with the program.
pub fn sweep(home: &Path) {
    let Ok(entries) = fs::read_dir(home) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(is_file_name) {
            _ = fs::remove_file(entry.path());
        }
    }
}

/// A page that goes on to the app at once and leaves no entry of its own in the browser's history.
pub fn forward(url: &str, ticket: &str) -> String {
    let to = format!("{url}#ticket={ticket}");
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n<title>Opening PopperPad</title>\n\
         <script>location.replace(\"{to}\");</script>\n\
         <noscript><meta http-equiv=\"refresh\" content=\"0;url={to}\"></noscript>\n</head>\n\
         <body><p><a href=\"{to}\">Open PopperPad</a></p></body>\n</html>\n"
    )
}
