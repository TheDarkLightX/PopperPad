//! Styled lines and tables, laid out as Python's `rich` lays them out.

use popperpad_core::pyrepr::is_printable;
use popperpad_core::pytext::is_space;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// What takes the place of a character that is not shown.
const NOT_SHOWN: char = '\u{fffd}';

/// The text without the characters that steer a terminal or change the order of others.
#[must_use]
pub fn plain(text: &str) -> String {
    let shown = text.chars().map(|character| {
        if is_printable(character) {
            character
        } else if is_space(character) {
            ' '
        } else {
            NOT_SHOWN
        }
    });
    shown.collect()
}

/// The colors of a terminal, with their numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    Red = 31,
    Green = 32,
    Yellow = 33,
    Blue = 34,
    Cyan = 36,
    White = 37,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub is_bold: bool,
    pub is_dim: bool,
    pub is_italic: bool,
    pub color: Option<Color>,
}

impl Style {
    pub const BOLD: Self = Self {
        is_bold: true,
        ..Self::PLAIN
    };
    pub const DIM: Self = Self {
        is_dim: true,
        ..Self::PLAIN
    };
    pub const ITALIC: Self = Self {
        is_italic: true,
        ..Self::PLAIN
    };
    pub const PLAIN: Self = Self {
        is_bold: false,
        is_dim: false,
        is_italic: false,
        color: None,
    };

    #[must_use]
    pub const fn colored(self, color: Color) -> Self {
        Self {
            color: Some(color),
            ..self
        }
    }

    /// This style with another one on top of it.
    fn with(self, top: Self) -> Self {
        Self {
            is_bold: self.is_bold || top.is_bold,
            is_dim: self.is_dim || top.is_dim,
            is_italic: self.is_italic || top.is_italic,
            color: top.color.or(self.color),
        }
    }
}

/// How much of a style the output shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Plain,
    WithoutColors,
    Colored,
}

/// The place for the output. The width is in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub width: usize,
    pub look: Look,
}

impl Screen {
    /// What `rich` finds out from the environment and the terminal, if the output is one.
    #[must_use]
    pub fn new(
        variable: impl Fn(&str) -> Option<String>,
        is_terminal: bool,
        terminal_width: Option<usize>,
    ) -> Self {
        let given = |name: &str| variable(name).unwrap_or_default();
        let number = |name: &str| {
            let digits = variable(name)?;
            let is_number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
            is_number.then(|| digits.parse().unwrap_or(usize::MAX))
        };
        let is_terminal = match (&*given("TTY_COMPATIBLE"), variable("FORCE_COLOR")) {
            ("0", _) => false,
            ("1", _) => true,
            (_, Some(wish)) => !wish.is_empty(),
            _ => is_terminal,
        };
        let is_dumb = matches!(&*given("TERM").to_lowercase(), "dumb" | "unknown");
        let (columns, has_lines) = (number("COLUMNS"), number("LINES").is_some());
        // The width that `rich` takes for a terminal it knows nothing about.
        const USUAL: usize = 80;
        let width = if is_terminal && is_dumb && !(columns.is_some() && has_lines) {
            USUAL
        } else {
            columns
                .or(terminal_width.filter(|width| *width > 0))
                .unwrap_or(USUAL)
        };
        Self {
            // More than any text here fills, and few enough for the arithmetic of a layout.
            width: width.min(1 << 20),
            look: if !is_terminal || is_dumb {
                Look::Plain
            } else if given("NO_COLOR").is_empty() {
                Look::Colored
            } else {
                Look::WithoutColors
            },
        }
    }
}

/// A text whose parts can have their own styles, on top of one for all of it.
#[derive(Debug, Clone, Default)]
pub struct Text {
    characters: Vec<(char, Style)>,
    base: Style,
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self::default().and(text, Style::default())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self::from(&*text)
    }
}

impl Text {
    /// This text and then another part.
    #[must_use]
    pub fn and(mut self, text: &str, style: Style) -> Self {
        self.characters
            .extend(text.chars().map(|character| (character, style)));
        self
    }

    #[must_use]
    pub fn styled(self, base: Style) -> Self {
        Self { base, ..self }
    }

