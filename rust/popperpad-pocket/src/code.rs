//! A checked tree into steps for the engine.
//!
//! Every function works on up to 256 places: its names first, then what it holds while it works something out, like a
//! stack whose height is known at every step. Prices are fixed here. A step carries what is due since the last one, so
//! that a price that needs no step of its own is still paid at the right moment.

use crate::check::{names_of, room};
use crate::heap::whole;
use crate::price::{self, OPERATION, STEP};
use crate::tree::{Act, Builtin, Expr, Function, Line, Loop, Math, Order, Statement, Target};
use crate::{refuse, Refused};

/// `a`, `b`, `c` are places. `to` is the number of a step. A step has eight bytes.
#[derive(Debug, Clone, Copy)]
pub enum Op {
    /// Only pays.
    Rest,
    Number {
        a: u8,
        n: i32,
    },
    Large {
        a: u8,
        at: u32,
    },
    Empty {
        a: u8,
    },
    Copy {
        a: u8,
        b: u8,
    },
    /// Stops if a name has no value yet.
    Has {
        a: u8,
        name: u32,
    },
    Add {
        a: u8,
        b: u8,
        c: u8,
    },
    AddN {
        a: u8,
        b: u8,
        n: i32,
    },
    Sub {
        a: u8,
        b: u8,
        c: u8,
    },
    SubN {
        a: u8,
        b: u8,
        n: i32,
    },
    Mul {
        a: u8,
        b: u8,
        c: u8,
    },
    MulN {
        a: u8,
        b: u8,
        n: i32,
    },
    Div {
        a: u8,
        b: u8,
        c: u8,
    },
    DivN {
        a: u8,
        b: u8,
        n: i32,
    },
    Mod {
        a: u8,
        b: u8,
        c: u8,
    },
    ModN {
        a: u8,
        b: u8,
        n: i32,
    },
    And {
        a: u8,
        b: u8,
        c: u8,
    },
    AndN {
        a: u8,
        b: u8,
        n: i32,
    },
    Or {
        a: u8,
        b: u8,
        c: u8,
    },
    Xor {
        a: u8,
        b: u8,
        c: u8,
    },
    Shl {
        a: u8,
        b: u8,
        c: u8,
    },
    Shr {
        a: u8,
        b: u8,
        c: u8,
    },
    ShrN {
        a: u8,
        b: u8,
        n: i32,
    },
    Pow {
        a: u8,
        b: u8,
        c: u8,
    },
    /// `a += b`
    Grow {
        a: u8,
        b: u8,
    },
    Opposite {
        a: u8,
        b: u8,
    },
    Flip {
        a: u8,
        b: u8,
    },
    Not {
        a: u8,
        b: u8,
    },
    Compare {
        by: Order,
        a: u8,
        b: u8,
        c: u8,
    },
    Jump {
        to: u32,
    },
    If {
        a: u8,
        to: u32,
    },
    Unless {
        a: u8,
        to: u32,
    },
    IfEq {
        a: u8,
        b: u8,
        to: u32,
    },
    IfNe {
        a: u8,
        b: u8,
        to: u32,
    },
    IfLt {
        a: u8,
        b: u8,
        to: u32,
    },
    IfLe {
        a: u8,
        b: u8,
        to: u32,
    },
    IfEqN {
        a: u8,
        n: i16,
        to: u32,
    },
    IfNeN {
        a: u8,
        n: i16,
        to: u32,
    },
    IfLtN {
        a: u8,
        n: i16,
        to: u32,
    },
    IfLeN {
        a: u8,
        n: i16,
        to: u32,
    },
    IfGtN {
        a: u8,
        n: i16,
        to: u32,
    },
    IfGeN {
        a: u8,
        n: i16,
        to: u32,
    },
    New {
        a: u8,
    },
    Push {
        a: u8,
        b: u8,
    },
    Pop {
        a: u8,
        b: u8,
    },
    Get {
        a: u8,
        b: u8,
        c: u8,
    },
    GetN {
        a: u8,
        b: u8,
        n: i32,
    },
    Put {
        a: u8,
        b: u8,
        c: u8,
    },
    Len {
        a: u8,
        b: u8,
    },
    /// The list in `b`, then where it begins, ends and how far to go at once.
    Slice {
        a: u8,
        b: u8,
    },
    /// Takes the list in `b` apart into `a`, `a + 1` and so on.
    Apart {
        a: u8,
        b: u8,
        n: u8,
    },
    /// `a, b = c`
    Pair {
        a: u8,
        b: u8,
        c: u8,
    },
    /// The smaller or larger of both into `a`, which may still be empty.
    Best {
        least: bool,
        a: u8,
        b: u8,
    },
    /// Stops if nothing was put into `a`.
    Some {
        a: u8,
        least: bool,
    },
    Call {
        a: u8,
        at: u8,
        function: u32,
    },
    Builtin {
        which: Builtin,
        a: u8,
        at: u8,
        given: u8,
    },
    /// Checks the three numbers in `a`, `a + 1`, `a + 2`, then looks for the first turn at `to`.
    Range {
        a: u8,
        to: u32,
    },
    /// The next number into `b` and on to `to`, or past the loop.
    Turn {
        a: u8,
        b: u8,
        to: u32,
    },
    /// The same for steps of 1.
    Count {
        a: u8,
        b: u8,
        to: u32,
    },
    /// Checks the list in `a`, then looks for the first turn at `to`. The place in the list is in `a + 1`.
    Over {
        a: u8,
        to: u32,
    },
    Next {
        a: u8,
        b: u8,
        to: u32,
    },
    /// The same for two names.
    NextPair {
        a: u8,
        b: u8,
        c: u8,
        to: u32,
    },
    Return {
        a: u8,
    },
    Fail {
        text: u32,
    },
}

