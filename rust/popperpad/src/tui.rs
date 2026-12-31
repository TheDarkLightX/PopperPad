//! The interactive browser: how much a pad holds, its objects one by one, and whether it is sound.

use crate::files::os_error_without_path;
use crate::pad::Pad;
use crate::rich::{plain, Color, Segment, Style, Text, Tree};
use popperpad_core::pyrepr::to_str;
use popperpad_core::refs::ClaimState;
use popperpad_core::{Error, Json, Map, Result};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color as ScreenColor, Modifier, Style as ScreenStyle};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Widget};
use ratatui::{DefaultTerminal, Frame};
use std::io::{self, IsTerminal, Write};

/// How many characters of a hash the numbers and the list have room for.
const SHOWN_HASH: usize = 20;
/// How many issues the doctor's message has room for.
const SHOWN_ISSUES: usize = 5;
/// From here on an object that is in another one is shown as text, and below the last level nothing is.
const TEXT_DEPTH: usize = 3;
const MAX_DEPTH: usize = 4;
/// How many items of a list are shown.
const SHOWN_ITEMS: usize = 5;
/// A longer value is cut, and dots take the last three places.
const MAX_VALUE: usize = 60;

const DIM: Style = Style::DIM;
const PLAIN: Style = Style::PLAIN;
const CYAN: Style = PLAIN.colored(Color::Cyan);
const RED: Style = PLAIN.colored(Color::Red);
const WHITE: Style = PLAIN.colored(Color::White);
const YELLOW: Style = PLAIN.colored(Color::Yellow);

/// Let the user look at a pad until they quit.
pub fn run(pad: &mut Pad) -> Result<()> {
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err(Error::value("the text interface needs a terminal"));
    }
    let failed = |error| os_error_without_path(&error);
    let mut terminal = ratatui::try_init().map_err(failed)?;
    let done = browse(&mut Browser::new(pad), &mut terminal);
    let restored = ratatui::try_restore();
    done.and(restored).map_err(failed)
}

fn browse(browser: &mut Browser, terminal: &mut DefaultTerminal) -> io::Result<()> {
    loop {
        terminal.draw(|frame| browser.draw(frame))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        match browser.press(key) {
            Next::Stay => {}
            Next::Ring => {
                io::stdout().write_all(b"\x07")?;
                io::stdout().flush()?;
            }
            Next::Quit => return Ok(()),
        }
    }
}

/// What a key leads to, apart from another picture.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Stay,
    Ring,
    Quit,
}

/// One object that the log names.
struct Entry {
    reference: String,
    label: Text,
}

/// What stands above the list: the numbers, or a message in their place.
enum Top {
    /// A name and a value on each line.
    Numbers(Vec<(&'static str, String)>),
    Message(Vec<Text>),
}

struct Browser<'a> {
    pad: &'a mut Pad,
    top: Top,
    entries: Vec<Entry>,
    marked: usize,
    /// The first entry in sight, and how many there was room for.
    first: usize,
    page: usize,
    /// The object on the right.
    current: String,
    detail: Tree,
    /// The lines of the detail for a width.
    detail_lines: Option<(usize, Vec<Vec<Segment>>)>,
}

impl<'a> Browser<'a> {
    fn new(pad: &'a mut Pad) -> Self {
        let mut browser = Self {
            pad,
            top: Top::Message(Vec::new()),
            entries: Vec::new(),
            marked: 0,
            first: 0,
            page: 1,
            current: String::new(),
            detail: Text::from("Select an object to view details.")
                .styled(DIM)
                .into(),
            detail_lines: None,
        };
        browser.refresh();
        browser
    }

