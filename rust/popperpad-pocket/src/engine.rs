//! Runs the steps of a program.
//!
//! Fuel is paid for a whole run of steps when the engine enters it, because a check after every step would cost more
//! than most steps do. The result is the same as if each step paid just before it ran: when the fuel does not reach to
//! the end of the run, the engine goes on carefully, step by step, and stops where the rule says.

use crate::code::{Code, Entry, Op};
use crate::heap::{divide, fault, rest, span, Cell, Done, Halt, Heap, Meter};
use crate::tree::{Math, Order};
use crate::{Program, Ran, Stop, Value};
use std::sync::Arc;

/// As deep as Python goes by default, so that a program that runs there also runs here.
pub const MAX_CALLS: usize = 1_000;
/// A place in a function has a number of eight bits, so no access can miss its window.
const WINDOW: usize = 256;

type Window = [Cell; WINDOW];

#[derive(Debug, Clone, Copy)]
struct Frame {
    /// The step after the call.
    at: usize,
    base: usize,
    /// The place for the result.
    to: u8,
    /// The caller has waited since the last sweep.
    swept: bool,
}

/// A program that runs a little at a time.
pub struct Machine {
    code: Arc<Code>,
    heap: Heap,
    places: Vec<Cell>,
    frames: Vec<Frame>,
    at: usize,
    base: usize,
    /// Fuel for this part of the run, and for later parts.
    left: u64,
    reserve: u64,
    fuel: u64,
    over: bool,
}

/// Why the inner loop came back.
enum Exit {
    /// A run begins at `at` that this part cannot pay, or lists wait to be swept away.
    Enter,
    /// The step before `at` used up what later steps of its run had paid.
    Careful,
    Return(Cell),
    Halt(Halt),
}

impl Machine {
    /// Gives `main` its values. `fuel` and `memory` bound the whole run.
    pub fn start(program: &Program, args: &[Value], fuel: u64, memory: u64) -> Result<Self, Stop> {
        let code = Arc::clone(&program.code);
        let main = code.functions[code.main];
        let mut machine = Self {
            heap: Heap::new(memory),
            places: vec![Cell::Empty; 4 * WINDOW],
            frames: Vec::new(),
            at: main.start as usize,
            base: 0,
            left: fuel,
            reserve: 0,
            fuel,
            over: false,
            code,
        };
        match machine.bring(main, args) {
            Ok(()) => Ok(machine),
            Err(Halt::Fault(say)) => Err(Stop::Fault {
                line: main.line,
                say: say.into_owned(),
            }),
            Err(halt) => Err(machine.stop(halt)),
        }
    }

    fn bring(&mut self, main: Entry, args: &[Value]) -> Done<()> {
        if args.len() != usize::from(main.takes) {
            return fault(format!(
                "main takes {} values, and {} are given",
                main.takes,
                args.len()
            ));
        }
        let mut meter = Meter::of(self.left);
        meter.pay(main.price.into())?;
        for (place, arg) in self.places.iter_mut().zip(args) {
            *place = self.heap.bring(arg, &mut meter, 0)?;
        }
        self.left = meter.left;
        Ok(())
    }

    /// The fuel used so far.
    #[must_use]
    pub fn used(&self) -> u64 {
        self.fuel - self.left - self.reserve
    }