impl Op {
    fn target(&mut self) -> Option<&mut u32> {
        match self {
            Self::Jump { to }
            | Self::If { to, .. }
            | Self::Unless { to, .. }
            | Self::IfEq { to, .. }
            | Self::IfNe { to, .. }
            | Self::IfLt { to, .. }
            | Self::IfLe { to, .. }
            | Self::IfEqN { to, .. }
            | Self::IfNeN { to, .. }
            | Self::IfLtN { to, .. }
            | Self::IfLeN { to, .. }
            | Self::IfGtN { to, .. }
            | Self::IfGeN { to, .. }
            | Self::Range { to, .. }
            | Self::Turn { to, .. }
            | Self::Count { to, .. }
            | Self::Over { to, .. }
            | Self::Next { to, .. }
            | Self::NextPair { to, .. } => Some(to),
            _ => None,
        }
    }

    /// The engine pays for a run of steps when it enters the run. A run ends with these.
    fn ends_run(mut self) -> bool {
        self.target().is_some()
            || matches!(
                self,
                Self::Call { .. } | Self::Return { .. } | Self::Fail { .. }
            )
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub line: u32,
    pub start: u32,
    pub takes: u8,
    pub names: u8,
    pub price: u32,
}

#[derive(Debug, Default)]
pub struct Code {
    pub ops: Vec<Op>,
    /// What each step costs, and what the run costs from this step to its end.
    pub own: Vec<u32>,
    pub owed: Vec<u32>,
    pub lines: Vec<u32>,
    /// Where lists may be swept away: how many places are in use there.
    pub sweeps: Vec<Option<u8>>,
    pub large: Vec<i64>,
    pub texts: Vec<String>,
    pub functions: Vec<Entry>,
    pub main: usize,
}

type Written<T = ()> = Result<T, Refused>;

/// What an operation works on.
#[derive(Clone, Copy)]
enum Arg {
    Place(u8),
    Number(i64),
}

#[derive(Clone, Copy)]
struct Label(usize);

struct Writer<'a> {
    functions: &'a [Function],
    /// The price of a call of each function.
    prices: Vec<u32>,
    code: Code,
    /// The step each label stands before.
    labels: Vec<u32>,
    names: Vec<&'a str>,
    /// Names whose value is certain at this place.
    sure: Vec<bool>,
    /// Names of the lists that are being built, with their places.
    inner: Vec<(&'a str, u8)>,
    /// The first free place.
    top: usize,
    /// How many places were ever used. The check of the tree promised that there are enough.
    most: usize,
    /// Where `continue` and `break` go.
    loops: Vec<(Label, Label)>,
    line: Line,
    /// Due with the next step.
    due: u32,
    /// Nothing leads here.
    dead: bool,
}

pub fn write(functions: &[Function]) -> Written<Code> {
    let price = |function| price::CALL + price::VARIABLE * names_of(function).len() as u32;
    let mut writer = Writer {
        functions,
        prices: functions.iter().map(price).collect(),
        code: Code::default(),
        labels: Vec::new(),
        names: Vec::new(),
        sure: Vec::new(),
        inner: Vec::new(),
        top: 0,
        most: 0,
        loops: Vec::new(),
        line: Line(0),
        due: 0,
        dead: false,
    };
    functions
        .iter()
        .try_for_each(|function| writer.function(function))?;
    let main = functions
        .iter()
        .position(|function| function.name == "main");
    writer.code.main = main.expect("a checked program has a main");
    Ok(writer.finish())
}

impl<'a> Writer<'a> {
    fn finish(mut self) -> Code {
        for op in &mut self.code.ops {
            if let Some(to) = op.target() {
                *to = self.labels[*to as usize];
            }
        }
        let mut owed = 0;
        for (op, own) in self.code.ops.iter().zip(&self.code.own).rev() {
            owed = own + if op.ends_run() { 0 } else { owed };
            self.code.owed.push(owed);
        }
        self.code.owed.reverse();
        self.code
    }

    fn emit(&mut self, op: Op, price: u32) {
        self.code.ops.push(op);
        self.code.own.push(self.due + price);
        self.code.lines.push(self.line.0);
        self.code.sweeps.push(None);
        self.due = 0;
    }

    fn label(&mut self) -> Label {
        self.labels.push(u32::MAX);
        Label(self.labels.len() - 1)
    }