    fn press(&mut self, key: KeyEvent) -> Next {
        if key.kind == KeyEventKind::Release {
            return Next::Stay;
        }
        let last = self.entries.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Next::Quit;
            }
            KeyCode::Char('q') => return Next::Quit,
            KeyCode::Char('r') => self.refresh(),
            KeyCode::Char('d') => return self.show_doctor(),
            KeyCode::Char('s') => self.show_status(),
            KeyCode::Up => self.marked = self.marked.saturating_sub(1),
            KeyCode::Down => self.marked = last.min(self.marked + 1),
            KeyCode::PageUp => self.marked = self.marked.saturating_sub(self.page),
            KeyCode::PageDown => self.marked = last.min(self.marked + self.page),
            KeyCode::Home => self.marked = 0,
            KeyCode::End => self.marked = last,
            KeyCode::Enter => self.show_marked(),
            _ => {}
        }
        Next::Stay
    }

    /// Read the pad again.
    fn refresh(&mut self) {
        self.top = match numbers(self.pad) {
            Ok(numbers) => Top::Numbers(numbers),
            Err(error) => Top::Message(vec![shown_error(&error)]),
        };
        self.entries = entries(self.pad);
        self.marked = self.marked.min(self.entries.len().saturating_sub(1));
    }

    fn show_marked(&mut self) {
        let Some(entry) = self.entries.get(self.marked) else {
            return;
        };
        if entry.reference.is_empty() {
            return;
        }
        self.current.clone_from(&entry.reference);
        self.detail = match self.pad.get_object(&self.current) {
            Ok(value) => object_tree(&value),
            Err(error) => shown_error(&error).into(),
        };
        self.detail_lines = None;
    }

    fn show_doctor(&mut self) -> Next {
        let report = self.pad.doctor();
        if report.ok() {
            let text = format!("Doctor: all checks pass ({} objects)", report.stats.objects);
            let green = Style::BOLD.colored(Color::Green);
            self.top = Top::Message(vec![Text::from(text).styled(green)]);
            return Next::Ring;
        }
        let text = format!("Doctor: {} issues found", report.issues.len());
        let mut lines = vec![Text::from(text).styled(Style::BOLD.colored(Color::Red))];
        lines.extend(report.issues.iter().take(SHOWN_ISSUES).map(shown_issue));
        self.top = Top::Message(lines);
        Next::Stay
    }

    fn show_status(&mut self) {
        let shown = match self.pad.status(&self.current, None) {
            Ok(status) => Text::from("Status: ")
                .and(status.state.as_str(), status_style(status.state))
                .and(&format!("  {}", self.current), DIM),
            Err(_) => {
                let help = "Select a hypothesis object, then press 's' to check its status.";
                Text::from(help).styled(DIM)
            }
        };
        self.top = Top::Message(vec![shown]);
    }

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let screen = frame.buffer_mut();
        let frame = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(ScreenColor::Blue)
            .title(Line::styled(" Pad Dashboard ", Modifier::BOLD).centered());
        let (lines, border) = match &self.top {
            Top::Numbers(numbers) => (number_lines(numbers, frame.inner(area).width.into()), 2),
            Top::Message(texts) => {
                let lines = texts.iter().flat_map(|text| text.lines(area.width.into()));
                (lines.collect(), 0)
            }
        };
        // The title, the keys, and four lines for the borders and the names of the two halves below.
        let room = area.height.saturating_sub(6);
        let height = u16::try_from(lines.len())
            .unwrap_or(room)
            .saturating_add(border);
        let parts = [
            Constraint::Length(1),
            Constraint::Length(height.min(room)),
            Constraint::Fill(1),
            Constraint::Length(1),
        ];
        let [title, upper, middle, footer] = Layout::vertical(parts).areas(area);
        Line::from("PopperPad").centered().render(title, screen);
        if border == 0 {
            show_lines(&lines, upper, screen);
        } else {
            show_lines(&lines, frame.inner(upper), screen);
            frame.render(upper, screen);
        }
        let halves = [Constraint::Fill(1), Constraint::Fill(1)];
        let [list, detail] = Layout::horizontal(halves).areas(middle);
        self.draw_list(pane("Objects", list, screen), screen);
        self.draw_detail(pane("Detail", detail, screen), screen);
        keys().render(footer, screen);
    }

    fn draw_list(&mut self, area: Rect, screen: &mut Buffer) {
        self.page = usize::from(area.height).max(1);
        self.first = self.first.min(self.marked);
        self.first = self.first.max((self.marked + 1).saturating_sub(self.page));
        let entries = self.entries.iter().enumerate().skip(self.first);
        for (row, (at, entry)) in area.rows().zip(entries) {
            // One line shows as much of a long name as there is room for.
            line(&entry.label.segments()).render(row, screen);
            if at == self.marked {
                screen.set_style(row, Modifier::REVERSED);
            }
        }
    }

    fn draw_detail(&mut self, area: Rect, screen: &mut Buffer) {
        let width = area.width.into();
        if self.detail_lines.as_ref().map(|(for_width, _)| *for_width) != Some(width) {
            self.detail_lines = Some((width, self.detail.lines(width)));
        }
        if let Some((_, lines)) = &self.detail_lines {
            show_lines(lines, area, screen);
        }
    }
}

