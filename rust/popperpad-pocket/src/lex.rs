//! Source text into words, with the line of each.

use crate::tree::Line;
use crate::{refuse, Refused};

/// Larger than the printed text of any program that fits into [`crate::MAX_PROGRAM`]. The longest we know is 19 times as
/// long as its stored form: thousands of empty `elif` in the deepest block.
pub const MAX_SOURCE: usize = 1 << 21;

#[derive(Debug, Clone, PartialEq)]
pub enum Word {
    Name(String),
    Number(i64),
    Text(String),
    Sign(&'static str),
    NewLine,
    Indent,
    Dedent,
    End,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub line: Line,
    pub word: Word,
}

/// Longer signs first, so that `**=` is not read as `**` and `=`.
const SIGNS: [&str; 46] = [
    "**=", "//=", "<<=", ">>=", "**", "//", "<<", ">>", "==", "!=", "<=", ">=", "+=", "-=", "*=",
    "/=", "%=", "&=", "|=", "^=", "->", ":=", "+", "-", "*", "/", "%", "&", "|", "^", "~", "<",
    ">", "=", "(", ")", "[", "]", "{", "}", ",", ":", ".", ";", "@", "!",
];

struct Lexer<'a> {
    text: &'a str,
    at: usize,
    line: u32,
    /// The lines of the brackets that are open. Inside them a line may go on.
    open: Vec<u32>,
    indents: Vec<usize>,
    out: Vec<Token>,
}

pub fn lex(source: &str) -> Result<Vec<Token>, Refused> {
    if source.len() > MAX_SOURCE {
        return refuse(Line(1), "this text is too long for a program");
    }
    let mut lexer = Lexer {
        text: source.strip_prefix('\u{feff}').unwrap_or(source),
        at: 0,
        line: 1,
        open: Vec::new(),
        indents: vec![0],
        out: Vec::new(),
    };
    while lexer.at < lexer.text.len() {
        if lexer.open.is_empty() && lexer.starts_line() {
            lexer.indentation()?;
        }
        lexer.rest_of_line()?;
    }
    if let Some(line) = lexer.open.last() {
        return refuse(Line(*line), "a bracket opens here and never closes");
    }
    lexer.end_line();
    while lexer.indents.pop().is_some_and(|width| width > 0) {
        lexer.push(Word::Dedent);
    }
    lexer.push(Word::End);
    Ok(lexer.out)
}