    fn here(&mut self, label: Label) {
        if self.due > 0 {
            // Who jumps here does not owe it.
            self.emit(Op::Rest, 0);
        }
        self.labels[label.0] = self.code.ops.len() as u32;
        self.dead = false;
    }

    fn jump(&mut self, to: Label) {
        self.emit(Op::Jump { to: to.0 as u32 }, 0);
        self.dead = true;
    }

    /// Lists may be swept away before the step at `start`, when a turn or a function begins there.
    fn may_sweep(&mut self, start: usize, live: usize) -> Written {
        if self.code.ops.len() == start {
            // An empty turn needs a place that is not that of the look for the next one.
            self.emit(Op::Rest, 0);
        }
        self.code.sweeps[start] = Some(self.small(live)?);
        Ok(())
    }

    fn place(&mut self, at: usize) -> Written<u8> {
        self.most = self.most.max(at + 1);
        self.small(at)
    }

    /// The check of a tree makes sure that every place and every number of values fits.
    fn small(&self, number: usize) -> Written<u8> {
        u8::try_from(number)
            .or_else(|_| refuse(self.line, "this function holds too many values at once"))
    }

    fn free(&mut self) -> Written<u8> {
        self.place(self.top)
    }

    fn text(&mut self, text: &str) -> u32 {
        self.code.texts.push(text.to_owned());
        self.code.texts.len() as u32 - 1
    }

    // --- functions and steps ---

    fn function(&mut self, function: &'a Function) -> Written {
        self.names = names_of(function);
        self.sure = (0..self.names.len())
            .map(|at| at < function.takes.len())
            .collect();
        self.top = self.names.len();
        self.most = self.top;
        self.line = function.line;
        self.dead = false;
        let start = self.code.ops.len();
        self.code.functions.push(Entry {
            line: function.line.0,
            start: start as u32,
            takes: self.small(function.takes.len())?,
            names: self.small(self.names.len())?,
            price: self.prices[self.code.functions.len()],
        });
        self.block(&function.body)?;
        if !self.dead {
            // The end of a function gives 0.
            self.due += STEP;
            let a = self.free()?;
            self.emit(Op::Number { a, n: 0 }, 0);
            self.emit(Op::Return { a }, 0);
        }
        debug_assert!(
            self.most <= self.names.len() + room::block(&function.body).max(1),
            "the check promised enough places for {}",
            function.name
        );
        self.may_sweep(start, self.names.len())
    }

    fn block(&mut self, body: &'a [Statement]) -> Written {
        for statement in body {
            self.line = statement.line;
            self.due += STEP;
            let top = self.top;
            self.act(&statement.act)?;
            self.top = top;
        }
        Ok(())
    }

    fn act(&mut self, act: &'a Act) -> Written {
        match act {
            Act::Set { targets, values } => self.set(targets, values),
            Act::Change { target, by, value } => self.change(target, *by, value),
            Act::If { arms, other } => {
                let end = self.label();
                let mut sure = vec![true; self.sure.len()];
                let mut join = |writer: &mut Self| {
                    if !writer.dead {
                        sure.iter_mut()
                            .zip(&writer.sure)
                            .for_each(|(all, one)| *all &= *one);
                    }
                };
                for (at, arm) in arms.iter().enumerate() {
                    if at > 0 {
                        self.line = arm.line;
                        self.due += STEP;
                    }
                    let next = self.label();
                    self.branch(&arm.test, false, next)?;
                    let before = self.sure.clone();
                    self.block(&arm.body)?;
                    join(self);
                    if !self.dead && (at + 1 < arms.len() || !other.is_empty()) {
                        self.jump(end);
                    }
                    self.here(next);
                    self.sure = before;
                }
                self.block(other)?;
                join(self);
                self.here(end);
                self.sure = sure;
                Ok(())
            }
            Act::While { test, body } => {
                let (turn, next, end) = (self.label(), self.label(), self.label());
                let (line, before) = (self.line, self.sure.clone());
                self.jump(next);
                self.here(turn);
                let start = self.code.ops.len();
                self.inside(body, next, end)?;
                self.may_sweep(start, self.top)?;
                self.here(next);
                (self.line, self.sure) = (line, before.clone());
                self.due += STEP;
                self.branch(test, true, turn)?;
                self.here(end);
                self.sure = before;
                Ok(())
            }
            Act::For { names, items, body } => {
                let places = names.iter().map(|name| self.name(name)).collect::<Vec<_>>();
                let before = self.sure.clone();
                self.turns(items, &places, |writer, next, end| {
                    places
                        .iter()
                        .for_each(|place| writer.sure[*place as usize] = true);
                    writer.inside(body, next, end)
                })?;
                self.sure = before;
                Ok(())
            }
            Act::Break | Act::Continue => {
                let (next, end) = *self.loops.last().expect("a checked break stands in a loop");
                self.jump(if *act == Act::Break { end } else { next });
                Ok(())
            }
            Act::Return(value) => {
                let a = self.held(value)?;
                self.emit(Op::Return { a }, 0);
                self.dead = true;
                Ok(())
            }
            Act::Assert { test, say } => {
                let fine = self.label();
                self.branch(test, true, fine)?;
                let text = self.text(say);
                self.emit(Op::Fail { text }, 0);
                self.here(fine);
                Ok(())
            }
            Act::Do(call) => self.into(call, self.top),
        }
    }