/// What the numbers at the top say.
fn numbers(pad: &Pad) -> Result<Vec<(&'static str, String)>> {
    let log = pad.log.read()?.stats()?;
    let report = pad.doctor();
    let head: String = plain(&log.head).chars().take(SHOWN_HASH).collect();
    let schemas = report.stats.schemas.iter();
    let schemas = schemas.map(|(schema, count)| format!("{schema}: {count}"));
    let schemas = plain(&schemas.collect::<Vec<_>>().join(", "));
    let integrity = if report.ok() {
        "OK".to_owned()
    } else {
        format!("{} issues", report.issues.len())
    };
    Ok(vec![
        ("objects", report.stats.objects.to_string()),
        ("blobs", report.stats.blobs.to_string()),
        ("log events", log.count.to_string()),
        ("log head", head + "..."),
        ("integrity", integrity),
        (
            "schemas",
            if schemas.is_empty() {
                "(none)".to_owned()
            } else {
                schemas
            },
        ),
    ])
}

/// The objects that the log adds, up to its first fault. The numbers say what is wrong with it.
fn entries(pad: &Pad) -> Vec<Entry> {
    let Ok(log) = pad.log.read() else {
        return Vec::new();
    };
    let records = log.records().map_while(Result::ok);
    let records =
        records.filter(|record| record.get("op").and_then(Json::as_str) == Some("add_object"));
    let entry = |record: Json| {
        let field = |name: &str| record.get(name).map_or_else(String::new, to_str);
        let (reference, schema) = (field("obj_ref"), field("obj_schema"));
        let kind = plain(schema.strip_prefix("popperpad/").unwrap_or(&schema));
        let start: String = reference.chars().take(SHOWN_HASH).collect();
        Entry {
            label: Text::default()
                .and(&format!("{kind}  "), CYAN)
                .and(&plain(&start), DIM),
            reference,
        }
    };
    records.map(entry).collect()
}

fn shown_error(error: &Error) -> Text {
    Text::from(format!("Error: {}", plain(&error.message))).styled(RED)
}

fn shown_issue(issue: &Json) -> Text {
    let field = |name: &str, usual: &str| issue.get(name).map_or(usual.to_owned(), to_str);
    Text::from("  ")
        .and(&plain(&field("kind", "?")), YELLOW)
        .and(&format!(": {}", plain(&field("error", ""))), PLAIN)
}

const fn status_style(state: ClaimState) -> Style {
    match state {
        ClaimState::Supported => Style::BOLD.colored(Color::Green),
        ClaimState::Falsified => Style::BOLD.colored(Color::Red),
        ClaimState::Disputed => Style::BOLD.colored(Color::Yellow),
        ClaimState::Unknown => DIM,
    }
}