    /// Runs on for about `work` fuel. Gives the result once there is one, and then nothing more.
    pub fn step(&mut self, work: u64) -> Option<Result<Ran, Stop>> {
        if self.over {
            return None;
        }
        let code = Arc::clone(&self.code);
        let all = self.left + self.reserve;
        // A part has room for at least one run of steps, so every call gets further.
        let floor = all.saturating_sub(work.max(code.owed[self.at].into()));
        let halt = loop {
            let all = self.left + self.reserve;
            let price = u64::from(code.owed[self.at]);
            if self.heap.due {
                if let Some(live) = code.sweeps[self.at] {
                    self.sweep(self.base + usize::from(live));
                }
            }
            let exit = if price > all {
                (self.left, self.reserve) = (all, 0);
                self.go::<true>(&code)
            } else if all - price < floor {
                (self.left, self.reserve) = (all, 0);
                return None;
            } else {
                let after = all - price;
                // Nothing is left for this part while a sweep is due, so that the next run comes back here.
                self.left = if self.heap.due { 0 } else { after - floor };
                self.reserve = after - self.left;
                self.go::<false>(&code)
            };
            let exit = match exit {
                Exit::Careful => self.go::<true>(&code),
                other => other,
            };
            match exit {
                Exit::Enter => {}
                // A careful run ends before its last step.
                Exit::Careful => break Halt::Fuel,
                Exit::Halt(halt) => break halt,
                Exit::Return(cell) => {
                    self.over = true;
                    return Some(self.give(cell).map_err(|halt| self.stop(halt)));
                }
            }
        };
        self.over = true;
        Some(Err(self.stop(halt)))
    }

    /// Clears away the lists that none of the first `live` places leads to.
    fn sweep(&mut self, live: usize) {
        // Whoever waits below another waiting call has waited longer.
        let waited = self.frames.partition_point(|frame| frame.swept);
        let same = self
            .frames
            .get(waited)
            .map_or(self.base, |frame| frame.base);
        self.heap.sweep(&self.places[..live], same);
        self.frames[waited..]
            .iter_mut()
            .for_each(|frame| frame.swept = true);
    }

    fn give(&mut self, cell: Cell) -> Done<Ran> {
        let mut meter = Meter::of(self.left + self.reserve);
        let value = self.heap.give(cell, &mut meter, 0)?;
        (self.left, self.reserve) = (meter.left, 0);
        Ok(Ran {
            value,
            fuel: self.used(),
            memory: self.heap.peak(),
        })
    }

    fn stop(&self, halt: Halt) -> Stop {
        match halt {
            Halt::Fuel => Stop::OutOfFuel,
            Halt::Memory => Stop::OutOfMemory,
            Halt::Fault(say) => Stop::Fault {
                line: self.code.lines[self.at],
                say: say.into_owned(),
            },
        }
    }