    fn inside(&mut self, body: &'a [Statement], next: Label, end: Label) -> Written {
        self.loops.push((next, end));
        self.block(body)?;
        self.loops.pop();
        Ok(())
    }

    fn set(&mut self, targets: &'a [Target], values: &'a [Expr]) -> Written {
        match (targets, values) {
            ([Target::Name(name)], [value]) => {
                let a = self.name(name);
                self.into(value, a.into())?;
                self.sure[a as usize] = true;
                return Ok(());
            }
            ([Target::Item(list, index)], [value]) => {
                let c = self.held(value)?;
                return self.put(list, index, c);
            }
            _ => self.due += targets.len() as u32,
        }
        let first = self.top;
        if let [value] = values {
            let c = self.held(value)?;
            if let [Target::Name(a), Target::Name(b)] = targets {
                let (a, b) = (self.name(a), self.name(b));
                self.emit(Op::Pair { a, b, c }, 0);
                self.sure[a as usize] = true;
                self.sure[b as usize] = true;
                return Ok(());
            }
            let (a, n) = (self.place(first)?, self.small(targets.len())?);
            self.emit(Op::Apart { a, b: c, n }, 0);
        } else {
            for (at, value) in values.iter().enumerate() {
                self.top = first + at;
                self.into(value, self.top)?;
            }
        }
        self.top = first + targets.len();
        for (at, target) in targets.iter().enumerate() {
            let b = self.place(first + at)?;
            match target {
                Target::Name(name) => {
                    let a = self.name(name);
                    self.emit(Op::Copy { a, b }, 0);
                    self.sure[a as usize] = true;
                }
                Target::Item(list, index) => {
                    let top = self.top;
                    self.put(list, index, b)?;
                    self.top = top;
                }
            }
        }
        Ok(())
    }

    fn put(&mut self, list: &'a Expr, index: &'a Expr, c: u8) -> Written {
        let a = self.held(list)?;
        let b = self.held(index)?;
        self.emit(Op::Put { a, b, c }, OPERATION);
        Ok(())
    }

    fn change(&mut self, target: &'a Target, by: Math, value: &'a Expr) -> Written {
        match target {
            Target::Name(name) => {
                let a = self.name(name);
                self.has(a);
                let value = self.arg(value)?;
                self.apply(by, a, a, value)
            }
            Target::Item(list, index) => {
                let list = self.held(list)?;
                let index = self.held(index)?;
                let item = self.free()?;
                self.emit(
                    Op::Get {
                        a: item,
                        b: list,
                        c: index,
                    },
                    OPERATION,
                );
                self.top += 1;
                let value = self.arg(value)?;
                self.apply(by, item, item, value)?;
                self.emit(
                    Op::Put {
                        a: list,
                        b: index,
                        c: item,
                    },
                    OPERATION,
                );
                Ok(())
            }
        }
    }

    /// `a = b by value`, where `a` is `b`.
    fn apply(&mut self, by: Math, a: u8, b: u8, value: Arg) -> Written {
        if let (Math::Add, Arg::Place(b)) = (by, value) {
            self.emit(Op::Grow { a, b }, OPERATION);
            return Ok(());
        }
        self.math(by, a, Arg::Place(b), value)
    }