    fn cells(&self) -> usize {
        cells(&self.characters)
    }

    /// Replace the characters. Each place keeps its style.
    fn set(&mut self, characters: impl Iterator<Item = char>) {
        let styles = self.characters.iter().map(|(_, style)| *style);
        let styles = styles.chain(std::iter::repeat(Style::default()));
        self.characters = characters.zip(styles).collect();
    }

    /// Cut the text to a width. Half a wide character becomes a space.
    fn crop(&mut self, width: usize) {
        if self.cells() <= width {
            return;
        }
        let mut used = 0;
        for part in graphemes(&self.characters) {
            if used + part.cells > width {
                let is_halved = used < width;
                let kept = self.characters[..part.start].iter().map(|(one, _)| *one);
                let kept: Vec<char> = kept.chain(is_halved.then_some(' ')).collect();
                return self.set(kept.into_iter());
            }
            used += part.cells;
        }
    }

    fn truncate(&mut self, width: usize, overflow: Overflow) {
        if self.cells() <= width {
            return;
        }
        match overflow {
            Overflow::Fold => self.crop(width),
            Overflow::Ellipsis => {
                let mut cut = self.clone();
                cut.crop(width.saturating_sub(1));
                let kept: Vec<char> = cut.characters.iter().map(|(one, _)| *one).collect();
                self.set(kept.into_iter().chain(['…']));
            }
        }
    }

    fn pad(&mut self, left: usize, right: usize) {
        let space = |count| std::iter::repeat_n((' ', Style::default()), count);
        self.characters.splice(..0, space(left));
        self.characters.extend(space(right));
    }

    /// Remove spaces from the end while there are more characters than this.
    fn trim_end(&mut self, length: usize) {
        while self.characters.len() > length
            && self
                .characters
                .last()
                .is_some_and(|(one, _)| is_space(*one))
        {
            self.characters.pop();
        }
    }

    /// The lines of a text without line ends of its own.
    fn wrapped(&self, width: usize, justify: Justify, overflow: Overflow) -> Vec<Self> {
        let mut ends = breaks(&self.characters, width, overflow);
        ends.push(self.characters.len());
        let mut start = 0;
        let lines = ends.into_iter().map(|end| {
            let mut line = Self {
                characters: self.characters[start..end].to_vec(),
                base: self.base,
            };
            start = end;
            line.trim_end(width);
            if justify == Justify::Center {
                line.trim_end(0);
            }
            line.truncate(width, overflow);
            let room = width.saturating_sub(line.cells());
            match justify {
                Justify::Not => {}
                Justify::Left => line.pad(0, room),
                Justify::Center => line.pad(room / 2, room - room / 2),
            }
            line
        });
        lines.collect()
    }

    /// The parts of one style each.
    #[must_use]
    pub fn segments(&self) -> Vec<Segment> {
        self.segments_on(Style::PLAIN)
    }

    /// The same on top of the style of what the text is in.
    fn segments_on(&self, below: Style) -> Vec<Segment> {
        let below = below.with(self.base);
        let runs = self.characters.chunk_by(|one, next| one.1 == next.1);
        let segment = |run: &[(char, Style)]| Segment {
            text: run.iter().map(|(one, _)| *one).collect(),
            style: below.with(run[0].1),
        };
        runs.map(segment).collect()
    }

    /// The lines that the text fills on a screen of this width. There are none on one without any.
    #[must_use]
    pub fn lines(&self, width: usize) -> Vec<Vec<Segment>> {
        if width == 0 {
            return Vec::new();
        }
        let lines = self.wrapped(width, Justify::Not, Overflow::Fold);
        lines.iter().map(Self::segments).collect()
    }

