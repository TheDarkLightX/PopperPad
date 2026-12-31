//! The form of a program that is hashed, sent and stored.
//!
//! `{"pocket": 1, "functions": [{"name": "main", "takes": ["n"], "code": [...]}]}`
//!
//! `code` is the tree written flat, each part before the parts it is made of, so that a program fits into a line of a
//! feed, which nests at most 16 deep and holds no negative numbers. `x = xs[0] + 1` is `"=", "x", "+", "[]", "xs", 0, 1`.
//!
//! - values: a number, `"9007199254740992"` for one that needs more than 53 bits, `"True"`, `"False"`, a name,
//!   `"[" item... "]"`, `"-x" a`, `"~" a`, `"not" a`, `"+" a b` and so for every sign, `"and" a b`, `"or" a b`,
//!   `"<" a b`, `"<>" a "<" b "<=" c "."` for two or more comparisons, `"?" test yes no`, `"[]" list index`,
//!   `"[:]" list from to step` with `""` for a part that is not given, `"(" name value... ")"`,
//!   `"[for" item ("for" name... "in" items ("if" test)...)... "]"`
//! - steps: `"=" target value`, `"=," target... "=" value... "."`, `"+=" target value`,
//!   `"if" test step... ("elif" test step...)... ("else" step...) "."`, `"while" test step... "."`,
//!   `"for" name... "in" items step... "."`, `"break"`, `"continue"`, `"return" value`, `"assert" test text`,
//!   and a call by itself

use crate::parse::{MAX_BLOCKS, MAX_NEST};
use crate::tree::{Act, Arm, Expr, Function, Line, Loop, Math, Order, Statement, Target};
use crate::{refuse, Refused, MAX_PROGRAM, TOO_LONG};
use popperpad_core::{object, Json};

/// The version of the language and of its prices.
pub const VERSION: u64 = 1;
/// Larger numbers travel as text, because not every reader of JSON keeps their last digits.
const MAX_PLAIN: i64 = (1 << 53) - 1;

// --- writing ---

pub fn write(functions: &[Function]) -> Json {
    let functions: Vec<Json> = functions
        .iter()
        .map(|function| {
            let mut code = Vec::new();
            put_block(&function.body, &mut code);
            object! {"name" => &function.name, "takes" => function.takes.clone(), "code" => code}
        })
        .collect();
    object! {"pocket" => VERSION, "functions" => functions}
}

fn put_block(body: &[Statement], out: &mut Vec<Json>) {
    for statement in body {
        put_act(&statement.act, out);
    }
}

fn put_act(act: &Act, out: &mut Vec<Json>) {
    match act {
        Act::Set { targets, values } => {
            if let ([target], [value]) = (&targets[..], &values[..]) {
                out.push("=".into());
                put_target(target, out);
                return put(value, out);
            }
            out.push("=,".into());
            targets.iter().for_each(|target| put_target(target, out));
            out.push("=".into());
            put_all(values, out);
        }
        Act::Change { target, by, value } => {
            out.push(format!("{}=", by.sign()).into());
            put_target(target, out);
            return put(value, out);
        }
        Act::If { arms, other } => {
            for (at, arm) in arms.iter().enumerate() {
                out.push(if at == 0 { "if" } else { "elif" }.into());
                put(&arm.test, out);
                put_block(&arm.body, out);
            }
            if !other.is_empty() {
                out.push("else".into());
                put_block(other, out);
            }
        }
        Act::While { test, body } => {
            out.push("while".into());
            put(test, out);
            put_block(body, out);
        }
        Act::For { names, items, body } => {
            put_names(names, out);
            put(items, out);
            put_block(body, out);
        }
        Act::Break => return out.push("break".into()),
        Act::Continue => return out.push("continue".into()),
        Act::Return(value) => {
            out.push("return".into());
            return put(value, out);
        }
        Act::Assert { test, say } => {
            out.push("assert".into());
            put(test, out);
            return out.push(say.into());
        }
        Act::Do(call) => return put(call, out),
    }
    out.push(".".into());
}