    /// Goes over items or numbers. `inside` writes one turn and gets the labels of the next turn and of the end.
    fn turns(
        &mut self,
        items: &'a Expr,
        names: &[u8],
        inside: impl FnOnce(&mut Self, Label, Label) -> Written,
    ) -> Written {
        let (turn, next, end) = (self.label(), self.label(), self.label());
        let line = self.line;
        let first = self.free()?;
        let mut unit = false;
        let ranged = match items {
            Expr::Call(name, args) if Builtin::of(name) == Some(Builtin::Range) => {
                let place = |at: usize| usize::from(first) + at;
                let from = usize::from(args.len() > 1);
                if from == 0 {
                    self.number(first, 0);
                }
                for (at, arg) in args.iter().enumerate() {
                    self.top = place(at + 1 - from);
                    self.into(arg, self.top)?;
                }
                unit = args.len() < 3;
                if unit {
                    let step = self.place(place(2))?;
                    self.number(step, 1);
                }
                self.top = place(3);
                self.emit(
                    Op::Range {
                        a: first,
                        to: next.0 as u32,
                    },
                    OPERATION,
                );
                true
            }
            _ => {
                self.into(items, first.into())?;
                let at = self.place(usize::from(first) + 1)?;
                self.number(at, 0);
                self.top = usize::from(first) + 2;
                self.emit(
                    Op::Over {
                        a: first,
                        to: next.0 as u32,
                    },
                    OPERATION,
                );
                false
            }
        };
        self.here(turn);
        // Two names of a pair, or one name, are set together with the look for the next turn.
        let plain = names.len() == 1 || (names.len() == 2 && !ranged);
        let item = self.free()?;
        if !plain {
            let n = self.small(names.len())?;
            self.emit(
                Op::Apart {
                    a: item,
                    b: item,
                    n,
                },
                0,
            );
            for (at, a) in names.iter().enumerate() {
                let b = self.place(usize::from(item) + at)?;
                self.move_to(*a, b);
            }
            let ready = self.label();
            self.jump(ready);
            self.here(ready);
        }
        // The names of a list that is being built lie above the loop.
        let live = names
            .iter()
            .map(|name| usize::from(*name) + 1)
            .max()
            .unwrap_or(0)
            .max(self.top);
        self.top = live;
        let start = self.code.ops.len();
        inside(self, next, end)?;
        self.may_sweep(start, live)?;
        self.here(next);
        self.line = line;
        let (a, to) = (first, turn.0 as u32);
        let price = STEP
            + if names.len() > 1 {
                names.len() as u32
            } else {
                0
            };
        let b = if plain { names[0] } else { item };
        let look = match names {
            _ if ranged && unit => Op::Count { a, b, to },
            _ if ranged => Op::Turn { a, b, to },
            [b, c] => Op::NextPair {
                a,
                b: *b,
                c: *c,
                to,
            },
            _ => Op::Next { a, b, to },
        };
        self.emit(look, price);
        self.here(end);
        Ok(())
    }

    // --- values ---

    fn name(&self, name: &str) -> u8 {
        let mut inner = self.inner.iter().rev();
        if let Some((_, place)) = inner.find(|(known, _)| *known == name) {
            return *place;
        }
        let at = self.names.iter().position(|known| *known == name);
        at.expect("a checked name has a place") as u8
    }

    fn has(&mut self, a: u8) {
        if let Some(false) = self.sure.get(usize::from(a)) {
            let name = self.text(self.names[usize::from(a)]);
            self.emit(Op::Has { a, name }, 0);
            self.sure[usize::from(a)] = true;
        }
    }

    fn number(&mut self, a: u8, number: i64) {
        match i32::try_from(number) {
            Ok(n) => self.emit(Op::Number { a, n }, 0),
            Err(_) => {
                let known = self.code.large.iter().position(|large| *large == number);
                let at = known.unwrap_or(self.code.large.len());
                if known.is_none() {
                    self.code.large.push(number);
                }
                self.emit(Op::Large { a, at: at as u32 }, 0);
            }
        }
    }

    /// A value that is known already, and what working it out costs.
    fn known(tree: &Expr) -> Option<(i64, u32)> {
        match tree {
            Expr::Number(number) => Some((*number, 0)),
            Expr::Truth(truth) => Some(((*truth).into(), 0)),
            Expr::Opposite(inner) => {
                let (number, price) = Self::known(inner)?;
                Some((number.checked_neg()?, price + OPERATION))
            }
            Expr::Math(math, a, b) => {
                let ((a, one), (b, two)) = (Self::known(a)?, Self::known(b)?);
                Some((whole(*math, a, b).ok()?, one + two + price::of(*math)))
            }
            _ => None,
        }
    }

    /// A value to work on. If it needs a place of its own, that place stays in use.
    fn arg(&mut self, tree: &'a Expr) -> Written<Arg> {
        if let Some((number, price)) = Self::known(tree) {
            self.due += price;
            return Ok(Arg::Number(number));
        }
        if let Expr::Name(name) = tree {
            let a = self.name(name);
            self.has(a);
            return Ok(Arg::Place(a));
        }
        let a = self.free()?;
        self.into(tree, self.top)?;
        self.top += 1;
        Ok(Arg::Place(a))
    }

    fn put_down(&mut self, arg: Arg) -> Written<u8> {
        match arg {
            Arg::Place(a) => Ok(a),
            Arg::Number(number) => {
                let a = self.free()?;
                self.number(a, number);
                self.top += 1;
                Ok(a)
            }
        }
    }

    fn held(&mut self, tree: &'a Expr) -> Written<u8> {
        let arg = self.arg(tree)?;
        self.put_down(arg)
    }