    /// Print the text at the start of a line and end the last one.
    pub fn print(&self, out: &mut String, screen: Screen) {
        for line in self.lines(screen.width) {
            print_line(out, line, screen);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Justify {
    Not,
    Left,
    Center,
}

/// What happens to a word that is too long for a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overflow {
    Fold,
    Ellipsis,
}

/// Characters that are shown as one.
struct Grapheme {
    start: usize,
    cells: usize,
}

fn graphemes(characters: &[(char, Style)]) -> Vec<Grapheme> {
    let mut found: Vec<Grapheme> = Vec::new();
    // The last one that takes room, unless a selector has made it wide already.
    let mut last = None;
    for (start, (character, _)) in characters.iter().enumerate() {
        let cells = character.width().unwrap_or(0);
        if cells > 0 {
            last = Some(*character);
            found.push(Grapheme { start, cells });
        } else if let Some(before) = found.last_mut() {
            if *character == '\u{fe0f}' && last.is_some_and(becomes_wide) {
                before.cells += 1;
                last = None;
            }
        } else {
            found.push(Grapheme { start, cells });
        }
    }
    found
}

/// Whether the selector for the form of an emoji makes this narrow character a wide one.
fn becomes_wide(character: char) -> bool {
    character.width() == Some(1) && format!("{character}\u{fe0f}").width() == 2
}

/// How many cells of a line the characters take.
fn cells(characters: &[(char, Style)]) -> usize {
    graphemes(characters).iter().map(|part| part.cells).sum()
}

/// Where the lines after the first begin.
fn breaks(text: &[(char, Style)], width: usize, overflow: Overflow) -> Vec<usize> {
    let mut found = Vec::new();
    let mut used = 0;
    for (mut start, end) in words(text) {
        let word = &text[start..end];
        let letters = word.iter().rposition(|(one, _)| !is_space(*one));
        let length = cells(&word[..letters.map_or(0, |last| last + 1)]);
        if used + length <= width {
            used += cells(word);
        } else if length > width && overflow == Overflow::Fold {
            let parts = chopped(word, width);
            for (at, part) in parts.iter().enumerate() {
                found.extend((start > 0).then_some(start));
                if at + 1 == parts.len() {
                    used = cells(part);
                } else {
                    start += part.len();
                }
            }
        } else if start > 0 && (length > width || used > 0) {
            found.push(start);
            used = cells(word);
        } else if length > width {
            used = cells(word);
        }
    }
    found
}

/// Each word with the spaces around it: those after it, and for the first one those before it too.
fn words(text: &[(char, Style)]) -> Vec<(usize, usize)> {
    let next = |from: usize, wanted: bool| {
        let rest = text[from..].iter();
        let found = rest.map(|(one, _)| is_space(*one));
        found.take_while(|is_space| *is_space != wanted).count() + from
    };
    let (mut found, mut start) = (Vec::new(), 0);
    loop {
        let letters = next(start, false);
        if letters == text.len() {
            return found;
        }
        let end = next(next(letters, true), false);
        found.push((start, end));
        start = end;
    }
}

/// The parts of a word that fit on a line each.
fn chopped(word: &[(char, Style)], width: usize) -> Vec<&[(char, Style)]> {
    let (mut parts, mut start, mut used) = (Vec::new(), 0, 0);
    for part in graphemes(word) {
        if used + part.cells > width {
            parts.push(&word[start..part.start]);
            (start, used) = (part.start, 0);
        }
        used += part.cells;
    }
    if used > 0 {
        parts.push(&word[start..]);
    }
    parts
}

/// A part of a line that has one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub style: Style,
}

impl Segment {
    fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: Style::default(),
        }
    }

    fn print(&self, out: &mut String, look: Look) {
        let mut codes = Vec::new();
        if look != Look::Plain {
            codes.extend(self.style.is_bold.then(|| "1".to_owned()));
            codes.extend(self.style.is_dim.then(|| "2".to_owned()));
            codes.extend(self.style.is_italic.then(|| "3".to_owned()));
        }
        if look == Look::Colored {
            let color = self.style.color;
            codes.extend(color.map(|color| (color as u8).to_string()));
        }
        if codes.is_empty() || self.text.is_empty() {
            out.push_str(&self.text);
        } else {
            out.push_str(&format!("\x1b[{}m{}\x1b[0m", codes.join(";"), self.text));
        }
    }
}

