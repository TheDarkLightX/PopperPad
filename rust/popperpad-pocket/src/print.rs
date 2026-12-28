//! A tree as text that a person can read and change. Reading that text gives the same tree again.

use crate::parse::hold;
use crate::tree::{Act, Builtin, Expr, Form, Function, Loop, Statement, Target};
use std::fmt::Write as _;

/// Lines are broken here, so that a program can be read next to something else.
const WIDE: usize = 88;
/// How far to the right the rest of a broken line begins at most. Without this, a long list in a deep block would take
/// up far more text than it has.
const MOST_INDENT: usize = 48;

pub fn print(functions: &[Function]) -> String {
    let mut long = String::new();
    for function in functions {
        if !long.is_empty() {
            long.push_str("\n\n");
        }
        let _ = writeln!(
            long,
            "def {}({}):",
            function.name,
            function.takes.join(", ")
        );
        block(&function.body, 1, &mut long);
    }
    let mut out = String::with_capacity(long.len());
    for line in long.lines() {
        wrap(line, &mut out);
        out.push('\n');
    }
    out
}

/// Breaks a line that is too wide. A line can only go on inside brackets. The best place there is behind a comma or
/// before one of these words, and otherwise any space will do.
fn wrap(line: &str, out: &mut String) {
    const WORDS: [&str; 5] = ["for ", "if ", "else ", "and ", "or "];
    let spaces = line.len() - line.trim_start_matches(' ').len();
    let indent = (spaces + 8).min(MOST_INDENT);
    let (mut begin, mut width) = (0, 0);
    let (mut best, mut space) = (None, None);
    let (mut open, mut quoted, mut before) = (0, false, ' ');
    for (at, letter) in line.char_indices() {
        match letter {
            // In the text of an assert, a quote that does not end it has a backslash in front.
            '"' if before != '\\' => {
                quoted = !quoted;
                // The text stays whole, and breaking the test in front of it would not help.
                (best, space) = (None, None);
            }
            _ if quoted => {}
            '(' | '[' => open += 1,
            ')' | ']' => open -= 1,
            ' ' if open > 0 => {
                let rest = &line[at + 1..];
                let good = before == ',' || WORDS.iter().any(|word| rest.starts_with(word));
                *(if good { &mut best } else { &mut space }) = Some(at);
            }
            _ => {}
        }
        // Two backslashes are one, and what follows them is not marked.
        before = if letter == '\\' && before == '\\' {
            ' '
        } else {
            letter
        };
        width += 1;
        if width <= WIDE {
            continue;
        }
        if let Some(cut) = best.take().or_else(|| space.take()) {
            out.push_str(&line[begin..cut]);
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', indent));
            begin = cut + 1;
            width = indent + line[begin..=at].chars().count();
            space = space.filter(|space| *space > cut);
        }
    }
    out.push_str(&line[begin..]);
}

fn block(body: &[Statement], level: usize, out: &mut String) {
    if body.is_empty() {
        begin(level, out);
        out.push_str("pass\n");
    }
    for statement in body {
        begin(level, out);
        act(&statement.act, level, out);
    }
}

fn begin(level: usize, out: &mut String) {
    for _ in 0..level {
        out.push_str("    ");
    }
}

fn act(act: &Act, level: usize, out: &mut String) {
    match act {
        Act::Set { targets, values } => {
            join(targets, out, target);
            out.push_str(" = ");
            join(values, out, value);
        }
        Act::Change {
            target: place,
            by,
            value: amount,
        } => {
            target(place, out);
            let _ = write!(out, " {}= ", by.sign());
            value(amount, out);
        }
        Act::If { arms, other } => {
            for (at, arm) in arms.iter().enumerate() {
                if at > 0 {
                    begin(level, out);
                    out.push_str("el");
                }
                out.push_str("if ");
                value(&arm.test, out);
                out.push_str(":\n");
                block(&arm.body, level + 1, out);
            }
            if !other.is_empty() {
                begin(level, out);
                out.push_str("else:\n");
                block(other, level + 1, out);
            }
            return;
        }
        Act::While { test, body } => {
            out.push_str("while ");
            value(test, out);
            out.push_str(":\n");
            return block(body, level + 1, out);
        }
        Act::For { names, items, body } => {
            let _ = write!(out, "for {} in ", names.join(", "));
            value(items, out);
            out.push_str(":\n");
            return block(body, level + 1, out);
        }
        Act::Break => out.push_str("break"),
        Act::Continue => out.push_str("continue"),
        Act::Return(result) => {
            out.push_str("return ");
            value(result, out);
        }
        Act::Assert { test, say } => {
            out.push_str("assert ");
            value(test, out);
            if !say.is_empty() {
                let say = say.replace('\\', "\\\\").replace('"', "\\\"");
                let _ = write!(out, ", \"{say}\"");
            }
        }
        Act::Do(call) => value(call, out),
    }
    out.push('\n');
}

