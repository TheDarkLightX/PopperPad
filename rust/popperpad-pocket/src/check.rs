//! What a tree has to fulfil beyond its shape. Everything the engine relies on is established here.

use crate::tree::{
    is_name, is_say, Act, Builtin, Expr, Form, Function, Line, Loop, Statement, Target, MOST_TAKEN,
};
use crate::{refuse, Refused};
use std::collections::{BTreeMap, BTreeSet};

/// More would not be read by a person before running it.
const MAX_FUNCTIONS: usize = 100;
/// The names of a function and the values it holds while it works something out live in 256 places. A few stay free.
pub const MAX_ROOM: usize = 250;

type Checked = Result<(), Refused>;

pub fn check(functions: &[Function]) -> Checked {
    if functions.len() > MAX_FUNCTIONS {
        return refuse(
            Line(1),
            format!("a program has at most {MAX_FUNCTIONS} functions"),
        );
    }
    let mut known = BTreeMap::new();
    for function in functions {
        if !is_name(&function.name) {
            return refuse(function.line, NO_NAME);
        }
        if Builtin::of(&function.name).is_some() {
            return refuse(
                function.line,
                format!(
                    "{} is a function that is always there: choose another name",
                    function.name
                ),
            );
        }
        if known
            .insert(function.name.as_str(), function.takes.len())
            .is_some()
        {
            return refuse(
                function.line,
                format!("there are two functions called {}", function.name),
            );
        }
    }
    if !known.contains_key("main") {
        return refuse(
            Line(1),
            "the function that runs is called main: write def main(...):",
        );
    }
    functions
        .iter()
        .try_for_each(|function| Checker::new(&known, function).function(function))
}

const NO_NAME: &str =
    "a name has at most 40 letters, digits and _, and does not begin with a digit";

/// Every name a function gives a value to, in the order of the text, what it takes first.
pub fn names_of<'a>(function: &'a Function) -> Vec<&'a str> {
    fn walk<'a>(body: &'a [Statement], add: &mut dyn FnMut(&'a str)) {
        for statement in body {
            match &statement.act {
                Act::Set { targets, .. } => targets.iter().for_each(|target| {
                    if let Target::Name(name) = target {
                        add(name);
                    }
                }),
                Act::Change {
                    target: Target::Name(name),
                    ..
                } => add(name),
                Act::If { arms, other } => {
                    arms.iter().for_each(|arm| walk(&arm.body, add));
                    walk(other, add);
                }
                Act::While { body, .. } => walk(body, add),
                Act::For { names, body, .. } => {
                    names.iter().for_each(|name| add(name));
                    walk(body, add);
                }
                _ => {}
            }
        }
    }
    let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
    let mut add = |name: &'a str| {
        if seen.insert(name) {
            out.push(name);
        }
    };
    function.takes.iter().for_each(|name| add(name));
    walk(&function.body, &mut add);
    out
}

struct Checker<'a> {
    known: &'a BTreeMap<&'a str, usize>,
    names: Vec<&'a str>,
    /// The names of the lists that are being built around this place.
    inner: Vec<&'a str>,
    line: Line,
    loops: usize,
}

impl<'a> Checker<'a> {
    fn new(known: &'a BTreeMap<&'a str, usize>, function: &'a Function) -> Self {
        Self {
            known,
            names: names_of(function),
            inner: Vec::new(),
            line: function.line,
            loops: 0,
        }
    }

    fn refuse<T>(&self, say: impl Into<String>) -> Result<T, Refused> {
        refuse(self.line, say)
    }

    fn function(&mut self, function: &'a Function) -> Checked {
        let takes = &function.takes;
        if takes.len() > MOST_TAKEN {
            return self.refuse(format!(
                "a function takes at most {MOST_TAKEN} values: put them into a list"
            ));
        }
        if let Some(twice) = twice(takes) {
            return self.refuse(format!("{} takes two values called {twice}", function.name));
        }
        if self.names.len() + room::block(&function.body) > MAX_ROOM {
            return self.refuse(
                "this function has too many names and unfinished values: move a part into another",
            );
        }
        takes.iter().try_for_each(|name| self.new_name(name))?;
        self.block(&function.body)
    }