/// The fields of an object, those of the objects in it, and so on.
#[must_use]
pub fn object_tree(value: &Json) -> Tree {
    let Some(fields) = value.as_object() else {
        return Text::from(plain(&to_str(value))).styled(DIM).into();
    };
    let schema = fields
        .get("schema")
        .map_or_else(|| "unknown".to_owned(), to_str);
    Tree {
        label: Text::from(plain(&schema)).styled(Style::BOLD.colored(Color::Cyan)),
        branches: field_trees(fields, 0),
    }
}

fn field_trees(fields: &Map, depth: usize) -> Vec<Tree> {
    if depth > MAX_DEPTH {
        return vec![Text::from("...").styled(DIM).into()];
    }
    let mut fields: Vec<_> = fields.iter().collect();
    fields.sort_unstable_by_key(|(name, _)| *name);
    let trees = fields.into_iter().map(|(name, value)| {
        let label = Text::default().and(&plain(name), YELLOW);
        match value {
            Json::Object(inner) if depth < TEXT_DEPTH => Tree {
                label: label.styled(YELLOW),
                branches: field_trees(inner, depth + 1),
            },
            Json::Array(items) => Tree {
                label: label.and(&format!(" ({} items)", items.len()), PLAIN),
                branches: item_trees(items, depth),
            },
            _ => {
                let mut shown = plain(&to_str(value));
                if shown.chars().count() > MAX_VALUE {
                    shown = shown
                        .chars()
                        .take(MAX_VALUE - 3)
                        .chain("...".chars())
                        .collect();
                }
                label.and(": ", PLAIN).and(&shown, WHITE).into()
            }
        }
    });
    trees.collect()
}

fn item_trees(items: &[Json], depth: usize) -> Vec<Tree> {
    let shown = items.iter().enumerate().take(SHOWN_ITEMS);
    let trees = shown.map(|(at, item)| {
        let label = Text::default().and(&format!("[{at}]"), DIM);
        match item {
            Json::Object(inner) => Tree {
                label,
                branches: field_trees(inner, depth + 1),
            },
            _ => label
                .and(&format!(" {}", plain(&to_str(item))), PLAIN)
                .into(),
        }
    });
    let hidden = items.len().saturating_sub(SHOWN_ITEMS);
    let rest = (hidden > 0).then(|| Text::from(format!("... {hidden} more")).styled(DIM).into());
    trees.chain(rest).collect()
}

// --- drawing ---

fn screen_style(style: Style) -> ScreenStyle {
    let color = style.color.map(|color| match color {
        Color::Red => ScreenColor::Red,
        Color::Green => ScreenColor::Green,
        Color::Yellow => ScreenColor::Yellow,
        Color::Blue => ScreenColor::Blue,
        Color::Cyan => ScreenColor::Cyan,
        Color::White => ScreenColor::White,
    });
    let modifiers = [
        (style.is_bold, Modifier::BOLD),
        (style.is_dim, Modifier::DIM),
        (style.is_italic, Modifier::ITALIC),
    ];
    let modifiers = modifiers.into_iter().filter(|(is_set, _)| *is_set);
    let shown = ScreenStyle::from(color.unwrap_or_default());
    modifiers.fold(shown, |shown, (_, modifier)| shown.add_modifier(modifier))
}

fn line(segments: &[Segment]) -> Line<'_> {
    let spans = segments.iter();
    let spans = spans.map(|part| Span::styled(part.text.as_str(), screen_style(part.style)));
    spans.collect()
}

fn show_lines(lines: &[Vec<Segment>], area: Rect, screen: &mut Buffer) {
    for (row, segments) in area.rows().zip(lines) {
        line(segments).render(row, screen);
    }
}

/// Draw a border with a title in its first line, and give the place that is left.
fn pane(title: &str, area: Rect, screen: &mut Buffer) -> Rect {
    let block = Block::bordered();
    let inner = block.inner(area);
    block.render(area, screen);
    let parts = [Constraint::Length(1), Constraint::Fill(1)];
    let [first, rest] = Layout::vertical(parts).areas(inner);
    Span::styled(title, Modifier::BOLD).render(first, screen);
    rest
}