fn put_target(target: &Target, out: &mut Vec<Json>) {
    match target {
        Target::Name(name) => out.push(name.into()),
        Target::Item(list, index) => {
            out.push("[]".into());
            put(list, out);
            put(index, out);
        }
    }
}

fn put_names(names: &[String], out: &mut Vec<Json>) {
    out.push("for".into());
    out.extend(names.iter().map(Json::from));
    out.push("in".into());
}

fn put_all(values: &[Expr], out: &mut Vec<Json>) {
    values.iter().for_each(|value| put(value, out));
}

fn put(tree: &Expr, out: &mut Vec<Json>) {
    let mut pair = |sign: &str, a: &Expr, b: &Expr| {
        out.push(sign.into());
        put(a, out);
        put(b, out);
    };
    match tree {
        Expr::Number(number) if *number <= MAX_PLAIN => out.push((*number).into()),
        Expr::Number(number) => out.push(number.to_string().into()),
        Expr::Truth(truth) => out.push(if *truth { "True" } else { "False" }.into()),
        Expr::Name(name) => out.push(name.into()),
        Expr::List(items) => {
            out.push("[".into());
            put_all(items, out);
            out.push("]".into());
        }
        Expr::Opposite(inner) | Expr::Flip(inner) | Expr::Not(inner) => {
            let sign = match tree {
                Expr::Opposite(_) => "-x",
                Expr::Flip(_) => "~",
                _ => "not",
            };
            out.push(sign.into());
            put(inner, out);
        }
        Expr::Math(math, a, b) => pair(math.sign(), a, b),
        Expr::And(a, b) => pair("and", a, b),
        Expr::Or(a, b) => pair("or", a, b),
        Expr::Item(list, index) => pair("[]", list, index),
        Expr::Compare(first, steps) => {
            if let [(order, next)] = &steps[..] {
                return pair(order.sign(), first, next);
            }
            out.push("<>".into());
            put(first, out);
            for (order, next) in steps {
                out.push(order.sign().into());
                put(next, out);
            }
            out.push(".".into());
        }
        Expr::Choose { test, yes, no } => {
            out.push("?".into());
            [test, yes, no].into_iter().for_each(|part| put(part, out));
        }
        Expr::Slice(list, parts) => {
            out.push("[:]".into());
            put(list, out);
            for part in parts {
                match part {
                    Some(part) => put(part, out),
                    None => out.push("".into()),
                }
            }
        }
        Expr::Call(name, args) => {
            out.push("(".into());
            out.push(name.into());
            put_all(args, out);
            out.push(")".into());
        }
        Expr::Each(item, loops) => {
            out.push("[for".into());
            put(item, out);
            for turn in loops {
                put_names(&turn.names, out);
                put(&turn.items, out);
                for test in &turn.tests {
                    out.push("if".into());
                    put(test, out);
                }
            }
            out.push("]".into());
        }
    }
}

// --- reading ---

type Read<T> = Result<T, Refused>;

fn damaged<T>() -> Read<T> {
    refuse(Line(0), "this program is damaged: ask for it again")
}

/// Reads the shape only. [`crate::Program::from_json`] then prints and compiles what was read, and compares.
pub fn read(program: &Json) -> Read<Vec<Function>> {
    let Some([version, functions]) = fields(program, ["pocket", "functions"]) else {
        return damaged();
    };
    if version.as_u64() != Some(VERSION) {
        return refuse(
            Line(0),
            "this program was written for another version of the language",
        );
    }
    let functions = functions.as_array().map_or_else(damaged, Ok)?;
    let long = |part: &Json, name| {
        part.get(name)
            .and_then(Json::as_array)
            .map_or(0, <[Json]>::len)
    };
    let parts = functions
        .iter()
        .map(|part| 1 + long(part, "takes") + long(part, "code"));
    // Every part takes a comma and at least one more byte.
    if parts.sum::<usize>() > MAX_PROGRAM / 2 {
        return refuse(Line(0), TOO_LONG);
    }
    let functions = functions.iter().map(|function| {
        let Some([name, takes, code]) = fields(function, ["name", "takes", "code"]) else {
            return damaged();
        };
        let (Some(name), Some(takes), Some(code)) =
            (name.as_str(), takes.as_array(), code.as_array())
        else {
            return damaged();
        };
        let takes = takes.iter().map(|name| name.as_str().map(str::to_owned));
        let mut reader = Reader { code, at: 0 };
        let body = reader.block(0)?;
        if reader.at != code.len() {
            return damaged();
        }
        Ok(Function {
            line: Line(0),
            name: name.to_owned(),
            takes: takes.collect::<Option<_>>().map_or_else(damaged, Ok)?,
            body,
        })
    });
    functions.collect()
}

