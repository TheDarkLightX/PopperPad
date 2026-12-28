//! The dashboard: how much a pad holds, and whether it is sound.

use super::{write, Shell};
use crate::pad::Pad;
use crate::rich::{plain, Color, Style, Table, Text};
use popperpad_core::pyrepr::to_str;
use popperpad_core::{Json, Result};

/// How many characters of the last hash, and how many issues, there is room for.
const HEAD_LENGTH: usize = 32;
const MAX_ISSUES: usize = 10;

pub fn print(pad: &Pad, shell: &mut Shell) -> Result<u8> {
    let log = pad.log.read()?.stats()?;
    let report = pad.doctor();
    let issues = report.issues.len();
    let integrity = if report.ok() {
        Text::default().and("OK", Style::default().colored(Color::Green))
    } else {
        Text::default().and(
            &format!("{issues} issues"),
            Style::default().colored(Color::Red),
        )
    };
    let head: String = plain(&log.head).chars().take(HEAD_LENGTH).collect();
    let mut rows = vec![
        ("Objects".into(), report.stats.objects.to_string().into()),
        ("Blobs".into(), report.stats.blobs.to_string().into()),
        ("Log Events".into(), log.count.to_string().into()),
        ("Log Head".into(), head.into()),
        ("Integrity".into(), integrity),
    ];
    let schemas = report.stats.schemas.iter();
    rows.extend(schemas.map(|(schema, count)| {
        let name = Text::from(format!("  {}", plain(schema)));
        (name, count.to_string().into())
    }));
    let table = Table {
        title: Text::default().and("PopperPad Dashboard", Style::BOLD.colored(Color::Blue)),
        columns: vec![
            ("Metric", Style::default().colored(Color::Cyan)),
            ("Value", Style::BOLD),
        ],
        rows: rows
            .into_iter()
            .map(|(name, value)| vec![name, value])
            .collect(),
    };
    let mut out = String::new();
    table.print(&mut out, shell.screen);
    if issues > 0 {
        let title = Text::default().and("Issues:", Style::BOLD.colored(Color::Red));
        title.print(&mut out, shell.screen);
        for issue in report.issues.iter().take(MAX_ISSUES) {
            shown_issue(issue).print(&mut out, shell.screen);
        }
    }
    write(shell.output, out.as_bytes())?;
    Ok(0)
}

fn shown_issue(issue: &Json) -> Text {
    let field = |name: &str, usual: &str| issue.get(name).map_or(usual.to_owned(), to_str);
    Text::from("  ")
        .and(
            &plain(&field("kind", "?")),
            Style::default().colored(Color::Yellow),
        )
        .and(
            &format!(": {}", plain(&field("error", ""))),
            Style::default(),
        )
}