/// A name and a value on each line. A long value goes on below itself.
fn number_lines(numbers: &[(&str, String)], width: usize) -> Vec<Vec<Segment>> {
    let names = numbers.iter().map(|(name, _)| name.len()).max();
    let names = names.unwrap_or(0) + 2;
    let mut lines = Vec::new();
    for (name, value) in numbers {
        let value = Text::from(&**value).styled(Style::BOLD);
        for (at, value) in value
            .lines(width.saturating_sub(names))
            .into_iter()
            .enumerate()
        {
            let name = if at == 0 { name } else { "" };
            let mut line = Text::from(format!("{name:names$}")).styled(DIM).segments();
            line.extend(value);
            lines.push(line);
        }
    }
    lines
}

fn keys() -> Line<'static> {
    let keys = [
        ("q", "Quit"),
        ("r", "Refresh"),
        ("d", "Doctor"),
        ("s", "Status"),
    ];
    let shown = keys.into_iter().flat_map(|(key, name)| {
        let key = Span::styled(format!(" {key} "), Modifier::BOLD);
        [key, Span::raw(format!("{name} "))]
    });
    shown.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use popperpad_core::canonical::stable_sha256;
    use popperpad_core::object;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::fs;
    use std::path::Path;

    fn hypothesis(title: &str) -> Json {
        let domain = stable_sha256(&domain()).expect("a hash");
        object! {
            "schema" => "popperpad/hypothesis/v1",
            "hypothesis_id" => "h",
            "title" => title,
            "kind" => "other",
            "statement" => object! {"lang" => "en", "body" => "b"},
            "tags" => vec!["one", "two"],
            "domain_ref" => domain.as_str(),
            "check_recipe_refs" => vec![domain.as_str()],
        }
    }

    fn domain() -> Json {
        object! {"schema" => "popperpad/domain/v1", "domain_id" => "d", "name" => "n"}
    }

    /// What the screen shows after these keys. `damage` comes after the first picture.
    fn shown_after(objects: &[Json], damage: impl FnOnce(&Path), keys: &[KeyCode]) -> String {
        let folder = tempfile::tempdir().expect("a folder");
        let mut pad = Pad::open(folder.path()).expect("a pad");
        pad.init().expect("a new pad");
        for value in objects {
            pad.put_object(value).expect("an object");
        }
        let mut terminal = Terminal::new(TestBackend::new(160, 50)).expect("a screen");
        damage(folder.path());
        let mut browser = Browser::new(&mut pad);
        terminal
            .draw(|frame| browser.draw(frame))
            .expect("a picture");
        for key in keys {
            assert_ne!(browser.press((*key).into()), Next::Quit);
            terminal
                .draw(|frame| browser.draw(frame))
                .expect("a picture");
        }
        terminal.backend().to_string()
    }

    fn shown(objects: &[Json], keys: &[KeyCode]) -> String {
        shown_after(objects, |_| {}, keys)
    }

    #[test]
    fn it_starts_and_counts() {
        let shown = shown(&[hypothesis("t")], &[]);
        for wanted in [
            "Pad Dashboard",
            "popperpad/hypothesis/v1: 1",
            "hypothesis/v1  sha256:",
            "Select an object to view details.",
            "q Quit",
        ] {
            assert!(shown.contains(wanted), "{wanted}: {shown}");
        }
    }

    #[test]
    fn the_marked_object_is_shown() {
        let objects = [domain(), hypothesis("a\x1b]0;b\x07c\u{202e}d\ne\u{9b}2J")];
        let second = shown(&objects, &[KeyCode::Down, KeyCode::Down, KeyCode::Enter]);
        for wanted in [
            "title: a\u{fffd}]0;b\u{fffd}c\u{fffd}d e\u{fffd}2J",
            "tags (2 items)",
            "[0] one",
        ] {
            assert!(second.contains(wanted), "{wanted}: {second}");
        }
        let first = shown(&objects, &[KeyCode::End, KeyCode::Home, KeyCode::Enter]);
        assert!(first.contains("domain_id: d"), "{first}");
        assert!(!first.contains("tags"), "{first}");
    }

    #[test]
    fn a_long_list_moves_with_the_mark() {
        let objects = |count: usize| {
            let named =
                |at| object! {"schema" => "popperpad/domain/v1", "domain_id" => at, "name" => "n"};
            (0..count)
                .map(|at| named(format!("{at}.")))
                .collect::<Vec<_>>()
        };
        let last = shown(&objects(100), &[KeyCode::End, KeyCode::Enter]);
        assert!(last.contains("domain_id: 99."), "{last}");
        let page = shown(
            &objects(100),
            &[KeyCode::PageDown, KeyCode::Up, KeyCode::Enter],
        );
        let list_height = page
            .lines()
            .filter(|line| line.contains("domain/v1  sha256:"))
            .count();
        assert!(list_height > 30, "{page}");
        let wanted = format!("domain_id: {}.", list_height - 1);
        assert!(page.contains(&wanted), "{page}");
        assert!(!shown(&[], &[KeyCode::End, KeyCode::PageDown, KeyCode::Enter]).contains("Error"));
    }

    #[test]
    fn the_doctor_key_shows_what_the_doctor_found() {
        let healthy = shown(&[domain()], &[KeyCode::Char('d')]);
        assert!(healthy.contains("all checks pass (1 objects)"), "{healthy}");
        let reference = stable_sha256(&domain()).expect("a hash");
        let damage = |pad: &Path| {
            let (folder, name) = reference["sha256:".len()..].split_at(2);
            let folder = pad.join("cas/objects/sha256").join(folder);
            fs::write(folder.join(name), b"[/x]").expect("damage");
        };
        let ill = shown_after(&[domain()], damage, &[KeyCode::Char('d')]);
        assert!(ill.contains("1 issues found"), "{ill}");
        assert!(ill.contains("object: ValidationError"), "{ill}");
    }

    #[test]
    fn the_status_key_needs_a_hypothesis() {
        let help = "Select a hypothesis object";
        let (enter, status) = (KeyCode::Enter, KeyCode::Char('s'));
        assert!(shown(&[hypothesis("t")], &[enter, status]).contains("Status: unknown  sha256:"));
        assert!(shown(&[hypothesis("t")], &[status]).contains(help));
        assert!(shown(&[domain()], &[enter, status]).contains(help));
        let back = shown(&[domain()], &[status, KeyCode::Char('r')]);
        assert!(back.contains("Pad Dashboard"), "{back}");
    }

    #[test]
    fn a_damaged_log_is_named_and_the_part_before_it_listed() {
        let damage = |pad: &Path| {
            let log = fs::OpenOptions::new()
                .append(true)
                .open(pad.join("log.jsonl"));
            log.and_then(|mut log| log.write_all(b"{")).expect("damage");
        };
        let shown = shown_after(&[hypothesis("t")], damage, &[]);
        for wanted in ["Error: ", "line 2", "hypothesis/v1  sha256:"] {
            assert!(shown.contains(wanted), "{wanted}: {shown}");
        }
    }

    #[test]
    fn a_small_screen_is_enough_to_start() {
        let folder = tempfile::tempdir().expect("a folder");
        let mut pad = Pad::open(folder.path()).expect("a pad");
        pad.init().expect("a new pad");
        pad.put_object(&hypothesis("t")).expect("an object");
        let mut browser = Browser::new(&mut pad);
        for (width, height) in [(1, 1), (3, 4), (12, 6), (20, 9), (500, 3)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("a screen");
            for key in [KeyCode::Enter, KeyCode::PageDown, KeyCode::Char('d')] {
                browser.press(key.into());
                terminal
                    .draw(|frame| browser.draw(frame))
                    .expect("a picture");
            }
        }
    }
}
