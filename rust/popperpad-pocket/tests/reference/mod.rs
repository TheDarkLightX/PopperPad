//! The language again, as plainly as possible: a walk over the stored form of a program. It shares nothing with the
//! engine but the list of prices, so the two check each other.

use popperpad_core::Json;
use popperpad_pocket::{price, Value, FREE_CELLS, LIST_CELLS, MAX_CALLS, MAX_LISTS};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Value, fuel, memory.
    Ran(Value, u64, u64),
    Fault,
    OutOfFuel,
    OutOfMemory,
}

// --- the tree ---

enum Expr {
    Number(i64),
    Name(String),
    List(Vec<Expr>),
    One(String, Box<Expr>),
    Two(String, Box<Expr>, Box<Expr>),
    Chain(Vec<Expr>, Vec<String>),
    Choose(Box<[Expr; 3]>),
    Slice(Box<Expr>, Vec<Option<Expr>>),
    Call(String, Vec<Expr>),
    Each(Box<Expr>, Vec<Loop>),
}

struct Loop {
    names: Vec<String>,
    items: Expr,
    tests: Vec<Expr>,
}

enum Step {
    Set(Vec<Expr>, Vec<Expr>),
    Change(String, Expr, Expr),
    If(Vec<(Expr, Vec<Step>)>, Vec<Step>),
    While(Expr, Vec<Step>),
    For(Loop, Vec<Step>),
    Break,
    Continue,
    Return(Expr),
    Assert(Expr),
    Do(Expr),
}

struct Function {
    takes: Vec<String>,
    names: BTreeSet<String>,
    body: Vec<Step>,
}

struct Reader<'a>(std::iter::Peekable<std::slice::Iter<'a, Json>>);

impl Reader<'_> {
    fn word(&mut self) -> String {
        self.0.next().unwrap().as_str().unwrap().to_owned()
    }

    fn take(&mut self, word: &str) -> bool {
        self.0.next_if(|item| item.as_str() == Some(word)).is_some()
    }

    fn until<T>(&mut self, end: &str, read: fn(&mut Self) -> T) -> Vec<T> {
        let mut out = Vec::new();
        while !self.take(end) {
            out.push(read(self));
        }
        out
    }

    fn steps(&mut self) -> Vec<Step> {
        let mut out = Vec::new();
        let ends = |item: &&Json| matches!(item.as_str(), Some("." | "elif" | "else"));
        while self.0.peek().is_some_and(|item| !ends(item)) {
            out.push(self.step());
        }
        out
    }

    fn turn(&mut self) -> Loop {
        Loop {
            names: self.until("in", Self::word),
            items: self.expr(),
            tests: Vec::new(),
        }
    }

    fn step(&mut self) -> Step {
        if self.0.peek().unwrap().as_str() == Some("(") {
            return Step::Do(self.expr());
        }
        let word = self.word();
        match word.as_str() {
            "=" => Step::Set(vec![self.expr()], vec![self.expr()]),
            "=," => Step::Set(self.until("=", Self::expr), self.until(".", Self::expr)),
            "if" => {
                let mut arms = vec![(self.expr(), self.steps())];
                while self.take("elif") {
                    arms.push((self.expr(), self.steps()));
                }
                let other = if self.take("else") {
                    self.steps()
                } else {
                    Vec::new()
                };
                assert!(self.take("."));
                Step::If(arms, other)
            }
            "while" => {
                let (test, body) = (self.expr(), self.steps());
                assert!(self.take("."));
                Step::While(test, body)
            }
            "for" => {
                let (turn, body) = (self.turn(), self.steps());
                assert!(self.take("."));
                Step::For(turn, body)
            }
            "break" => Step::Break,
            "continue" => Step::Continue,
            "return" => Step::Return(self.expr()),
            "assert" => {
                let test = self.expr();
                self.word();
                Step::Assert(test)
            }
            _ => Step::Change(
                word.strip_suffix('=').unwrap().to_owned(),
                self.expr(),
                self.expr(),
            ),
        }
    }

    fn expr(&mut self) -> Expr {
        let item = self.0.next().unwrap();
        let Some(word) = item.as_str() else {
            return Expr::Number(item.as_u64().unwrap().try_into().unwrap());
        };
        let word = word.to_owned();
        let next = |reader: &mut Self| Box::new(reader.expr());
        match word.as_str() {
            "True" => Expr::Number(1),
            "False" => Expr::Number(0),
            "[" => Expr::List(self.until("]", Self::expr)),
            "-x" | "~" | "not" => Expr::One(word, next(self)),
            "?" => Expr::Choose(Box::new([self.expr(), self.expr(), self.expr()])),
            "[:]" => {
                let list = next(self);
                let mut part = || {
                    if self.take("") {
                        None
                    } else {
                        Some(self.expr())
                    }
                };
                Expr::Slice(list, vec![part(), part(), part()])
            }
            "(" => Expr::Call(self.word(), self.until(")", Self::expr)),
            "<>" => {
                let (mut values, mut orders) = (vec![self.expr()], Vec::new());
                while !self.take(".") {
                    orders.push(self.word());
                    values.push(self.expr());
                }
                Expr::Chain(values, orders)
            }
            "==" | "!=" | "<" | "<=" | ">" | ">=" | "in" | "not in" => {
                Expr::Chain(vec![self.expr(), self.expr()], vec![word])
            }
            "[for" => {
                let (item, mut loops) = (next(self), Vec::new());
                while self.take("for") {
                    let mut turn = self.turn();
                    while self.take("if") {
                        turn.tests.push(self.expr());
                    }
                    loops.push(turn);
                }
                assert!(self.take("]"));
                Expr::Each(item, loops)
            }
            "[]" | "and" | "or" | "+" | "-" | "*" | "//" | "%" | "**" | "&" | "|" | "^" | "<<"
            | ">>" => Expr::Two(word, next(self), next(self)),
            _ if word.starts_with(|c: char| c.is_ascii_digit()) => {
                Expr::Number(word.parse().unwrap())
            }
            _ => Expr::Name(word),
        }
    }
}