    /// A value may have the name of a function: only a name with brackets behind it is a call.
    fn new_name(&self, new: &str) -> Checked {
        if is_name(new) {
            Ok(())
        } else {
            self.refuse(NO_NAME)
        }
    }

    fn block(&mut self, body: &'a [Statement]) -> Checked {
        body.iter().try_for_each(|statement| {
            self.line = statement.line;
            self.act(&statement.act)
        })
    }

    fn looped(&mut self, body: &'a [Statement]) -> Checked {
        self.loops += 1;
        self.block(body)?;
        self.loops -= 1;
        Ok(())
    }

    fn act(&mut self, act: &'a Act) -> Checked {
        match act {
            Act::Set { targets, values } => {
                let several =
                    targets.len() > 1 && (values.len() == 1 || values.len() == targets.len());
                if !several && (targets.len(), values.len()) != (1, 1) {
                    return self.refuse("as many values as names, or one list to take apart");
                }
                self.all(values)?;
                targets.iter().try_for_each(|target| self.target(target))
            }
            Act::Change { target, value, .. } => {
                self.target(target)?;
                self.expr(value)
            }
            Act::If { arms, other } => {
                for arm in arms {
                    self.line = arm.line;
                    self.expr(&arm.test)?;
                    self.block(&arm.body)?;
                }
                self.block(other)
            }
            Act::While { test, body } => {
                self.expr(test)?;
                self.looped(body)
            }
            Act::For { names, items, body } => {
                self.loop_names(names)?;
                self.expr(items)?;
                self.looped(body)
            }
            Act::Break | Act::Continue if self.loops == 0 => {
                self.refuse("break and continue stand inside a loop")
            }
            Act::Break | Act::Continue => Ok(()),
            Act::Return(value) => self.expr(value),
            Act::Assert { test, say } => {
                if !is_say(say) {
                    return self.refuse(
                        "the text of an assert is one line of at most 200 plain characters",
                    );
                }
                self.expr(test)
            }
            Act::Do(call) => self.alone(call),
        }
    }

    /// A call on a line of its own.
    fn alone(&mut self, call: &'a Expr) -> Checked {
        let Expr::Call(name, args) = call else {
            return self.refuse("only a call can stand on a line of its own");
        };
        match Builtin::of(name) {
            Some(builtin)
                if builtin.form() == Form::Plain
                    || matches!(builtin, Builtin::Count | Builtin::Index) =>
            {
                self.refuse(format!(
                    "{name} changes nothing here: store what it gives back, like x = {name}(...)"
                ))
            }
            Some(builtin) => {
                self.count(name, builtin.takes(), args)?;
                self.all(args)
            }
            None => self.expr(call),
        }
    }

    fn target(&mut self, target: &'a Target) -> Checked {
        match target {
            Target::Name(name) => self.new_name(name),
            Target::Item(list, index) => {
                self.expr(list)?;
                self.expr(index)
            }
        }
    }

    fn loop_names(&self, names: &[String]) -> Checked {
        if names.is_empty() || names.len() > MOST_TAKEN {
            return self.refuse(format!("a loop has 1 to {MOST_TAKEN} names"));
        }
        if let Some(twice) = twice(names) {
            return self.refuse(format!("this loop has two names {twice}"));
        }
        names.iter().try_for_each(|name| self.new_name(name))
    }

    fn all(&mut self, values: &'a [Expr]) -> Checked {
        values.iter().try_for_each(|value| self.expr(value))
    }