    /// Works a value out and puts it into a place: a free one, or that of a name. Nothing may read the old value of the
    /// name after the new one was written, so whatever is built in several steps is built in a free place first.
    fn into(&mut self, tree: &'a Expr, to: usize) -> Written {
        let top = self.top;
        let a = self.place(to)?;
        if let Some((number, price)) = Self::known(tree) {
            self.due += price;
            self.number(a, number);
            return Ok(());
        }
        match tree {
            Expr::Number(_) | Expr::Truth(_) => {}
            Expr::Name(name) => {
                let b = self.name(name);
                self.has(b);
                if a != b {
                    self.emit(Op::Copy { a, b }, 0);
                }
            }
            Expr::List(items) => {
                let list = self.free()?;
                self.emit(Op::New { a: list }, price::LIST);
                for item in items {
                    self.top = top + 1;
                    let b = self.held(item)?;
                    self.emit(Op::Push { a: list, b }, OPERATION);
                }
                self.move_to(a, list);
            }
            Expr::Opposite(inner) => {
                let b = self.held(inner)?;
                self.emit(Op::Opposite { a, b }, OPERATION);
            }
            Expr::Flip(inner) => {
                let b = self.held(inner)?;
                self.emit(Op::Flip { a, b }, OPERATION);
            }
            Expr::Not(inner) => {
                self.due += OPERATION;
                let b = self.held(inner)?;
                self.emit(Op::Not { a, b }, 0);
            }
            Expr::Math(math, x, y) => {
                let (x, y) = (self.arg(x)?, self.arg(y)?);
                self.math(*math, a, x, y)?;
            }
            Expr::And(x, y) | Expr::Or(x, y) => {
                self.due += OPERATION;
                let (held, end) = (self.free()?, self.label());
                self.into(x, top)?;
                let to = end.0 as u32;
                self.emit(
                    match tree {
                        Expr::And(..) => Op::Unless { a: held, to },
                        _ => Op::If { a: held, to },
                    },
                    0,
                );
                self.maybe(|writer| writer.into(y, top))?;
                self.here(end);
                self.move_to(a, held);
            }
            Expr::Compare(first, steps) => {
                if let [(by, second)] = &steps[..] {
                    let (b, c) = (self.held(first)?, self.held(second)?);
                    self.emit(Op::Compare { by: *by, a, b, c }, OPERATION);
                } else {
                    let (wrong, end) = (self.label(), self.label());
                    self.branch(tree, false, wrong)?;
                    self.number(a, 1);
                    self.jump(end);
                    self.here(wrong);
                    self.number(a, 0);
                    self.here(end);
                }
            }
            Expr::Choose { test, yes, no } => {
                self.due += OPERATION;
                let (other, end) = (self.label(), self.label());
                self.branch(test, false, other)?;
                self.top = top;
                self.maybe(|writer| writer.into(yes, to))?;
                self.jump(end);
                self.here(other);
                self.maybe(|writer| writer.into(no, to))?;
                self.here(end);
            }
            Expr::Item(list, index) => {
                let b = self.held(list)?;
                match self.arg(index)? {
                    Arg::Place(c) => self.emit(Op::Get { a, b, c }, OPERATION),
                    Arg::Number(number) => match i32::try_from(number) {
                        Ok(n) => self.emit(Op::GetN { a, b, n }, OPERATION),
                        Err(_) => {
                            let c = self.put_down(Arg::Number(number))?;
                            self.emit(Op::Get { a, b, c }, OPERATION);
                        }
                    },
                }
            }
            Expr::Slice(list, parts) => {
                let b = self.free()?;
                self.into(list, top)?;
                for (at, part) in parts.iter().enumerate() {
                    self.top = top + 1 + at;
                    match part {
                        Some(part) => self.into(part, self.top)?,
                        None => {
                            let a = self.free()?;
                            self.emit(Op::Empty { a }, 0);
                        }
                    }
                }
                self.emit(Op::Slice { a, b }, price::LIST);
            }
            Expr::Call(name, args) => self.call(name, args, a)?,
            Expr::Each(item, loops) => {
                let list = self.free()?;
                self.emit(Op::New { a: list }, price::LIST);
                self.top += 1;
                self.each(loops, None, &mut |writer, _| {
                    let b = writer.held(item)?;
                    writer.emit(Op::Push { a: list, b }, OPERATION);
                    Ok(())
                })?;
                self.move_to(a, list);
            }
        }
        self.top = top;
        Ok(())
    }

    fn move_to(&mut self, a: u8, b: u8) {
        if a != b {
            self.emit(Op::Copy { a, b }, 0);
        }
    }

    /// A part that may be skipped makes nothing certain for what follows.
    fn maybe(&mut self, part: impl FnOnce(&mut Self) -> Written) -> Written {
        let before = self.sure.clone();
        part(self)?;
        self.sure = before;
        Ok(())
    }

    fn math(&mut self, by: Math, a: u8, x: Arg, y: Arg) -> Written {
        let price = price::of(by);
        let small = |arg: Arg| match arg {
            Arg::Number(number) => i32::try_from(number).ok(),
            Arg::Place(_) => None,
        };
        let (x, y) = match by {
            // The order of the operands makes no difference for these.
            Math::Add | Math::Mul | Math::And if small(x).is_some() => (y, x),
            _ => (x, y),
        };
        if let (Arg::Place(b), Some(n)) = (x, small(y)) {
            let op = match by {
                Math::Add => Some(Op::AddN { a, b, n }),
                Math::Sub => Some(Op::SubN { a, b, n }),
                Math::Mul => Some(Op::MulN { a, b, n }),
                Math::Div => Some(Op::DivN { a, b, n }),
                Math::Mod => Some(Op::ModN { a, b, n }),
                Math::And => Some(Op::AndN { a, b, n }),
                Math::Shr => Some(Op::ShrN { a, b, n }),
                _ => None,
            };
            if let Some(op) = op {
                self.emit(op, price);
                return Ok(());
            }
        }
        let (b, c) = (self.put_down(x)?, self.put_down(y)?);
        let op = match by {
            Math::Add => Op::Add { a, b, c },
            Math::Sub => Op::Sub { a, b, c },
            Math::Mul => Op::Mul { a, b, c },
            Math::Div => Op::Div { a, b, c },
            Math::Mod => Op::Mod { a, b, c },
            Math::And => Op::And { a, b, c },
            Math::Or => Op::Or { a, b, c },
            Math::Xor => Op::Xor { a, b, c },
            Math::Shl => Op::Shl { a, b, c },
            Math::Shr => Op::Shr { a, b, c },
            Math::Pow => Op::Pow { a, b, c },
        };
        self.emit(op, price);
        Ok(())
    }