fn names_in(steps: &[Step], out: &mut BTreeSet<String>) {
    for step in steps {
        let targets = match step {
            Step::Set(targets, _) => &targets[..],
            Step::Change(_, target, _) => std::slice::from_ref(target),
            _ => &[],
        };
        for target in targets {
            if let Expr::Name(name) = target {
                out.insert(name.clone());
            }
        }
        match step {
            Step::If(arms, other) => {
                arms.iter().for_each(|arm| names_in(&arm.1, out));
                names_in(other, out);
            }
            Step::While(_, body) => names_in(body, out),
            Step::For(turn, body) => {
                out.extend(turn.names.iter().cloned());
                names_in(body, out);
            }
            _ => {}
        }
    }
}

fn read(program: &Json) -> BTreeMap<String, Function> {
    let functions = program.get("functions").unwrap().as_array().unwrap();
    let read = |function: &Json| {
        let part = |name| function.get(name).unwrap();
        let takes = part("takes").as_array().unwrap().iter();
        let takes: Vec<String> = takes
            .map(|name| name.as_str().unwrap().to_owned())
            .collect();
        let mut reader = Reader(part("code").as_array().unwrap().iter().peekable());
        let body = reader.steps();
        assert!(reader.0.next().is_none());
        let mut names: BTreeSet<String> = takes.iter().cloned().collect();
        names_in(&body, &mut names);
        (
            part("name").as_str().unwrap().to_owned(),
            Function { takes, names, body },
        )
    };
    functions.iter().map(read).collect()
}

// --- running it ---

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cell {
    Int(i64),
    List(usize),
}
use Cell::{Int, List};

enum Halt {
    Fault,
    Fuel,
    Memory,
}
type Done<T> = Result<T, Halt>;

enum After {
    Go,
    Break,
    Continue,
    Return(Cell),
}

struct World<'a> {
    functions: &'a BTreeMap<String, Function>,
    lists: BTreeMap<usize, Vec<Cell>>,
    made: usize,
    /// One for each call at work: its names, and inside it one for each list that is being built.
    calls: Vec<Vec<BTreeMap<String, Cell>>>,
    /// Values that are done while the expression around them is not.
    held: Vec<Cell>,
    fuel: u64,
    used: u64,
    peak: u64,
    limit: u64,
    sweep_at: u64,
    sweeps: u64,
}

pub struct Told {
    pub outcome: Outcome,
    /// Fuel used up to the end, whatever the end was.
    pub fuel: u64,
    pub sweeps: u64,
}

pub fn run(program: &Json, args: &[Value], fuel: u64, memory: u64) -> Told {
    let functions = read(program);
    let mut world = World {
        functions: &functions,
        lists: BTreeMap::new(),
        made: 0,
        calls: Vec::new(),
        held: Vec::new(),
        fuel,
        used: 0,
        peak: 0,
        limit: memory,
        sweep_at: FREE_CELLS,
        sweeps: 0,
    };
    let outcome = match world.main(args) {
        Ok(value) => Outcome::Ran(value, fuel - world.fuel, world.peak),
        Err(Halt::Fault) => Outcome::Fault,
        Err(Halt::Fuel) => Outcome::OutOfFuel,
        Err(Halt::Memory) => Outcome::OutOfMemory,
    };
    Told {
        outcome,
        fuel: fuel - world.fuel,
        sweeps: world.sweeps,
    }
}

const STEP: u64 = price::STEP as u64;
const OPERATION: u64 = price::OPERATION as u64;
const LIST: u64 = price::LIST as u64;
const OPEN: u64 = price::OPEN as u64;