fn join<T>(items: &[T], out: &mut String, print: fn(&T, &mut String)) {
    for (at, item) in items.iter().enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        print(item, out);
    }
}

fn target(target: &Target, out: &mut String) {
    match target {
        Target::Name(name) => out.push_str(name),
        Target::Item(list, index) => item(list, index, out),
    }
}

fn item(list: &Expr, index: &Expr, out: &mut String) {
    expr(list, hold::ITEM, out);
    out.push('[');
    value(index, out);
    out.push(']');
}

fn value(tree: &Expr, out: &mut String) {
    expr(tree, hold::CHOICE, out);
}

/// How tightly an expression holds together by itself.
fn holds(tree: &Expr) -> u8 {
    match tree {
        Expr::Choose { .. } => hold::CHOICE,
        Expr::Or(..) => hold::OR,
        Expr::And(..) => hold::AND,
        Expr::Not(_) => hold::NOT,
        Expr::Compare(..) => hold::COMPARE,
        Expr::Math(math, ..) => math.hold(),
        Expr::Opposite(_) | Expr::Flip(_) => hold::SIGN,
        _ => hold::ITEM,
    }
}

/// `least` is how tightly the place around it needs it to hold. Anything looser gets brackets.
fn expr(tree: &Expr, least: u8, out: &mut String) {
    let own = holds(tree);
    if own < least {
        out.push('(');
        value(tree, out);
        out.push(')');
        return;
    }
    let mut sides = |a: &Expr, sign: &str, b: &Expr, (left, right): (u8, u8)| {
        expr(a, left, out);
        let _ = write!(out, " {sign} ");
        expr(b, right, out);
    };
    match tree {
        Expr::Number(number) => {
            let _ = write!(out, "{number}");
        }
        Expr::Truth(truth) => out.push_str(if *truth { "True" } else { "False" }),
        Expr::Name(name) => out.push_str(name),
        Expr::List(items) => {
            out.push('[');
            join(items, out, value);
            out.push(']');
        }
        Expr::Opposite(inner) => {
            out.push('-');
            expr(inner, own, out);
        }
        Expr::Flip(inner) => {
            out.push('~');
            expr(inner, own, out);
        }
        Expr::Not(inner) => {
            out.push_str("not ");
            expr(inner, own, out);
        }
        // A sign may follow at once: 2 ** -x.
        Expr::Math(math, a, b) if own == hold::POWER => {
            sides(a, math.sign(), b, (own + 1, hold::SIGN))
        }
        Expr::Math(math, a, b) => sides(a, math.sign(), b, (own, own + 1)),
        Expr::And(a, b) => sides(a, "and", b, (own, own + 1)),
        Expr::Or(a, b) => sides(a, "or", b, (own, own + 1)),
        Expr::Compare(first, steps) => {
            expr(first, own + 1, out);
            for (order, next) in steps {
                let _ = write!(out, " {} ", order.sign());
                expr(next, own + 1, out);
            }
        }
        Expr::Choose { test, yes, no } => {
            expr(yes, hold::OR, out);
            out.push_str(" if ");
            expr(test, hold::OR, out);
            out.push_str(" else ");
            value(no, out);
        }
        Expr::Item(list, index) => item(list, index, out),
        Expr::Slice(list, [from, to, step]) => {
            expr(list, hold::ITEM, out);
            out.push('[');
            part(from.as_deref(), out);
            out.push(':');
            part(to.as_deref(), out);
            if step.is_some() {
                out.push(':');
                part(step.as_deref(), out);
            }
            out.push(']');
        }
        Expr::Call(name, args) => call(name, args, out),
        Expr::Each(inner, loops) => {
            out.push('[');
            each(inner, loops, out);
            out.push(']');
        }
    }
}

fn part(part: Option<&Expr>, out: &mut String) {
    if let Some(part) = part {
        value(part, out);
    }
}

fn call(name: &str, args: &[Expr], out: &mut String) {
    let builtin = Builtin::of(name);
    let mut args = args;
    if let (Some(Form::Method | Form::Change), Some((list, rest))) =
        (builtin.map(Builtin::form), args.split_first())
    {
        expr(list, hold::ITEM, out);
        args = rest;
    }
    out.push_str(name);
    out.push('(');
    match args {
        [Expr::Each(inner, loops)] if builtin.is_some_and(Builtin::folds) => {
            each(inner, loops, out)
        }
        _ => join(args, out, value),
    }
    out.push(')');
}

fn each(inner: &Expr, loops: &[Loop], out: &mut String) {
    value(inner, out);
    for turn in loops {
        let _ = write!(out, " for {} in ", turn.names.join(", "));
        expr(&turn.items, hold::OR, out);
        for test in &turn.tests {
            out.push_str(" if ");
            expr(test, hold::OR, out);
        }
    }
}