    fn call(&mut self, name: &str, args: &'a [Expr], a: u8) -> Written {
        let builtin = Builtin::of(name);
        if let (Some(which), [Expr::Each(item, loops)]) =
            (builtin.filter(|which| which.folds()), args)
        {
            return self.fold(which, item, loops, a);
        }
        let price = builtin.map_or(0, |which| price::fixed(which, args.len()));
        match (builtin, args) {
            (Some(Builtin::Len), [list]) => {
                let b = self.held(list)?;
                self.emit(Op::Len { a, b }, price);
                return Ok(());
            }
            (Some(Builtin::Pop), [list]) => {
                let b = self.held(list)?;
                self.emit(Op::Pop { a, b }, price);
                return Ok(());
            }
            (Some(Builtin::Append), [list, item]) => {
                let (a, b) = (self.held(list)?, self.held(item)?);
                self.emit(Op::Push { a, b }, price);
                return Ok(());
            }
            _ => {}
        }
        let first = self.top;
        for (at, arg) in args.iter().enumerate() {
            self.top = first + at;
            self.into(arg, self.top)?;
        }
        let (at, given) = (self.place(first)?, self.small(args.len())?);
        if let Some(which) = builtin {
            self.emit(
                Op::Builtin {
                    which,
                    a,
                    at,
                    given,
                },
                price,
            );
            return Ok(());
        }
        let function = self
            .functions
            .iter()
            .position(|function| function.name == name);
        let function = function.expect("a checked call has a function");
        self.emit(
            Op::Call {
                a,
                at,
                function: function as u32,
            },
            self.prices[function],
        );
        Ok(())
    }

    /// `sum`, `min`, `max`, `any` or `all` of `[item for ...]`, without the list.
    fn fold(&mut self, which: Builtin, item: &'a Expr, loops: &'a [Loop], a: u8) -> Written {
        self.due += OPERATION;
        let held = self.free()?;
        self.top += 1;
        let least = which == Builtin::Min;
        match which {
            Builtin::Sum => {
                self.number(held, 0);
                self.each(loops, None, &mut |writer, _| {
                    let c = writer.held(item)?;
                    writer.emit(
                        Op::Add {
                            a: held,
                            b: held,
                            c,
                        },
                        OPERATION,
                    );
                    Ok(())
                })?;
            }
            Builtin::Min | Builtin::Max => {
                self.emit(Op::Empty { a: held }, 0);
                self.each(loops, None, &mut |writer, _| {
                    let b = writer.held(item)?;
                    writer.emit(Op::Best { least, a: held, b }, OPERATION);
                    Ok(())
                })?;
                self.emit(Op::Some { a: held, least }, 0);
            }
            _ => {
                let all = which == Builtin::All;
                let end = self.label();
                self.number(held, all.into());
                self.each(loops, None, &mut |writer, next| {
                    writer.due += OPERATION;
                    writer.branch(item, all, next)?;
                    writer.number(held, (!all).into());
                    writer.jump(end);
                    Ok(())
                })?;
                self.here(end);
            }
        }
        self.move_to(a, held);
        Ok(())
    }

    /// The loops of `[... for ...]`. `inside` gets the label of the next turn of the innermost one.
    fn each(
        &mut self,
        loops: &'a [Loop],
        next: Option<Label>,
        inside: &mut dyn FnMut(&mut Self, Label) -> Written,
    ) -> Written {
        let Some((turn, rest)) = loops.split_first() else {
            return inside(
                self,
                next.expect("a list that is built has at least one loop"),
            );
        };
        let (top, before, known) = (self.top, self.sure.clone(), self.inner.len());
        // The loop holds two or three places itself, and its names come behind them.
        let first = top + if is_range(&turn.items) { 3 } else { 2 };
        let places = first..first + turn.names.len();
        let places = places
            .map(|at| self.place(at))
            .collect::<Written<Vec<_>>>()?;
        self.turns(&turn.items, &places, |writer, next, _| {
            let names = turn.names.iter().map(String::as_str);
            writer.inner.extend(names.zip(places.iter().copied()));
            for test in &turn.tests {
                writer.due += OPERATION;
                let top = writer.top;
                writer.branch(test, false, next)?;
                writer.top = top;
            }
            writer.each(rest, Some(next), inside)
        })?;
        self.inner.truncate(known);
        self.sure = before;
        self.top = top;
        Ok(())
    }