    fn expr(&mut self, tree: &'a Expr) -> Checked {
        match tree {
            Expr::Number(_) | Expr::Truth(_) => Ok(()),
            Expr::Name(name) => self.used(name),
            Expr::List(items) => self.all(items),
            Expr::Opposite(inner) | Expr::Flip(inner) | Expr::Not(inner) => self.expr(inner),
            Expr::Math(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) | Expr::Item(a, b) => {
                self.expr(a)?;
                self.expr(b)
            }
            Expr::Compare(first, steps) => {
                self.expr(first)?;
                steps.iter().try_for_each(|step| self.expr(&step.1))
            }
            Expr::Choose { test, yes, no } => [test, yes, no]
                .into_iter()
                .try_for_each(|part| self.expr(part)),
            Expr::Slice(list, parts) => {
                self.expr(list)?;
                parts.iter().flatten().try_for_each(|part| self.expr(part))
            }
            Expr::Call(name, args) => self.call(name, args),
            Expr::Each(item, loops) => {
                let before = self.inner.len();
                loops.iter().try_for_each(|turn| self.turn(turn))?;
                self.expr(item)?;
                self.inner.truncate(before);
                Ok(())
            }
        }
    }

    fn turn(&mut self, turn: &'a Loop) -> Checked {
        self.loop_names(&turn.names)?;
        self.expr(&turn.items)?;
        self.inner.extend(turn.names.iter().map(String::as_str));
        self.all(&turn.tests)
    }

    fn used(&self, name: &str) -> Checked {
        if self.names.contains(&name) || self.inner.contains(&name) {
            return Ok(());
        }
        if self.known.contains_key(name) || Builtin::of(name).is_some() {
            return self.refuse(format!("{name} is a function: call it with {name}(...)"));
        }
        self.refuse(format!("{name} never gets a value in this function"))
    }

    fn call(&mut self, name: &str, args: &'a [Expr]) -> Checked {
        let takes = match (Builtin::of(name), self.known.get(name)) {
            (Some(builtin), _) if builtin.form() == Form::Change => {
                return self.refuse(format!(
                    "{name} gives nothing back: write it on a line of its own"
                ));
            }
            (Some(builtin), _) => builtin.takes(),
            (None, Some(takes)) => (*takes, *takes),
            (None, None) => return self.refuse(unknown(name)),
        };
        self.count(name, takes, args)?;
        self.all(args)
    }

    fn count(&self, name: &str, (least, most): (usize, usize), args: &[Expr]) -> Checked {
        if (least..=most).contains(&args.len()) {
            return Ok(());
        }
        // The list in front of a method is not one of the values in its brackets.
        let own = usize::from(name.starts_with('.'));
        let (least, most, given) = (least - own, most - own, args.len() - own);
        let takes = if least == most {
            least.to_string()
        } else {
            format!("{least} to {most}")
        };
        self.refuse(format!(
            "{name} takes {takes} values, and {given} are given"
        ))
    }
}

fn twice(names: &[String]) -> Option<&String> {
    let mut rows = names.iter().enumerate();
    rows.find(|(at, name)| names[..*at].contains(name))
        .map(|row| row.1)
}

fn unknown(name: &str) -> String {
    let say = match name {
        "print" | "open" | "input" => {
            "a program cannot reach the outside: return what you want to show"
        }
        "str" | "repr" | "chr" | "ord" | "format" => {
            "there is no text: values are numbers and lists"
        }
        "float" | "round" => "there are only whole numbers: count in thousandths",
        "dict" | "frozenset" | "Counter" | "defaultdict" => {
            "use a list with one place for each number, or a sorted list of pairs"
        }
        "map" | "filter" => "write [f(x) for x in xs if ...]",
        "tuple" => "write list(xs)",
        "append" | "clear" | "count" | "extend" | "index" | "insert" | "pop" | "reverse"
        | "sort" => "write it behind the list, like xs.append(1)",
        "sqrt" => "write isqrt(n)",
        "random" | "randint" | "randrange" | "choice" | "shuffle" => {
            "write mix(n) % size, with a new n each time"
        }
        "deque" => "use a list and a number that says where the queue begins",
        "divide" | "div" => "write a // b",
        "eval" | "exec" | "getattr" | "globals" | "type" | "isinstance" => {
            "a program cannot look at itself"
        }
        _ => "there is no such function: write it with def",
    };
    format!("{name}: {say}")
}