impl World<'_> {
    fn pay(&mut self, price: u64) -> Done<()> {
        self.fuel = self.fuel.checked_sub(price).ok_or(Halt::Fuel)?;
        Ok(())
    }

    fn take(&mut self, cells: u64) -> Done<()> {
        self.used = self.used.saturating_add(cells);
        if self.used > self.limit {
            return Err(Halt::Memory);
        }
        self.peak = self.peak.max(self.used);
        Ok(())
    }

    fn make(&mut self, items: Vec<Cell>) -> Done<Cell> {
        self.take(LIST_CELLS + items.len() as u64)?;
        Ok(self.counted(items))
    }

    /// A new list whose cells were taken.
    fn counted(&mut self, items: Vec<Cell>) -> Cell {
        self.made += 1;
        self.lists.insert(self.made, items);
        List(self.made)
    }

    /// Whether a list of this length fits, before it is made.
    fn room(&self, length: u64) -> Done<()> {
        if self.used.saturating_add(LIST_CELLS).saturating_add(length) > self.limit {
            return Err(Halt::Memory);
        }
        Ok(())
    }

    fn sweep(&mut self) {
        if self.used <= self.sweep_at {
            return;
        }
        let names = self.calls.iter().flatten().flat_map(BTreeMap::values);
        let mut way: Vec<Cell> = names.chain(&self.held).copied().collect();
        let mut found = BTreeSet::new();
        while let Some(cell) = way.pop() {
            if let List(at) = cell {
                if found.insert(at) {
                    way.extend(&self.lists[&at]);
                }
            }
        }
        self.lists.retain(|at, _| found.contains(at));
        self.used = self
            .lists
            .values()
            .map(|items| LIST_CELLS + items.len() as u64)
            .sum();
        self.sweep_at = 2 * self.used + FREE_CELLS;
        self.sweeps += 1;
    }

    fn items(&self, cell: Cell) -> Done<&Vec<Cell>> {
        match cell {
            List(at) => Ok(&self.lists[&at]),
            Int(_) => Err(Halt::Fault),
        }
    }

    fn items_mut(&mut self, cell: Cell) -> Done<&mut Vec<Cell>> {
        match cell {
            List(at) => Ok(self.lists.get_mut(&at).unwrap()),
            Int(_) => Err(Halt::Fault),
        }
    }

    fn main(&mut self, args: &[Value]) -> Done<Value> {
        let main = &self.functions["main"];
        if main.takes.len() != args.len() {
            return Err(Halt::Fault);
        }
        self.pay(call_price(main))?;
        let args = args
            .iter()
            .map(|arg| self.bring(arg, 1))
            .collect::<Done<Vec<_>>>()?;
        let result = self.body(main, args)?;
        self.give(result, 1)
    }

    fn bring(&mut self, value: &Value, depth: usize) -> Done<Cell> {
        match value {
            Value::Int(number) => Ok(Int(*number)),
            Value::List(_) if depth > MAX_LISTS => Err(Halt::Fault),
            Value::List(items) => {
                self.pay(OPEN + items.len() as u64)?;
                self.take(LIST_CELLS + items.len() as u64)?;
                let cells = items.iter().map(|item| self.bring(item, depth + 1));
                let cells = cells.collect::<Done<Vec<_>>>()?;
                Ok(self.counted(cells))
            }
        }
    }

    fn give(&mut self, cell: Cell, depth: usize) -> Done<Value> {
        let items = match cell {
            Int(number) => return Ok(Value::Int(number)),
            List(_) if depth > MAX_LISTS => return Err(Halt::Fault),
            List(at) => self.lists[&at].clone(),
        };
        self.pay(OPEN + items.len() as u64)?;
        self.take(LIST_CELLS + items.len() as u64)?;
        let items = items.into_iter().map(|item| self.give(item, depth + 1));
        items.collect::<Done<_>>().map(Value::List)
    }

    fn body(&mut self, function: &Function, args: Vec<Cell>) -> Done<Cell> {
        self.calls
            .push(vec![function.takes.iter().cloned().zip(args).collect()]);
        self.sweep();
        let after = self.steps(&function.body)?;
        let result = match after {
            After::Return(cell) => cell,
            _ => {
                self.pay(STEP)?;
                Int(0)
            }
        };
        self.calls.pop();
        Ok(result)
    }

    fn steps(&mut self, steps: &[Step]) -> Done<After> {
        for step in steps {
            self.pay(STEP)?;
            let held = self.held.len();
            let after = self.step(step)?;
            self.held.truncate(held);
            if !matches!(after, After::Go) {
                return Ok(after);
            }
        }
        Ok(After::Go)
    }

    fn step(&mut self, step: &Step) -> Done<After> {
        match step {
            Step::Set(targets, values) => {
                let many = targets.len();
                if many > 1 {
                    self.pay(many as u64)?;
                }
                let mut cells = Vec::new();
                for value in values {
                    let cell = self.expr(value)?;
                    self.held.push(cell);
                    cells.push(cell);
                }
                if many > 1 && cells.len() == 1 {
                    cells = self.apart(cells[0], many)?;
                    self.held.pop();
                    self.held.extend(&cells);
                }
                for (target, cell) in targets.iter().zip(cells) {
                    let held = self.held.len();
                    self.store(target, cell)?;
                    self.held.truncate(held);
                }
            }
            Step::Change(by, target @ Expr::Name(_), value) => {
                let old = self.expr(target)?;
                let more = self.expr(value)?;
                let new = self.change(by, old, more)?;
                self.name(target, new);
            }
            Step::Change(by, target, value) => {
                let Expr::Two(_, list, index) = target else {
                    panic!("only a name or an item can change");
                };
                let list = self.hold(list)?;
                let index = self.hold(index)?;
                self.pay(OPERATION)?;
                let old = self.get(list, index)?;
                self.held.push(old);
                let more = self.expr(value)?;
                let new = self.change(by, old, more)?;
                self.pay(OPERATION)?;
                self.put(list, index, new)?;
            }
            Step::If(arms, other) => {
                for (at, (test, body)) in arms.iter().enumerate() {
                    if at > 0 {
                        self.pay(STEP)?;
                    }
                    if self.test(test)? {
                        return self.steps(body);
                    }
                }
                return self.steps(other);
            }
            Step::While(test, body) => loop {
                self.pay(STEP)?;
                if !self.test(test)? {
                    break;
                }
                self.sweep();
                match self.steps(body)? {
                    After::Break => break,
                    After::Return(cell) => return Ok(After::Return(cell)),
                    _ => {}
                }
            },
            Step::For(turn, body) => {
                let mut result = After::Go;
                self.over(turn, &mut |world| {
                    Ok(match world.steps(body)? {
                        After::Break => false,
                        After::Return(cell) => {
                            result = After::Return(cell);
                            false
                        }
                        _ => true,
                    })
                })?;
                return Ok(result);
            }
            Step::Break => return Ok(After::Break),
            Step::Continue => return Ok(After::Continue),
            Step::Return(value) => return self.expr(value).map(After::Return),
            Step::Assert(test) => {
                if !self.test(test)? {
                    return Err(Halt::Fault);
                }
            }
            Step::Do(call) => {
                self.expr(call)?;
            }
        }
        Ok(After::Go)
    }

    /// Does `each` for every turn until it says no. The names are set in the innermost place that has them.
    fn over(&mut self, turn: &Loop, each: &mut dyn FnMut(&mut Self) -> Done<bool>) -> Done<()> {
        let held = self.held.len();
        let many = turn.names.len();
        let look = STEP + if many > 1 { many as u64 } else { 0 };
        let mut numbers = None;
        let mut list = Int(0);
        match &turn.items {
            Expr::Call(name, args) if name == "range" => {
                let args = args
                    .iter()
                    .map(|arg| self.hold(arg))
                    .collect::<Done<Vec<_>>>()?;
                self.pay(OPERATION)?;
                numbers = Some(span(&args)?);
            }
            items => {
                list = self.hold(items)?;
                self.pay(OPERATION)?;
                self.items(list)?;
            }
        }
        for n in 0.. {
            self.pay(look)?;
            let item = match numbers {
                Some((from, to, step)) => {
                    let number = from + n as i128 * step;
                    let ahead = if step > 0 { number < to } else { number > to };
                    ahead.then_some(Int(number as i64))
                }
                None => self.items(list)?.get(n).copied(),
            };
            let Some(item) = item else {
                break;
            };
            let cells = if many > 1 {
                self.apart(item, many)?
            } else {
                vec![item]
            };
            for (name, cell) in turn.names.iter().zip(cells) {
                self.calls
                    .last_mut()
                    .unwrap()
                    .last_mut()
                    .unwrap()
                    .insert(name.clone(), cell);
            }
            self.sweep();
            if !each(self)? {
                break;
            }
        }
        self.held.truncate(held);
        Ok(())
    }

    fn apart(&self, cell: Cell, many: usize) -> Done<Vec<Cell>> {
        let items = self.items(cell)?;
        if items.len() != many {
            return Err(Halt::Fault);
        }
        Ok(items.clone())
    }

    fn name(&mut self, target: &Expr, cell: Cell) {
        let Expr::Name(name) = target else {
            panic!("this is no name");
        };
        self.calls.last_mut().unwrap()[0].insert(name.clone(), cell);
    }

    fn store(&mut self, target: &Expr, cell: Cell) -> Done<()> {
        if let Expr::Two(_, list, index) = target {
            let list = self.hold(list)?;
            let index = self.expr(index)?;
            self.pay(OPERATION)?;
            return self.put(list, index, cell);
        }
        self.name(target, cell);
        Ok(())
    }

    fn change(&mut self, by: &str, old: Cell, more: Cell) -> Done<Cell> {
        if let ("+", List(_), List(_)) = (by, old, more) {
            self.pay(OPERATION)?;
            let more = self.items(more)?.clone();
            self.pay(more.len() as u64)?;
            self.take(more.len() as u64)?;
            self.items_mut(old)?.extend(more);
            return Ok(old);
        }
        self.math(by, old, more)
    }

    // --- values ---

    fn test(&mut self, tree: &Expr) -> Done<bool> {
        let held = self.held.len();
        let cell = self.expr(tree)?;
        self.held.truncate(held);
        Ok(self.truth(cell))
    }

    fn truth(&self, cell: Cell) -> bool {
        match cell {
            Int(number) => number != 0,
            List(at) => !self.lists[&at].is_empty(),
        }
    }

    fn hold(&mut self, tree: &Expr) -> Done<Cell> {
        let cell = self.expr(tree)?;
        self.held.push(cell);
        Ok(cell)
    }

    fn expr(&mut self, tree: &Expr) -> Done<Cell> {
        let held = self.held.len();
        let cell = self.work_out(tree)?;
        self.held.truncate(held);
        Ok(cell)
    }

    fn work_out(&mut self, tree: &Expr) -> Done<Cell> {
        Ok(match tree {
            Expr::Number(number) => Int(*number),
            Expr::Name(name) => {
                let mut places = self.calls.last().unwrap().iter().rev();
                return places
                    .find_map(|place| place.get(name))
                    .copied()
                    .ok_or(Halt::Fault);
            }
            Expr::List(items) => {
                self.pay(LIST)?;
                let list = self.make(Vec::new())?;
                self.held.push(list);
                for item in items {
                    let cell = self.expr(item)?;
                    self.pay(OPERATION)?;
                    self.take(1)?;
                    self.items_mut(list)?.push(cell);
                }
                list
            }
            Expr::One(sign, inner) if sign == "not" => {
                self.pay(OPERATION)?;
                Int((!self.test(inner)?).into())
            }
            Expr::One(sign, inner) => {
                let cell = self.expr(inner)?;
                self.pay(OPERATION)?;
                match cell {
                    Int(number) if sign == "~" => Int(!number),
                    Int(number) => fits(-i128::from(number))?,
                    List(_) => return Err(Halt::Fault),
                }
            }
            Expr::Two(sign, a, b) => match sign.as_str() {
                "and" | "or" => {
                    self.pay(OPERATION)?;
                    let a = self.expr(a)?;
                    if self.truth(a) == (sign == "or") {
                        return Ok(a);
                    }
                    self.expr(b)?
                }
                "[]" => {
                    let (list, index) = (self.hold(a)?, self.hold(b)?);
                    self.pay(OPERATION)?;
                    self.get(list, index)?
                }
                _ => {
                    let (a, b) = (self.hold(a)?, self.hold(b)?);
                    self.math(sign, a, b)?
                }
            },
            Expr::Chain(values, orders) => {
                let mut left = self.hold(&values[0])?;
                for (value, order) in values[1..].iter().zip(orders) {
                    let right = self.hold(value)?;
                    self.pay(OPERATION)?;
                    if !self.compare(order, left, right)? {
                        return Ok(Int(0));
                    }
                    left = right;
                }
                Int(1)
            }
            Expr::Choose(parts) => {
                self.pay(OPERATION)?;
                let [test, yes, no] = &**parts;
                let chosen = if self.test(test)? { yes } else { no };
                self.expr(chosen)?
            }
            Expr::Slice(list, parts) => {
                let list = self.hold(list)?;
                let mut given = Vec::new();
                for part in parts {
                    given.push(match part {
                        Some(part) => Some(self.hold(part)?),
                        None => None,
                    });
                }
                self.pay(LIST)?;
                self.slice(list, &given)?
            }
            Expr::Call(name, args) => self.call(name, args)?,
            Expr::Each(item, loops) => {
                self.pay(LIST)?;
                let list = self.make(Vec::new())?;
                self.held.push(list);
                self.each(loops, &mut |world| {
                    let cell = world.expr(item)?;
                    world.pay(OPERATION)?;
                    world.take(1)?;
                    world.items_mut(list)?.push(cell);
                    Ok(true)
                })?;
                list
            }
        })
    }

    fn each(
        &mut self,
        loops: &[Loop],
        inside: &mut dyn FnMut(&mut Self) -> Done<bool>,
    ) -> Done<bool> {
        let Some((turn, rest)) = loops.split_first() else {
            return inside(self);
        };
        let mut go = true;
        // The names of this loop hide those around it from the first turn on.
        self.calls.last_mut().unwrap().push(BTreeMap::new());
        self.over(turn, &mut |world| {
            for test in &turn.tests {
                world.pay(OPERATION)?;
                if !world.test(test)? {
                    return Ok(true);
                }
            }
            go = world.each(rest, inside)?;
            Ok(go)
        })?;
        self.calls.last_mut().unwrap().pop();
        Ok(go)
    }

    // --- operations ---

    fn math(&mut self, by: &str, a: Cell, b: Cell) -> Done<Cell> {
        self.pay(match by {
            "//" | "%" => price::DIVISION.into(),
            "**" => price::POWER.into(),
            _ => OPERATION,
        })?;
        match (by, a, b) {
            ("+", List(_), List(_)) => {
                let items = [&self.items(a)?[..], &self.items(b)?[..]].concat();
                self.pay(LIST + items.len() as u64)?;
                self.make(items)
            }
            ("*", List(_), Int(times)) | ("*", Int(times), List(_)) => {
                let list = if matches!(a, List(_)) { a } else { b };
                let times = times.max(0) as u64;
                let length = (self.items(list)?.len() as u64).saturating_mul(times);
                self.pay(length.saturating_add(LIST))?;
                self.room(length)?;
                let mut items = Vec::new();
                while (items.len() as u64) < length {
                    items.extend(self.items(list)?.clone());
                }
                self.make(items)
            }
            (_, Int(a), Int(b)) => arithmetic(by, a.into(), b.into()),
            _ => Err(Halt::Fault),
        }
    }

    fn compare(&mut self, by: &str, a: Cell, b: Cell) -> Done<bool> {
        match by {
            "==" => self.same(a, b, 1),
            "!=" => Ok(!self.same(a, b, 1)?),
            "in" => Ok(self.find(b, a)?.is_some()),
            "not in" => Ok(self.find(b, a)?.is_none()),
            _ => {
                if matches!(a, List(_)) != matches!(b, List(_)) {
                    return Err(Halt::Fault);
                }
                let order = self.order(a, b, 1)?;
                Ok(match by {
                    "<" => order == Ordering::Less,
                    "<=" => order != Ordering::Greater,
                    ">" => order == Ordering::Greater,
                    _ => order != Ordering::Less,
                })
            }
        }
    }

    fn same(&mut self, a: Cell, b: Cell, depth: usize) -> Done<bool> {
        let (List(_), List(_)) = (a, b) else {
            return Ok(a == b);
        };
        if a == b {
            return Ok(true);
        }
        let (a, b) = (self.items(a)?.clone(), self.items(b)?.clone());
        if a.len() != b.len() {
            return Ok(false);
        }
        if depth > MAX_LISTS {
            return Err(Halt::Fault);
        }
        self.pay(OPEN + a.len() as u64)?;
        for (a, b) in a.into_iter().zip(b) {
            if !self.same(a, b, depth + 1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn order(&mut self, a: Cell, b: Cell, depth: usize) -> Done<Ordering> {
        match (a, b) {
            (Int(a), Int(b)) => return Ok(a.cmp(&b)),
            (Int(_), List(_)) => return Ok(Ordering::Less),
            (List(_), Int(_)) => return Ok(Ordering::Greater),
            _ if a == b => return Ok(Ordering::Equal),
            _ if depth > MAX_LISTS => return Err(Halt::Fault),
            _ => {}
        }
        let (a, b) = (self.items(a)?.clone(), self.items(b)?.clone());
        let both = a.len().min(b.len());
        self.pay(OPEN + both as u64)?;
        for at in 0..both {
            let order = self.order(a[at], b[at], depth + 1)?;
            if order != Ordering::Equal {
                return Ok(order);
            }
        }
        Ok(a.len().cmp(&b.len()))
    }

    fn find(&mut self, list: Cell, value: Cell) -> Done<Option<usize>> {
        let items = self.items(list)?.clone();
        self.pay(items.len() as u64)?;
        for (at, item) in items.into_iter().enumerate() {
            if self.same(item, value, 1)? {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    fn place(&self, list: Cell, index: Cell) -> Done<usize> {
        let length = self.items(list)?.len() as i128;
        let Int(index) = index else {
            return Err(Halt::Fault);
        };
        let index = i128::from(index);
        let at = if index < 0 { index + length } else { index };
        if (0..length).contains(&at) {
            Ok(at as usize)
        } else {
            Err(Halt::Fault)
        }
    }

    fn get(&self, list: Cell, index: Cell) -> Done<Cell> {
        Ok(self.items(list)?[self.place(list, index)?])
    }

    fn put(&mut self, list: Cell, index: Cell, cell: Cell) -> Done<()> {
        let at = self.place(list, index)?;
        self.items_mut(list)?[at] = cell;
        Ok(())
    }

    fn slice(&mut self, list: Cell, given: &[Option<Cell>]) -> Done<Cell> {
        let items = self.items(list)?.clone();
        let mut numbers = Vec::new();
        for part in given {
            numbers.push(match part {
                None => None,
                Some(Int(number)) => Some(i128::from(*number)),
                Some(List(_)) => return Err(Halt::Fault),
            });
        }
        let length = items.len() as i128;
        let step = numbers[2].unwrap_or(1);
        if step == 0 {
            return Err(Halt::Fault);
        }
        let from_end = |at: i128| if at < 0 { at + length } else { at };
        let mut at;
        let mut out = Vec::new();
        if step > 0 {
            at = numbers[0].map_or(0, |at| from_end(at).max(0));
            let end = numbers[1].map_or(length, from_end).min(length);
            while at < end {
                out.push(items[at as usize]);
                at += step;
            }
        } else {
            at = numbers[0].map_or(length - 1, |at| from_end(at).min(length - 1));
            let end = numbers[1].map_or(-1, from_end).max(-1);
            while at > end {
                out.push(items[at as usize]);
                at += step;
            }
        }
        self.pay(out.len() as u64)?;
        self.make(out)
    }

    // --- functions ---

    fn call(&mut self, name: &str, args: &[Expr]) -> Done<Cell> {
        if let ("sum" | "min" | "max" | "any" | "all", [Expr::Each(item, loops)]) = (name, args) {
            return self.fold(name, item, loops);
        }
        let held = self.held.len();
        let args = args
            .iter()
            .map(|arg| self.hold(arg))
            .collect::<Done<Vec<_>>>()?;
        if let Some(function) = self.functions.get(name) {
            self.pay(call_price(function))?;
            if self.calls.len() >= MAX_CALLS {
                return Err(Halt::Fault);
            }
            self.held.truncate(held);
            return self.body(function, args);
        }
        self.pay(match name {
            "min" | "max" => args.len().max(2) as u64 - 1,
            "divmod" => u64::from(price::DIVISION) + LIST + 2,
            "gcd" => price::GCD.into(),
            "isqrt" => price::ROOT.into(),
            "mix" => price::MIX.into(),
            "mulmod" | "pow" => price::MULMOD.into(),
            "enumerate" | "list" | "range" | "reversed" | "set" | "sorted" | "zip" => LIST,
            _ => 1,
        })?;
        match name {
            "bool" => return Ok(Int(self.truth(args[0]).into())),
            "range" => {
                let (from, to, step) = span(&args)?;
                let distance = if step > 0 { to - from } else { from - to };
                let count = if distance > 0 {
                    (distance - 1) / step.abs() + 1
                } else {
                    0
                };
                self.pay(count as u64)?;
                self.room(count as u64)?;
                let numbers = (0..count).map(|n| Int((from + n * step) as i64));
                return self.make(numbers.collect());
            }
            "zip" => {
                let mut rows = Vec::new();
                for arg in &args {
                    rows.push(self.items(*arg)?.clone());
                }
                return self.pairs(rows);
            }
            "min" | "max" if args.len() > 1 => return self.best(name, args),
            "abs" | "bit_length" | "divmod" | "gcd" | "int" | "isqrt" | "mix" | "mulmod"
            | "popcount" | "pow" => {
                let mut numbers = Vec::new();
                for arg in args {
                    let Int(number) = arg else {
                        return Err(Halt::Fault);
                    };
                    numbers.push(i128::from(number));
                }
                return self.number(name, &numbers);
            }
            _ => {}
        }
        let list = args[0];
        let mut items = self.items(list)?.clone();
        let length = items.len() as u64;
        match name {
            "len" => return Ok(Int(length as i64)),
            ".append" => {
                self.take(1)?;
                self.items_mut(list)?.push(args[1]);
            }
            ".clear" => self.items_mut(list)?.clear(),
            ".extend" => {
                let more = self.items(args[1])?.clone();
                self.pay(more.len() as u64)?;
                self.take(more.len() as u64)?;
                self.items_mut(list)?.extend(more);
            }
            ".insert" => {
                let Int(at) = args[1] else {
                    return Err(Halt::Fault);
                };
                let at = if at < 0 {
                    (at + length as i64).max(0)
                } else {
                    at.min(length as i64)
                } as u64;
                self.pay((length - at) / price::MOVED)?;
                self.take(1)?;
                self.items_mut(list)?.insert(at as usize, args[2]);
            }
            ".pop" => {
                if length == 0 {
                    return Err(Halt::Fault);
                }
                let at = match args.get(1) {
                    Some(index) => self.place(list, *index)?,
                    None => items.len() - 1,
                };
                self.pay((length - 1 - at as u64) / price::MOVED)?;
                return Ok(self.items_mut(list)?.remove(at));
            }
            ".reverse" => {
                self.pay(length)?;
                self.items_mut(list)?.reverse();
            }
            ".sort" => {
                self.sort(list, &mut items)?;
                *self.items_mut(list)? = items;
            }
            "sorted" | "set" => {
                self.sort(list, &mut items)?;
                self.take(LIST_CELLS + length)?;
                let mut out: Vec<Cell> = Vec::new();
                for item in items {
                    let again = match out.last() {
                        Some(last) if name == "set" => {
                            self.free(|world| world.same(*last, item, 1))?
                        }
                        _ => false,
                    };
                    if !again {
                        out.push(item);
                    }
                }
                return Ok(self.counted(out));
            }
            "list" | "reversed" => {
                self.pay(length)?;
                if name == "reversed" {
                    items.reverse();
                }
                return self.make(items);
            }
            "enumerate" => {
                let numbers = (0..length as i64).map(Int).collect();
                return self.pairs(vec![numbers, items]);
            }
            ".index" => return Ok(Int(self.find(list, args[1])?.ok_or(Halt::Fault)? as i64)),
            ".count" => {
                self.pay(length)?;
                let mut count = 0;
                for item in items {
                    count += i64::from(self.same(item, args[1], 1)?);
                }
                return Ok(Int(count));
            }
            "all" | "any" | "sum" | "min" | "max" => {
                self.pay(length)?;
                return match name {
                    "all" => Ok(Int(items.into_iter().all(|item| self.truth(item)).into())),
                    "any" => Ok(Int(items.into_iter().any(|item| self.truth(item)).into())),
                    "sum" => items.into_iter().try_fold(Int(0), add),
                    _ => self.best(name, items),
                };
            }
            _ => panic!("{name} is missing here"),
        }
        Ok(Int(0))
    }

    fn fold(&mut self, name: &str, item: &Expr, loops: &[Loop]) -> Done<Cell> {
        self.pay(1)?;
        let mut result = match name {
            "sum" | "any" => Some(Int(0)),
            "all" => Some(Int(1)),
            _ => None,
        };
        // The best list so far is held while the next one is worked out.
        let held = self.held.len();
        self.held.push(Int(0));
        self.each(loops, &mut |world| {
            if name == "any" || name == "all" {
                world.pay(OPERATION)?;
                if world.test(item)? == (name == "any") {
                    result = Some(Int((name == "any").into()));
                    return Ok(false);
                }
                return Ok(true);
            }
            let cell = world.expr(item)?;
            world.pay(OPERATION)?;
            result = Some(match result {
                None => cell,
                Some(old) if name == "sum" => add(old, cell)?,
                Some(old) => world.best(name, vec![old, cell])?,
            });
            world.held[held] = result.unwrap();
            Ok(true)
        })?;
        result.ok_or(Halt::Fault)
    }

    fn best(&mut self, name: &str, cells: Vec<Cell>) -> Done<Cell> {
        let mut cells = cells.into_iter();
        let mut best = cells.next().ok_or(Halt::Fault)?;
        let wanted = if name == "min" {
            Ordering::Less
        } else {
            Ordering::Greater
        };
        for cell in cells {
            if self.order(cell, best, 1)? == wanted {
                best = cell;
            }
        }
        Ok(best)
    }

    fn pairs(&mut self, rows: Vec<Vec<Cell>>) -> Done<Cell> {
        let count = rows.iter().map(Vec::len).min().unwrap();
        self.pay(count as u64 * (LIST + rows.len() as u64 + 1))?;
        self.take(LIST_CELLS + count as u64 * (LIST_CELLS + rows.len() as u64 + 1))?;
        let pairs = (0..count).map(|n| self.counted(rows.iter().map(|row| row[n]).collect()));
        let pairs = pairs.collect();
        Ok(self.counted(pairs))
    }

    /// Weighs a list, pays, and sorts its items by going over them again and again.
    fn sort(&mut self, list: Cell, items: &mut Vec<Cell>) -> Done<()> {
        let weight = self.weigh(list, 1)?;
        let mut passes = 0;
        while items.len() >> passes > 0 {
            passes += 1;
        }
        self.pay(weight * passes)?;
        self.free(|world| {
            let mut out: Vec<Cell> = Vec::new();
            for item in items.drain(..) {
                let mut at = out.len();
                while at > 0 && world.order(item, out[at - 1], 1)? == Ordering::Less {
                    at -= 1;
                }
                out.insert(at, item);
            }
            *items = out;
            Ok(())
        })
    }

    /// Does something that was paid for in another way.
    fn free<T>(&mut self, work: impl FnOnce(&mut Self) -> Done<T>) -> Done<T> {
        let fuel = std::mem::replace(&mut self.fuel, u64::MAX);
        let result = work(self);
        self.fuel = fuel;
        result
    }

    fn weigh(&mut self, list: Cell, depth: usize) -> Done<u64> {
        if depth > MAX_LISTS {
            return Err(Halt::Fault);
        }
        let items = self.items(list)?.clone();
        let mut weight = OPEN + items.len() as u64;
        self.pay(weight)?;
        for item in items {
            if matches!(item, List(_)) {
                weight += self.weigh(item, depth + 1)?;
            }
        }
        Ok(weight)
    }

    fn number(&mut self, name: &str, numbers: &[i128]) -> Done<Cell> {
        let a = numbers[0];
        match name {
            "int" => fits(a),
            "abs" => fits(a.abs()),
            "bit_length" | "popcount" => {
                if name == "popcount" && a < 0 {
                    return Err(Halt::Fault);
                }
                let digits = if a == 0 {
                    String::new()
                } else {
                    format!("{:b}", a.unsigned_abs())
                };
                let ones = digits.bytes().filter(|digit| *digit == b'1').count();
                Ok(Int(if name == "popcount" {
                    ones
                } else {
                    digits.len()
                } as i64))
            }
            "isqrt" => {
                if a < 0 {
                    return Err(Halt::Fault);
                }
                let (mut low, mut high) = (0, 1 << 32);
                while high - low > 1 {
                    let middle = (low + high) / 2;
                    if middle * middle <= a {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                fits(low)
            }
            "mix" => {
                let whole = 1 << 64;
                let times = |a: u128, b: u128| (a % whole).wrapping_mul(b) % whole;
                let mut bits =
                    (a.rem_euclid(whole as i128) as u128 + 0x9e37_79b9_7f4a_7c15) % whole;
                bits = times(bits ^ (bits >> 30), 0xbf58_476d_1ce4_e5b9);
                bits = times(bits ^ (bits >> 27), 0x94d0_49bb_1331_11eb);
                Ok(Int(((bits ^ (bits >> 31)) / 2) as i64))
            }
            "gcd" => {
                let (mut a, mut b) = (a.abs(), numbers[1].abs());
                while b > 0 {
                    (a, b) = (b, a % b);
                }
                fits(a)
            }
            "divmod" => {
                let quotient = arithmetic("//", a, numbers[1])?;
                let rest = arithmetic("%", a, numbers[1])?;
                self.make(vec![quotient, rest])
            }
            _ => {
                let (b, m) = (numbers[1], numbers[2]);
                if m <= 0 || (name == "pow" && b < 0) {
                    return Err(Halt::Fault);
                }
                if name == "mulmod" {
                    return fits((a * b).rem_euclid(m));
                }
                let digits = 128 - b.leading_zeros();
                self.pay(u64::from(2 * price::MULMOD * digits))?;
                let mut result = 1 % m;
                for digit in (0..digits).rev() {
                    result = (result * result).rem_euclid(m);
                    if b >> digit & 1 == 1 {
                        result = (result * a.rem_euclid(m)).rem_euclid(m);
                    }
                }
                fits(result)
            }
        }
    }
}

fn call_price(function: &Function) -> u64 {
    u64::from(price::CALL) + u64::from(price::VARIABLE) * function.names.len() as u64
}

fn fits(number: i128) -> Done<Cell> {
    i64::try_from(number).map(Int).map_err(|_| Halt::Fault)
}

fn add(a: Cell, b: Cell) -> Done<Cell> {
    match (a, b) {
        (Int(a), Int(b)) => fits(i128::from(a) + i128::from(b)),
        _ => Err(Halt::Fault),
    }
}

fn span(args: &[Cell]) -> Done<(i128, i128, i128)> {
    let mut numbers = Vec::new();
    for arg in args {
        let Int(number) = arg else {
            return Err(Halt::Fault);
        };
        numbers.push(i128::from(*number));
    }
    match numbers[..] {
        [to] => Ok((0, to, 1)),
        [from, to] => Ok((from, to, 1)),
        [from, to, step] if step != 0 => Ok((from, to, step)),
        _ => Err(Halt::Fault),
    }
}

fn arithmetic(by: &str, a: i128, b: i128) -> Done<Cell> {
    let floor = |a: i128, b: i128| (a - a.rem_euclid(b.abs())) / b;
    match by {
        "+" => fits(a + b),
        "-" => fits(a - b),
        "*" => fits(a * b),
        "//" | "%" if b == 0 => Err(Halt::Fault),
        // Dividing by a negative number is dividing the opposite by the opposite.
        "//" if b < 0 => fits(floor(-a, -b)),
        "//" => fits(floor(a, b)),
        "%" if b < 0 => fits(a - b * floor(-a, -b)),
        "%" => fits(a - b * floor(a, b)),
        "&" => fits(a & b),
        "|" => fits(a | b),
        "^" => fits(a ^ b),
        _ if b < 0 => Err(Halt::Fault),
        ">>" => fits(a >> b.min(100)),
        "<<" if a == 0 => Ok(Int(0)),
        "<<" if b > 64 => Err(Halt::Fault),
        "<<" => fits(a << b),
        _ => {
            if a.abs() < 2 {
                return fits(if b == 0 || (a == -1 && b % 2 == 0) {
                    1
                } else {
                    a
                });
            }
            let mut result = 1;
            for _ in 0..b {
                result *= a;
                fits(result)?;
            }
            fits(result)
        }
    }
}