/// Print as much of a line as the screen is wide.
fn print_line(out: &mut String, segments: Vec<Segment>, screen: Screen) {
    let mut room = screen.width;
    for mut segment in segments {
        let mut text = Text::from(&*segment.text);
        let width = text.cells();
        if width > room {
            text.crop(room);
            segment.text = text.characters.iter().map(|(one, _)| *one).collect();
        }
        segment.print(out, screen.look);
        room = room.saturating_sub(width);
        if room == 0 {
            break;
        }
    }
    out.push('\n');
}

/// A text with others below it that belong to it.
#[derive(Debug, Clone)]
pub struct Tree {
    pub label: Text,
    pub branches: Vec<Tree>,
}

impl From<Text> for Tree {
    fn from(label: Text) -> Self {
        Self {
            label,
            branches: Vec::new(),
        }
    }
}

impl Tree {
    #[must_use]
    pub fn lines(&self, width: usize) -> Vec<Vec<Segment>> {
        let mut lines = Vec::new();
        self.add_lines(width, "", None, &mut lines);
        lines
    }

    /// `before` is what stands left of this tree. `is_last` says whether no other follows it there. The root has none.
    fn add_lines(
        &self,
        width: usize,
        before: &str,
        is_last: Option<bool>,
        lines: &mut Vec<Vec<Segment>>,
    ) {
        let (first, other) = match is_last {
            None => ("", ""),
            Some(true) => ("└── ", "    "),
            Some(false) => ("├── ", "│   "),
        };
        let used = before.chars().count() + first.chars().count();
        let label = self.label.lines(width.saturating_sub(used));
        for (at, line) in label.into_iter().enumerate() {
            let guide = if at == 0 { first } else { other };
            let guide = Segment::plain(format!("{before}{guide}"));
            let guide = Some(guide).filter(|guide| !guide.text.is_empty());
            lines.push(guide.into_iter().chain(line).collect());
        }
        let below = format!("{before}{other}");
        for (at, branch) in self.branches.iter().enumerate() {
            let is_last = at + 1 == self.branches.len();
            branch.add_lines(width, &below, Some(is_last), lines);
        }
    }

    pub fn print(&self, out: &mut String, screen: Screen) {
        for line in self.lines(screen.width) {
            print_line(out, line, screen);
        }
    }
}

/// A table with a title and a line between any two rows.
pub struct Table {
    pub title: Text,
    /// The name of each column and the style of its cells.
    pub columns: Vec<(&'static str, Style)>,
    pub rows: Vec<Vec<Text>>,
}

/// A cell has a space on each side.
const PADDING: usize = 2;

impl Table {
    pub fn print(&self, out: &mut String, screen: Screen) {
        if screen.width == 0 {
            return;
        }
        let widths = self.widths(screen.width);
        let borders = self.columns.len() + 1;
        let whole = widths.iter().sum::<usize>() + borders;
        let title = self.title.clone().styled(Style::ITALIC);
        for line in title.wrapped(whole, Justify::Center, Overflow::Fold) {
            print_line(out, line.segments(), screen);
        }
        let rule = |out: &mut String, [left, line, cross, right]: [&str; 4]| {
            let parts: Vec<String> = widths.iter().map(|width| line.repeat(*width)).collect();
            let rule = format!("{left}{}{right}", parts.join(cross));
            print_line(out, vec![Segment::plain(rule)], screen);
        };
        rule(out, ["┏", "━", "┳", "┓"]);
        let names = self.columns.iter().map(|(name, _)| Text::from(*name));
        let bold = |_: &Style| Style::BOLD;
        self.print_row(out, &names.collect::<Vec<_>>(), bold, &widths, "┃", screen);
        rule(out, ["┡", "━", "╇", "┩"]);
        for (at, row) in self.rows.iter().enumerate() {
            if at > 0 {
                rule(out, ["├", "─", "┼", "┤"]);
            }
            self.print_row(out, row, |style| *style, &widths, "│", screen);
        }
        rule(out, ["└", "─", "┴", "┘"]);
    }