fn fields<'a, const N: usize>(value: &'a Json, names: [&str; N]) -> Option<[&'a Json; N]> {
    let map = value.as_object().filter(|map| map.len() == N)?;
    let found = names.map(|name| map.get(name));
    found
        .iter()
        .all(Option::is_some)
        .then(|| found.map(|value| value.expect("all are there")))
}

struct Reader<'a> {
    code: &'a [Json],
    at: usize,
}

impl<'a> Reader<'a> {
    /// The next word, or "" for a number and at the end.
    fn word(&self) -> &'a str {
        self.code.get(self.at).and_then(Json::as_str).unwrap_or("")
    }

    fn take(&mut self, word: &str) -> bool {
        let found = self.word() == word;
        self.at += usize::from(found);
        found
    }

    /// Steps up to a word that begins none.
    fn block(&mut self, level: usize) -> Read<Vec<Statement>> {
        if level > MAX_BLOCKS {
            return damaged();
        }
        let mut out = Vec::new();
        while self.at < self.code.len() && !matches!(self.word(), "." | "elif" | "else") {
            let act = self.act(level + 1)?;
            out.push(Statement { line: Line(0), act });
        }
        Ok(out)
    }

    fn end(&mut self) -> Read<()> {
        if self.take(".") {
            Ok(())
        } else {
            damaged()
        }
    }

    fn act(&mut self, level: usize) -> Read<Act> {
        let word = self.word();
        if word == "(" {
            return Ok(Act::Do(self.value()?));
        }
        self.at += 1;
        Ok(match word {
            "=" => Act::Set {
                targets: vec![self.target()?],
                values: vec![self.value()?],
            },
            "=," => {
                let (mut targets, mut values) = (Vec::new(), Vec::new());
                while !self.take("=") {
                    targets.push(self.target()?);
                }
                while !self.take(".") {
                    values.push(self.value()?);
                }
                Act::Set { targets, values }
            }
            "if" => {
                let (mut arms, mut other) = (Vec::new(), Vec::new());
                loop {
                    let (test, body) = (self.value()?, self.block(level)?);
                    arms.push(Arm {
                        line: Line(0),
                        test,
                        body,
                    });
                    if self.take("elif") {
                        continue;
                    }
                    if self.take("else") {
                        other = self.block(level)?;
                    }
                    self.end()?;
                    break Act::If { arms, other };
                }
            }
            "while" => {
                let (test, body) = (self.value()?, self.block(level)?);
                self.end()?;
                Act::While { test, body }
            }
            "for" => {
                let (names, items) = (self.names()?, self.value()?);
                let body = self.block(level)?;
                self.end()?;
                Act::For { names, items, body }
            }
            "break" => Act::Break,
            "continue" => Act::Continue,
            "return" => Act::Return(self.value()?),
            "assert" => {
                let test = self.value()?;
                let say = self.code.get(self.at).and_then(Json::as_str);
                self.at += 1;
                let say = say.map_or_else(damaged, Ok)?.to_owned();
                Act::Assert { test, say }
            }
            _ => {
                let Some(by) = word.strip_suffix('=').and_then(Math::of) else {
                    return damaged();
                };
                let (target, value) = (self.target()?, self.value()?);
                Act::Change { target, by, value }
            }
        })
    }

    fn target(&mut self) -> Read<Target> {
        match self.value()? {
            Expr::Name(name) => Ok(Target::Name(name)),
            Expr::Item(list, index) => Ok(Target::Item(*list, *index)),
            _ => damaged(),
        }
    }

    fn names(&mut self) -> Read<Vec<String>> {
        let mut names = Vec::new();
        while !self.take("in") {
            let name = self.word();
            if name.is_empty() {
                return damaged();
            }
            self.at += 1;
            names.push(name.to_owned());
        }
        Ok(names)
    }

    fn value(&mut self) -> Read<Expr> {
        self.expr(1)
    }

    /// Each level of an expression is one level of the stack.
    fn expr(&mut self, depth: usize) -> Read<Expr> {
        let Some(item) = self.code.get(self.at).filter(|_| depth <= MAX_NEST) else {
            return damaged();
        };
        self.at += 1;
        let Some(word) = item.as_str() else {
            let number = item.as_u64().and_then(|number| i64::try_from(number).ok());
            return number.map_or_else(damaged, |number| Ok(Expr::Number(number)));
        };
        let depth = depth + 1;
        let mut inner = || self.expr(depth).map(Box::new);
        Ok(match word {
            "True" | "False" => Expr::Truth(word == "True"),
            "-x" => Expr::Opposite(inner()?),
            "~" => Expr::Flip(inner()?),
            "not" => Expr::Not(inner()?),
            "and" => Expr::And(inner()?, inner()?),
            "or" => Expr::Or(inner()?, inner()?),
            "[]" => Expr::Item(inner()?, inner()?),
            "?" => Expr::Choose {
                test: inner()?,
                yes: inner()?,
                no: inner()?,
            },
            "[:]" => {
                let list = inner()?;
                let mut parts = [None, None, None];
                for part in &mut parts {
                    if self.code.get(self.at).and_then(Json::as_str) == Some("") {
                        self.at += 1;
                    } else {
                        *part = Some(Box::new(self.expr(depth)?));
                    }
                }
                Expr::Slice(list, parts)
            }
            "<>" => {
                let (first, mut steps) = (inner()?, Vec::new());
                while !self.take(".") {
                    let order = Order::of(self.word()).map_or_else(damaged, Ok)?;
                    self.at += 1;
                    steps.push((order, self.expr(depth)?));
                }
                Expr::Compare(first, steps)
            }
            "[" => Expr::List(self.values("]", depth)?),
            "(" => {
                let name = self.word().to_owned();
                self.at += 1;
                Expr::Call(name, self.values(")", depth)?)
            }
            "[for" => {
                let (item, mut loops) = (inner()?, Vec::new());
                while !self.take("]") {
                    if !self.take("for") {
                        return damaged();
                    }
                    let (names, items) = (self.names()?, self.expr(depth)?);
                    let mut tests = Vec::new();
                    while self.take("if") {
                        tests.push(self.expr(depth)?);
                    }
                    loops.push(Loop {
                        names,
                        items,
                        tests,
                    });
                }
                Expr::Each(item, loops)
            }
            _ => {
                if let Some(math) = Math::of(word) {
                    return Ok(Expr::Math(math, inner()?, inner()?));
                }
                if let Some(order) = Order::of(word) {
                    let first = inner()?;
                    return Ok(Expr::Compare(first, vec![(order, self.expr(depth)?)]));
                }
                if word.starts_with(|first: char| first.is_ascii_digit()) {
                    return word
                        .parse()
                        .map_or_else(|_| damaged(), |number| Ok(Expr::Number(number)));
                }
                Expr::Name(word.to_owned())
            }
        })
    }

    fn values(&mut self, end: &str, depth: usize) -> Read<Vec<Expr>> {
        let mut out = Vec::new();
        while !self.take(end) {
            out.push(self.expr(depth)?);
        }
        Ok(out)
    }
}