    // --- tests ---

    /// Goes to `label` if the truth of a value is `want`, and on to the next step otherwise.
    fn branch(&mut self, tree: &'a Expr, want: bool, label: Label) -> Written {
        let top = self.top;
        let to = label.0 as u32;
        if let Some((number, price)) = Self::known(tree) {
            self.due += price;
            if (number != 0) == want {
                self.jump(label);
            }
            return Ok(());
        }
        match tree {
            Expr::Not(inner) => {
                self.due += OPERATION;
                self.branch(inner, !want, label)?;
            }
            Expr::And(x, y) | Expr::Or(x, y) => {
                self.due += OPERATION;
                // `and` is decided by the first part that fails, `or` by the first that holds.
                let decides = matches!(tree, Expr::Or(..));
                if want == decides {
                    self.branch(x, want, label)?;
                    self.maybe(|writer| writer.branch(y, want, label))?;
                } else {
                    let decided = self.label();
                    self.branch(x, decides, decided)?;
                    self.maybe(|writer| writer.branch(y, want, label))?;
                    self.here(decided);
                }
            }
            Expr::Compare(first, steps) => {
                let decided = self.label();
                let mut left = self.arg(first)?;
                let mut before = None;
                for (at, (by, right)) in steps.iter().enumerate() {
                    let right = self.arg(right)?;
                    before.get_or_insert_with(|| self.sure.clone());
                    if at + 1 == steps.len() {
                        self.branch_on(*by, left, right, want, label)?;
                    } else {
                        self.branch_on(
                            *by,
                            left,
                            right,
                            false,
                            if want { decided } else { label },
                        )?;
                    }
                    left = right;
                }
                self.sure = before.expect("a comparison has at least one step");
                if want {
                    self.here(decided);
                }
            }
            _ => {
                let a = self.held(tree)?;
                self.emit(
                    if want {
                        Op::If { a, to }
                    } else {
                        Op::Unless { a, to }
                    },
                    0,
                );
            }
        }
        self.top = top;
        // A jump on a known value inside leaves other ways to get here.
        self.dead = false;
        Ok(())
    }

    fn branch_on(&mut self, by: Order, x: Arg, y: Arg, want: bool, label: Label) -> Written {
        let to = label.0 as u32;
        let top = self.top;
        if matches!(by, Order::In | Order::NotIn) {
            let (b, c) = (self.put_down(x)?, self.put_down(y)?);
            let a = self.free()?;
            self.emit(Op::Compare { by, a, b, c }, OPERATION);
            self.emit(
                if want {
                    Op::If { a, to }
                } else {
                    Op::Unless { a, to }
                },
                0,
            );
            self.top = top;
            return Ok(());
        }
        let by = if want { by } else { opposite(by) };
        let (by, x, y) = match (x, y) {
            (Arg::Number(_), Arg::Place(_)) => (mirrored(by), y, x),
            _ => (by, x, y),
        };
        if let (Arg::Place(a), Arg::Number(number)) = (x, y) {
            if let Ok(n) = i16::try_from(number) {
                let op = match by {
                    Order::Eq => Op::IfEqN { a, n, to },
                    Order::Ne => Op::IfNeN { a, n, to },
                    Order::Lt => Op::IfLtN { a, n, to },
                    Order::Le => Op::IfLeN { a, n, to },
                    Order::Gt => Op::IfGtN { a, n, to },
                    _ => Op::IfGeN { a, n, to },
                };
                self.emit(op, OPERATION);
                return Ok(());
            }
        }
        let (a, b) = (self.put_down(x)?, self.put_down(y)?);
        let op = match by {
            Order::Eq => Op::IfEq { a, b, to },
            Order::Ne => Op::IfNe { a, b, to },
            Order::Lt => Op::IfLt { a, b, to },
            Order::Le => Op::IfLe { a, b, to },
            Order::Gt => Op::IfLt { a: b, b: a, to },
            _ => Op::IfLe { a: b, b: a, to },
        };
        self.emit(op, OPERATION);
        self.top = top;
        Ok(())
    }
}

fn is_range(items: &Expr) -> bool {
    matches!(items, Expr::Call(name, _) if Builtin::of(name) == Some(Builtin::Range))
}

/// `not a < b` is `a >= b`.
fn opposite(by: Order) -> Order {
    match by {
        Order::Eq => Order::Ne,
        Order::Ne => Order::Eq,
        Order::Lt => Order::Ge,
        Order::Le => Order::Gt,
        Order::Gt => Order::Le,
        Order::Ge => Order::Lt,
        Order::In => Order::NotIn,
        Order::NotIn => Order::In,
    }
}

/// `a < b` is `b > a`.
fn mirrored(by: Order) -> Order {
    match by {
        Order::Lt => Order::Gt,
        Order::Le => Order::Ge,
        Order::Gt => Order::Lt,
        Order::Ge => Order::Le,
        same => same,
    }
}