    fn print_row(
        &self,
        out: &mut String,
        row: &[Text],
        style: impl Fn(&Style) -> Style,
        widths: &[usize],
        border: &str,
        screen: Screen,
    ) {
        let styles = self.columns.iter().map(|(_, column)| style(column));
        let cells: Vec<_> = row
            .iter()
            .zip(widths)
            .zip(styles)
            .map(|((text, width), style)| (cell_lines(text, *width, style), *width, style))
            .collect();
        let height = cells.iter().map(|(lines, ..)| lines.len()).max();
        let height = height.unwrap_or(0);
        for at in 0..height.max(1) {
            let mut line = vec![Segment::plain(border)];
            for (lines, width, style) in &cells {
                match lines.get(at) {
                    Some(segments) => line.extend(segments.iter().cloned()),
                    None => line.push(Segment {
                        text: " ".repeat(*width),
                        // A row without any text has no style.
                        style: if height > 0 { *style } else { Style::default() },
                    }),
                }
                line.push(Segment::plain(border));
            }
            print_line(out, line, screen);
        }
    }

    /// How wide each column is with its padding. Wide columns give way if the screen has too little room.
    fn widths(&self, screen: usize) -> Vec<usize> {
        let room = screen.saturating_sub(self.columns.len() + 1);
        let wanted = |column: usize, room: usize| {
            let name = Text::from(self.columns[column].0);
            let cells = self.rows.iter().map(|row| row[column].cells());
            let widest = cells.chain([name.cells()]).max().unwrap_or(0);
            room.min(widest + PADDING)
        };
        let columns = 0..self.columns.len();
        let widths: Vec<usize> = columns.map(|column| wanted(column, room).max(1)).collect();
        if widths.iter().sum::<usize>() <= room {
            return widths;
        }
        let widths = evenly_reduced(collapsed(widths, room), room);
        let columns = widths.into_iter().enumerate();
        columns
            .map(|(column, width)| wanted(column, width))
            .collect()
    }
}

/// Make the widest columns narrower, down to the next one, until all fit.
fn collapsed(mut widths: Vec<usize>, room: usize) -> Vec<usize> {
    loop {
        let excess = widths.iter().sum::<usize>().saturating_sub(room);
        let widest = widths.iter().copied().max().unwrap_or(0);
        if excess == 0 || widest == 0 {
            return widths;
        }
        let others = widths.iter().copied().filter(|width| *width != widest);
        let limit = excess.min(widest - others.max().unwrap_or(0));
        let limits = widths
            .iter()
            .map(|width| if *width == widest { limit } else { 0 });
        widths = reduced(excess, &limits.collect::<Vec<_>>(), &widths);
    }
}

/// Take as much from each column, as far as it goes, if all of them together are still too wide.
fn evenly_reduced(widths: Vec<usize>, room: usize) -> Vec<usize> {
    let excess = widths.iter().sum::<usize>().saturating_sub(room);
    reduced(excess, &widths, &widths)
}

/// Share a reduction out over the columns that have a limit above zero.
fn reduced(excess: usize, limits: &[usize], widths: &[usize]) -> Vec<usize> {
    let mut left = excess;
    let mut sharing = limits.iter().filter(|limit| **limit > 0).count();
    let columns = widths.iter().zip(limits);
    let columns = columns.map(|(width, limit)| {
        if *limit == 0 {
            return *width;
        }
        // Python's `round`: a half goes to the even neighbor.
        let (share, rest) = (left / sharing, left % sharing);
        let is_up = 2 * rest > sharing || (2 * rest == sharing && share % 2 == 1);
        let share = (share + usize::from(is_up)).min(*limit);
        left -= share;
        sharing -= 1;
        width - share
    });
    columns.collect()
}

/// The lines of a cell, each as wide as the column. There are none if the column has room for the padding alone.
fn cell_lines(text: &Text, width: usize, style: Style) -> Vec<Vec<Segment>> {
    let inner = width.saturating_sub(PADDING);
    if inner == 0 {
        return Vec::new();
    }
    let side = Segment {
        text: " ".repeat(PADDING / 2),
        style,
    };
    let lines = text.wrapped(inner, Justify::Left, Overflow::Ellipsis);
    let lines = lines.into_iter().map(|line| {
        let mut segments = vec![side.clone()];
        segments.extend(line.segments_on(style));
        segments.push(side.clone());
        segments
    });
    lines.collect()
}