    /// Runs steps from `at`, whose run is paid for, until something needs the outer loop. With `CAREFUL`, nothing is
    /// paid for yet and every step pays by itself.
    #[allow(clippy::cognitive_complexity)]
    fn go<const CAREFUL: bool>(&mut self, code: &Code) -> Exit {
        let (ops, owed) = (&code.ops[..], &code.owed[..]);
        let heap = &mut self.heap;
        let (mut at, mut left, mut reserve) = (self.at, self.left, self.reserve);
        let mut p = window(&mut self.places, self.base);

        macro_rules! leave {
            ($exit:expr) => {{
                (self.at, self.left, self.reserve) = (at, left, reserve);
                return $exit;
            }};
        }
        // On to the first step of a run, which is paid here.
        macro_rules! enter {
            ($to:expr) => {{
                at = $to;
                let price = u64::from(owed[at]);
                if CAREFUL || price > left {
                    leave!(if CAREFUL {
                        Exit::Halt(Halt::Fuel)
                    } else {
                        Exit::Enter
                    });
                }
                left -= price;
                continue;
            }};
        }
        macro_rules! next {
            () => {{
                at += 1;
                continue;
            }};
        }
        macro_rules! check {
            ($done:expr) => {
                match $done {
                    Ok(value) => value,
                    Err(halt) => leave!(Exit::Halt(halt)),
                }
            };
        }
        // Work whose price depends on what the values are. `$with` gets a meter.
        macro_rules! slow {
            ($with:expr) => {{
                let ahead = if CAREFUL {
                    0
                } else {
                    u64::from(owed[at] - code.own[at])
                };
                let mut meter = Meter {
                    left,
                    reserve,
                    ahead,
                    careful: false,
                };
                let value = check!($with(&mut meter));
                (left, reserve) = (meter.left, meter.reserve);
                // Setting the fuel aside brings the next run to the outer loop, which sweeps. A careful run ends before.
                if heap.due && !CAREFUL && !meter.careful {
                    (left, reserve) = (0, left + reserve);
                }
                (value, meter.careful)
            }};
        }
        // The same, with the result in a place and on to the next step.
        macro_rules! set {
            ($a:expr, $with:expr) => {{
                let (cell, careful) = slow!($with);
                p[usize::from($a)] = cell;
                at += 1;
                if careful {
                    leave!(Exit::Careful);
                }
                continue;
            }};
        }
        macro_rules! math {
            ($by:expr, $a:expr, $x:expr, $y:expr, $quick:expr) => {{
                if let (&Cell::Int(x), &Cell::Int(y)) = (&$x, &$y) {
                    if let Some(number) = $quick(x, y) {
                        p[usize::from($a)] = Cell::Int(number);
                        next!();
                    }
                }
                let (x, y) = ($x, $y);
                set!($a, |meter: &mut Meter| heap.math($by, x, y, meter))
            }};
        }
        macro_rules! branch {
            ($by:expr, $x:expr, $y:expr, $quick:expr, $to:expr) => {{
                if let (Cell::Int(x), Cell::Int(y)) = (&$x, &$y) {
                    enter!(if $quick(x, y) { $to as usize } else { at + 1 });
                }
                let (x, y) = ($x, $y);
                // The last step of a run, so nothing was paid ahead.
                let (holds, _) = slow!(|meter: &mut Meter| heap.compare($by, x, y, meter));
                enter!(if holds { $to as usize } else { at + 1 });
            }};
        }
        macro_rules! at {
            ($a:expr) => {
                p[usize::from($a)]
            };
        }

        loop {
            if CAREFUL {
                let price = u64::from(code.own[at]);
                if price > left {
                    leave!(Exit::Halt(Halt::Fuel));
                }
                left -= price;
            }
            match ops[at] {
                Op::Rest => next!(),
                Op::Number(a, n) => {
                    at!(a) = Cell::Int(n.into());
                    next!();
                }
                Op::Large(a, large) => {
                    at!(a) = Cell::Int(code.large[large as usize]);
                    next!();
                }
                Op::Empty(a) => {
                    at!(a) = Cell::Empty;
                    next!();
                }
                Op::Copy(a, b) => {
                    at!(a) = at!(b);
                    next!();
                }
                Op::Has(a, name) => {
                    if matches!(at!(a), Cell::Empty) {
                        let name = &code.texts[name as usize];
                        leave!(Exit::Halt(Halt::Fault(
                            format!("{name} has no value yet").into()
                        )));
                    }
                    next!();
                }

                Op::Add(a, b, c) => math!(Math::Add, a, at!(b), at!(c), i64::checked_add),
                Op::AddN(a, b, n) => {
                    math!(Math::Add, a, at!(b), Cell::Int(n.into()), i64::checked_add)
                }
                Op::Sub(a, b, c) => math!(Math::Sub, a, at!(b), at!(c), i64::checked_sub),
                Op::SubN(a, b, n) => {
                    math!(Math::Sub, a, at!(b), Cell::Int(n.into()), i64::checked_sub)
                }
                Op::Mul(a, b, c) => math!(Math::Mul, a, at!(b), at!(c), i64::checked_mul),
                Op::MulN(a, b, n) => {
                    math!(Math::Mul, a, at!(b), Cell::Int(n.into()), i64::checked_mul)
                }
                Op::Div(a, b, c) => math!(Math::Div, a, at!(b), at!(c), quotient),
                Op::DivN(a, b, n) => math!(Math::Div, a, at!(b), Cell::Int(n.into()), quotient),
                Op::Mod(a, b, c) => math!(Math::Mod, a, at!(b), at!(c), remainder),
                Op::ModN(a, b, n) => math!(Math::Mod, a, at!(b), Cell::Int(n.into()), remainder),
                Op::And(a, b, c) => math!(Math::And, a, at!(b), at!(c), |x, y| Some(x & y)),
                Op::AndN(a, b, n) => {
                    math!(Math::And, a, at!(b), Cell::Int(n.into()), |x, y| Some(
                        x & y
                    ))
                }
                Op::Or(a, b, c) => math!(Math::Or, a, at!(b), at!(c), |x, y| Some(x | y)),
                Op::Xor(a, b, c) => math!(Math::Xor, a, at!(b), at!(c), |x, y| Some(x ^ y)),
                Op::Shl(a, b, c) => math!(Math::Shl, a, at!(b), at!(c), left_by),
                Op::Shr(a, b, c) => math!(Math::Shr, a, at!(b), at!(c), right_by),
                Op::ShrN(a, b, n) => math!(Math::Shr, a, at!(b), Cell::Int(n.into()), right_by),
                Op::Pow(a, b, c) => math!(Math::Pow, a, at!(b), at!(c), |_, _| None),
                Op::Grow(a, b) => {
                    if let (Cell::Int(x), Cell::Int(y)) = (&at!(a), &at!(b)) {
                        if let Some(sum) = x.checked_add(*y) {
                            at!(a) = Cell::Int(sum);
                            next!();
                        }
                    }
                    let (x, y) = (at!(a), at!(b));
                    set!(a, |meter: &mut Meter| heap.grow(x, y, meter))
                }
                Op::Opposite(a, b) => {
                    math!(Math::Sub, a, Cell::Int(0), at!(b), i64::checked_sub)
                }
                Op::Flip(a, b) => math!(Math::Xor, a, at!(b), Cell::Int(-1), |x, y| Some(x ^ y)),
                Op::Not(a, b) => {
                    at!(a) = Cell::Int((!heap.truth(at!(b))).into());
                    next!();
                }
                Op::Compare(by, a, b, c) => {
                    let (x, y) = (at!(b), at!(c));
                    set!(a, |meter: &mut Meter| heap
                        .compare(by, x, y, meter)
                        .map(|holds| Cell::Int(holds.into())))
                }

                Op::Jump(to) => enter!(to as usize),
                Op::If(a, to) => enter!(if heap.truth(at!(a)) {
                    to as usize
                } else {
                    at + 1
                }),
                Op::Unless(a, to) => enter!(if heap.truth(at!(a)) {
                    at + 1
                } else {
                    to as usize
                }),
                Op::IfEq(a, b, to) => branch!(Order::Eq, at!(a), at!(b), i64::eq, to),
                Op::IfNe(a, b, to) => branch!(Order::Ne, at!(a), at!(b), i64::ne, to),
                Op::IfLt(a, b, to) => branch!(Order::Lt, at!(a), at!(b), i64::lt, to),
                Op::IfLe(a, b, to) => branch!(Order::Le, at!(a), at!(b), i64::le, to),
                Op::IfEqN(a, n, to) => {
                    branch!(Order::Eq, at!(a), Cell::Int(n.into()), i64::eq, to)
                }
                Op::IfNeN(a, n, to) => {
                    branch!(Order::Ne, at!(a), Cell::Int(n.into()), i64::ne, to)
                }
                Op::IfLtN(a, n, to) => {
                    branch!(Order::Lt, at!(a), Cell::Int(n.into()), i64::lt, to)
                }
                Op::IfLeN(a, n, to) => {
                    branch!(Order::Le, at!(a), Cell::Int(n.into()), i64::le, to)
                }
                Op::IfGtN(a, n, to) => {
                    branch!(Order::Gt, at!(a), Cell::Int(n.into()), i64::gt, to)
                }
                Op::IfGeN(a, n, to) => {
                    branch!(Order::Ge, at!(a), Cell::Int(n.into()), i64::ge, to)
                }

                Op::New(a) => set!(a, |_: &mut Meter| heap.new_list()),
                Op::Push(a, b) => {
                    if let &Cell::List(list) = &at!(a) {
                        if heap.used < heap.trip {
                            heap.used += 1;
                            heap.lists[list as usize].push(at!(b));
                            next!();
                        }
                    }
                    let (list, value) = (at!(a), at!(b));
                    let ((), careful) = slow!(|_: &mut Meter| heap.push(list, value));
                    debug_assert!(!careful, "a push has a fixed price");
                    next!();
                }
                Op::Pop(a, b) => {
                    if let Cell::List(list) = at!(b) {
                        if let Some(cell) = heap.lists[list as usize].pop() {
                            at!(a) = cell;
                            next!();
                        }
                    }
                    let list = at!(b);
                    set!(a, |meter: &mut Meter| heap.call(
                        crate::tree::Builtin::Pop,
                        &[list],
                        meter
                    ))
                }
                Op::Get(a, b, c) => {
                    if let (&Cell::List(list), &Cell::Int(index)) = (&at!(b), &at!(c)) {
                        if let Some(cell) = item(&heap.lists[list as usize], index) {
                            at!(a) = *cell;
                            next!();
                        }
                    }
                    at!(a) = check!(heap.get(at!(b), at!(c)));
                    next!();
                }
                Op::GetN(a, b, n) => {
                    if let &Cell::List(list) = &at!(b) {
                        if let Some(cell) = item(&heap.lists[list as usize], n.into()) {
                            at!(a) = *cell;
                            next!();
                        }
                    }
                    at!(a) = check!(heap.get(at!(b), Cell::Int(n.into())));
                    next!();
                }
                Op::Put(a, b, c) => {
                    if let (&Cell::List(list), &Cell::Int(index)) = (&at!(a), &at!(b)) {
                        let items = &mut heap.lists[list as usize];
                        if let Some(cell) =
                            usize::try_from(index).ok().and_then(|at| items.get_mut(at))
                        {
                            *cell = at!(c);
                            next!();
                        }
                    }
                    check!(heap.put(at!(a), at!(b), at!(c)));
                    next!();
                }
                Op::Len(a, b) => {
                    at!(a) = check!(heap.length(at!(b)));
                    next!();
                }
                Op::Slice(a, b) => {
                    let [list, from, to, step] = [0, 1, 2, 3].map(|n| at!(b.wrapping_add(n)));
                    set!(a, |meter: &mut Meter| heap.slice(
                        list,
                        [from, to, step],
                        meter
                    ))
                }
                Op::Apart(a, b, n) => {
                    let items = check!(heap.apart(at!(b), n.into()));
                    let first = usize::from(a);
                    p[first..first + items.len()].copy_from_slice(items);
                    next!();
                }
                Op::Pair(a, b, c) => {
                    let items = check!(heap.apart(at!(c), 2));
                    at!(a) = items[0];
                    at!(b) = items[1];
                    next!();
                }
                Op::Best(least, a, b) => {
                    if let (&Cell::Int(x), &Cell::Int(y)) = (&at!(a), &at!(b)) {
                        at!(a) = Cell::Int(if least { x.min(y) } else { x.max(y) });
                        next!();
                    }
                    let (old, new) = (at!(a), at!(b));
                    set!(a, |meter: &mut Meter| heap.best(least, old, new, meter))
                }
                Op::Some(a, least) => {
                    if matches!(at!(a), Cell::Empty) {
                        let name = if least { "min" } else { "max" };
                        leave!(Exit::Halt(Halt::Fault(
                            format!("{name} of an empty list").into()
                        )));
                    }
                    next!();
                }

                Op::Call(a, first, function) => {
                    if self.frames.len() + 1 >= MAX_CALLS {
                        let say =
                            "more than 1000 calls inside each other: use a loop and a list instead";
                        leave!(Exit::Halt(Halt::Fault(say.into())));
                    }
                    let entry = code.functions[function as usize];
                    self.frames.push(Frame {
                        at: at + 1,
                        base: self.base,
                        to: a,
                        swept: false,
                    });
                    self.base += usize::from(first);
                    if self.places.len() < self.base + WINDOW {
                        self.places.resize(2 * (self.base + WINDOW), Cell::Empty);
                    }
                    p = window(&mut self.places, self.base);
                    if entry.takes < entry.names {
                        p[usize::from(entry.takes)..usize::from(entry.names)].fill(Cell::Empty);
                    }
                    enter!(entry.start as usize);
                }
                Op::Return(a) => {
                    let cell = at!(a);
                    let Some(frame) = self.frames.pop() else {
                        leave!(Exit::Return(cell));
                    };
                    self.base = frame.base;
                    p = window(&mut self.places, self.base);
                    at!(frame.to) = cell;
                    enter!(frame.at);
                }
                Op::Builtin(which, a, first, given) => {
                    let first = usize::from(first);
                    let given = &p[first..first + usize::from(given)];
                    set!(a, |meter: &mut Meter| heap.call(which, given, meter))
                }

                Op::Range(a, to) => {
                    let first = usize::from(a);
                    let checked = check!(span(&p[first..first + 3]));
                    p[first..first + 3].copy_from_slice(&checked.map(Cell::Int));
                    enter!(to as usize);
                }
                Op::Turn(a, b, to) => {
                    let [now, end, step] = [0, 1, 2].map(|n| match at!(a.wrapping_add(n)) {
                        Cell::Int(number) => number,
                        _ => 0,
                    });
                    if if step > 0 { now < end } else { now > end } {
                        at!(b) = Cell::Int(now);
                        at!(a) = Cell::Int(now.checked_add(step).unwrap_or(end));
                        enter!(to as usize);
                    }
                    enter!(at + 1);
                }
                Op::Count(a, b, to) => {
                    if let (&Cell::Int(now), &Cell::Int(end)) = (&at!(a), &at!(a.wrapping_add(1))) {
                        if now < end {
                            at!(b) = Cell::Int(now);
                            at!(a) = Cell::Int(now + 1);
                            enter!(to as usize);
                        }
                    }
                    enter!(at + 1);
                }
                Op::Over(a, to) => {
                    if !matches!(at!(a), Cell::List(_)) {
                        let say = "for goes over a list or a range, and this is a number";
                        leave!(Exit::Halt(Halt::Fault(say.into())));
                    }
                    enter!(to as usize);
                }
                Op::Next(a, b, to) => {
                    if let (&Cell::List(list), &Cell::Int(place)) =
                        (&at!(a), &at!(a.wrapping_add(1)))
                    {
                        if let Some(cell) = item(&heap.lists[list as usize], place) {
                            at!(b) = *cell;
                            at!(a.wrapping_add(1)) = Cell::Int(place + 1);
                            enter!(to as usize);
                        }
                    }
                    enter!(at + 1);
                }
                Op::NextPair(a, b, c, to) => {
                    if let (&Cell::List(list), &Cell::Int(place)) =
                        (&at!(a), &at!(a.wrapping_add(1)))
                    {
                        if let Some(cell) = item(&heap.lists[list as usize], place) {
                            let items = check!(heap.apart(*cell, 2));
                            at!(b) = items[0];
                            at!(c) = items[1];
                            at!(a.wrapping_add(1)) = Cell::Int(place + 1);
                            enter!(to as usize);
                        }
                    }
                    enter!(at + 1);
                }
                Op::Fail(text) => {
                    let text = &code.texts[text as usize];
                    let say = if text.is_empty() {
                        "an assert does not hold"
                    } else {
                        text
                    };
                    leave!(Exit::Halt(Halt::Fault(say.to_owned().into())));
                }
            }
        }
    }
}

/// The places of the function whose first place is `base`.
fn window(places: &mut [Cell], base: usize) -> &mut Window {
    (&mut places[base..base + WINDOW])
        .try_into()
        .expect("a window of the right size")
}

/// The item at a place from 0 up. Every other place is left to [`Heap::get`].
fn item(items: &[Cell], at: i64) -> Option<&Cell> {
    items.get(usize::try_from(at).ok()?)
}

fn quotient(a: i64, b: i64) -> Option<i64> {
    if b == 0 {
        None
    } else {
        divide(a, b)
    }
}

fn remainder(a: i64, b: i64) -> Option<i64> {
    (b != 0).then(|| rest(a, b))
}

fn left_by(a: i64, b: i64) -> Option<i64> {
    let shifted = a.checked_shl(u32::try_from(b).ok()?)?;
    (shifted >> b == a).then_some(shifted)
}

fn right_by(a: i64, b: i64) -> Option<i64> {
    (b >= 0).then(|| a >> b.min(63))
}