/// How many places a part of a function needs at once, beside those of its names. This is a rule of the language, and
/// an upper bound for what the engine really uses.
pub mod room {
    use super::{Act, Expr, Loop, Statement, Target};

    pub fn block(body: &[Statement]) -> usize {
        body.iter()
            .map(|statement| act(&statement.act))
            .max()
            .unwrap_or(0)
    }

    /// Values that stay while the next ones are worked out.
    fn row<'a>(values: impl IntoIterator<Item = &'a Expr>) -> usize {
        let needs = values
            .into_iter()
            .enumerate()
            .map(|(at, value)| at + expr(value));
        needs.max().unwrap_or(1)
    }

    fn target(target: &Target) -> usize {
        match target {
            Target::Name(_) => 0,
            Target::Item(list, index) => row([list, index]),
        }
    }

    fn act(act: &Act) -> usize {
        match act {
            Act::Set { targets, values } => {
                let held = targets.len();
                let places = targets
                    .iter()
                    .map(|place| held + target(place))
                    .max()
                    .unwrap_or(0);
                row(values).max(places)
            }
            Act::Change {
                target: place,
                value,
                ..
            } => target(place).max(3 + expr(value)),
            Act::If { arms, other } => {
                let arms = arms.iter().map(|arm| expr(&arm.test).max(block(&arm.body)));
                arms.max().unwrap_or(0).max(block(other))
            }
            Act::While { test, body } => expr(test).max(block(body)),
            Act::For { names, items, body } => {
                loop_over(items, names.len()).max(LOOP + block(body))
            }
            Act::Break | Act::Continue => 0,
            Act::Return(value) | Act::Do(value) | Act::Assert { test: value, .. } => expr(value),
        }
    }

    /// Where a loop is, where it ends and how far it goes at once.
    const LOOP: usize = 3;

    fn loop_over(items: &Expr, names: usize) -> usize {
        // A range that is given only its end puts the beginning before it.
        (1 + expr(items)).max(LOOP + names)
    }

    fn expr(tree: &Expr) -> usize {
        match tree {
            Expr::Number(_) | Expr::Truth(_) | Expr::Name(_) => 1,
            Expr::List(items) => 1 + items.iter().map(expr).max().unwrap_or(0),
            Expr::Opposite(inner) | Expr::Flip(inner) | Expr::Not(inner) => expr(inner),
            Expr::Math(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) | Expr::Item(a, b) => {
                row([&**a, &**b])
            }
            // Both sides and the answer.
            Expr::Compare(first, steps) => {
                1 + row([&**first]
                    .into_iter()
                    .chain(steps.iter().map(|step| &step.1)))
            }
            Expr::Choose { test, yes, no } => expr(test).max(expr(yes)).max(expr(no)),
            Expr::Slice(list, parts) => {
                let parts = parts.iter().enumerate();
                let parts = parts.map(|(at, part)| 1 + at + part.as_deref().map_or(1, expr));
                parts.max().unwrap_or(0).max(expr(list))
            }
            Expr::Call(_, args) => match &args[..] {
                [Expr::Each(item, loops)] => 1 + each(item, loops),
                _ => row(args),
            },
            Expr::Each(item, loops) => 1 + each(item, loops),
        }
    }

    fn each(item: &Expr, loops: &[Loop]) -> usize {
        let Some((turn, rest)) = loops.split_first() else {
            return expr(item);
        };
        let held = LOOP + turn.names.len();
        let tests = turn.tests.iter().map(expr).max().unwrap_or(0);
        loop_over(&turn.items, 2 * turn.names.len()).max(held + tests.max(each(item, rest)))
    }
}