impl Lexer<'_> {
    fn push(&mut self, word: Word) {
        let line = Line(self.line);
        self.out.push(Token { line, word });
    }

    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn starts_line(&self) -> bool {
        self.at == 0 || self.text.as_bytes()[self.at - 1] == b'\n'
    }

    fn refuse<T>(&self, say: impl Into<String>) -> Result<T, Refused> {
        refuse(Line(self.line), say)
    }

    fn end_line(&mut self) {
        let empty = self
            .out
            .last()
            .is_none_or(|token| matches!(token.word, Word::NewLine | Word::Indent | Word::Dedent));
        if !empty {
            self.push(Word::NewLine);
        }
    }

    fn indentation(&mut self) -> Result<(), Refused> {
        let width = self.rest().len() - self.rest().trim_start_matches(' ').len();
        let rest = &self.rest()[width..];
        let blank = rest.trim_start_matches([' ', '\t', '\r']);
        if blank.is_empty() || blank.starts_with(['\n', '#']) {
            return Ok(());
        }
        if rest.starts_with('\t') {
            return self.refuse("a line begins with a tab: use four spaces for each level");
        }
        self.at += width;
        let now = *self
            .indents
            .last()
            .expect("the first level stays until the end");
        if width > now {
            self.indents.push(width);
            self.push(Word::Indent);
        }
        while self.indents.last().is_some_and(|level| *level > width) {
            self.indents.pop();
            self.push(Word::Dedent);
        }
        if self.indents.last() != Some(&width) {
            return self
                .refuse("this line does not begin below any line above it: count its spaces");
        }
        Ok(())
    }

    /// Reads words up to and including the end of the line.
    fn rest_of_line(&mut self) -> Result<(), Refused> {
        while let Some(next) = self.peek() {
            match next {
                '\n' => {
                    self.at += 1;
                    if self.open.is_empty() {
                        self.end_line();
                    }
                    self.line += 1;
                    return Ok(());
                }
                ' ' | '\t' | '\r' => self.at += 1,
                '#' => self.at += self.rest().find('\n').unwrap_or(self.rest().len()),
                '\\' => self.continuation()?,
                '"' | '\'' => self.string()?,
                '0'..='9' => self.number()?,
                'a'..='z' | 'A'..='Z' | '_' => self.name()?,
                _ => self.sign(next)?,
            }
        }
        Ok(())
    }

    /// A backslash at the end of a line.
    fn continuation(&mut self) -> Result<(), Refused> {
        let rest = self.rest()[1..].trim_start_matches('\r');
        if !rest.starts_with('\n') {
            return self.refuse("a backslash can only stand at the end of a line");
        }
        self.at = self.text.len() - rest.len() + 1;
        self.line += 1;
        Ok(())
    }

    fn name(&mut self) -> Result<(), Refused> {
        let rest = self.rest();
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let name = rest[..end.unwrap_or(rest.len())].to_owned();
        if rest[name.len()..].starts_with(['"', '\'']) {
            return self.refuse(
                "a text can only be a plain \"...\": there is nothing to fill in or decode",
            );
        }
        self.at += name.len();
        self.push(Word::Name(name));
        Ok(())
    }

    fn number(&mut self) -> Result<(), Refused> {
        let rest = self.rest();
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        let literal = &rest[..end.unwrap_or(rest.len())];
        let after = &rest.as_bytes()[literal.len()..];
        let fraction =
            after.first() == Some(&b'.') && after.get(1).is_none_or(|c| !c.is_ascii_alphabetic());
        let (digits, base) = match literal.get(..2) {
            Some("0x" | "0X") => (&literal[2..], 16),
            Some("0b" | "0B") => (&literal[2..], 2),
            Some("0o" | "0O") => (&literal[2..], 8),
            _ => (literal, 10),
        };
        let digits = digits.replace('_', "");
        let scientific = base == 10 && digits.contains(['e', 'E']);
        if fraction || scientific {
            return self.refuse(
                "only whole numbers exist here: count in thousandths, for example 1500 for 1.5",
            );
        }
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(base)) {
            return self.refuse("this is neither a number nor a name: a name begins with a letter");
        }
        let Ok(number) = i64::from_str_radix(&digits, base) else {
            return self.refuse("the largest number is 9223372036854775807");
        };
        self.at += literal.len();
        self.push(Word::Number(number));
        Ok(())
    }

    fn string(&mut self) -> Result<(), Refused> {
        let rest = self.rest();
        let quote = &rest[..1];
        let long = rest.starts_with(&quote.repeat(3));
        let quote = if long {
            quote.repeat(3)
        } else {
            quote.to_owned()
        };
        let line = self.line;
        self.at += quote.len();
        let mut text = String::new();
        loop {
            if self.rest().starts_with(&quote) {
                self.at += quote.len();
                break;
            }
            let Some(next) = self.peek().filter(|next| long || *next != '\n') else {
                return refuse(
                    Line(line),
                    "a text begins here and never ends: close it with the same quote",
                );
            };
            self.at += next.len_utf8();
            match next {
                '\n' => self.line += 1,
                '\\' => {
                    let Some(escaped @ ('\\' | '"' | '\'')) = self.peek() else {
                        return self.refuse(
                            "in a text, a backslash can only stand before a quote or a backslash",
                        );
                    };
                    self.at += 1;
                    text.push(escaped);
                    continue;
                }
                _ => {}
            }
            text.push(next);
        }
        let line = Line(line);
        self.out.push(Token {
            line,
            word: Word::Text(text),
        });
        Ok(())
    }

    fn sign(&mut self, next: char) -> Result<(), Refused> {
        let Some(sign) = SIGNS.into_iter().find(|sign| self.rest().starts_with(sign)) else {
            return self.refuse(format!("the character {next:?} means nothing here"));
        };
        match sign {
            "(" | "[" | "{" => self.open.push(self.line),
            ")" | "]" | "}" if self.open.pop().is_none() => {
                return self.refuse(format!("this {sign} closes nothing"));
            }
            _ => {}
        }
        self.at += sign.len();
        self.push(Word::Sign(sign));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(source: &str) -> Vec<Word> {
        lex(source)
            .unwrap()
            .into_iter()
            .map(|token| token.word)
            .collect()
    }

    #[test]
    fn blocks_follow_the_spaces() {
        let source = "a:\n  b\n\n  # note\n    # note\n  c\nd";
        let name = |name: &str| Word::Name(name.into());
        assert_eq!(
            words(source),
            [
                name("a"),
                Word::Sign(":"),
                Word::NewLine,
                Word::Indent,
                name("b"),
                Word::NewLine,
                name("c"),
                Word::NewLine,
                Word::Dedent,
                name("d"),
                Word::NewLine,
                Word::End,
            ]
        );
    }

    #[test]
    fn lines_go_on_in_brackets_and_after_a_backslash() {
        let tokens = lex("(a,\r\n  # note\n b)\nc \\\n d").unwrap();
        let count = |word: &Word| tokens.iter().filter(|token| token.word == *word).count();
        assert_eq!((count(&Word::NewLine), count(&Word::Indent)), (2, 0));
        assert_eq!(tokens.last().unwrap().line.0, 5);
    }

    #[test]
    fn numbers_in_every_base_up_to_the_largest() {
        let source = "0xff 0b101 0o17 1_000 9223372036854775807 007";
        let numbers = [255, 5, 15, 1000, i64::MAX, 7].map(Word::Number);
        assert_eq!(words(source)[..6], numbers);
        for wrong in [
            "9223372036854775808",
            "1.5",
            "1.",
            "1e9",
            "0x",
            "12ab",
            "0b2",
        ] {
            assert!(lex(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn hostile_text_is_refused_not_a_panic() {
        for wrong in [
            "\t a",
            "a\n  b\n c",
            ")",
            "(",
            "'abc",
            "\"\"\"abc",
            "'\\n'",
            "é",
            "$",
            "\\ a",
            "f'x'",
            "?",
        ] {
            assert!(lex(wrong).is_err(), "{wrong:?}");
        }
        for fine in ["", "\n", "#", "\u{feff}a", "a\\\n", "'\\''", "\\\n"] {
            assert!(lex(fine).is_ok(), "{fine:?}");
        }
        assert!(lex(&" ".repeat(MAX_SOURCE + 1)).is_err());
    }
}
