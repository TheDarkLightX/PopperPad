//! The lists of a running program, and everything that is done to them.
//!
//! Memory is counted in cells: [`LIST_CELLS`] for a list and one for each item it ever had. Lists that nothing leads to
//! any more are swept away at fixed places (the start of a turn of a loop and of a call), once the count is more than
//! twice what was left after the last sweep, plus [`FREE_CELLS`]. So the count is the same on every computer, and
//! sweeping costs no more than making the lists did.

use crate::price;
use crate::tree::{Builtin, Math, Order};
use crate::Value;
use std::borrow::Cow;
use std::cmp::Ordering;

/// What a list takes beside its items: its length, its place and what the allocator adds.
pub const LIST_CELLS: u64 = 4;
/// 64 kilobytes, so that new lists stay in the fast part of the computer's memory, and so that a program with a small
/// limit gets its garbage back. Sweeping more often would cost more than it saves.
pub const FREE_CELLS: u64 = 1 << 12;
/// Four gigabytes, whatever a caller allows: more than anybody gives to the program of a stranger.
pub const MAX_CELLS: u64 = 1 << 28;
/// Lists inside each other, where they are compared, sorted, read or given back. Every walk fits on a small stack.
pub const MAX_LISTS: usize = 64;

#[derive(Debug, Clone, Copy)]
pub enum Cell {
    /// A name without a value, or a part that was left out.
    Empty,
    Int(i64),
    List(u32),
}

/// Why a program ends early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    Fault(Cow<'static, str>),
    Fuel,
    Memory,
}

pub type Done<T> = Result<T, Halt>;

pub fn fault<T>(say: impl Into<Cow<'static, str>>) -> Done<T> {
    Err(Halt::Fault(say.into()))
}

/// The fuel an operation can draw on while its size becomes known.
#[derive(Debug, Clone, Copy)]
pub struct Meter {
    pub left: u64,
    /// More fuel, after the next pause.
    pub reserve: u64,
    /// Paid in advance for the steps that follow in the same run.
    pub ahead: u64,
    /// The advance was needed: from here on every step has to pay by itself.
    pub careful: bool,
}

impl Meter {
    /// All there is, and nothing was paid ahead.
    pub fn of(fuel: u64) -> Self {
        Self {
            left: fuel,
            reserve: 0,
            ahead: 0,
            careful: false,
        }
    }

    pub fn pay(&mut self, price: u64) -> Done<()> {
        let all = self.left + self.reserve;
        if price <= self.left {
            self.left -= price;
        } else if price <= all {
            (self.left, self.reserve) = (0, all - price);
        } else if price <= all + self.ahead {
            self.left = all + self.ahead - price;
            (self.reserve, self.ahead, self.careful) = (0, 0, true);
        } else {
            return Err(Halt::Fuel);
        }
        Ok(())
    }
}

pub struct Heap {
    pub lists: Vec<Vec<Cell>>,
    /// The places in `lists` that are in use.
    held: Vec<u32>,
    marks: Vec<bool>,
    /// The lists that the places of the program led to at the last sweep, each with the first place that held it.
    roots: Vec<(usize, u32)>,
    free: Vec<u32>,
    pub used: u64,
    peak: u64,
    limit: u64,
    sweep_at: u64,
    /// The next count at which something has to happen.
    pub trip: u64,
    /// A sweep waits for the next place where it may happen.
    pub due: bool,
}

const OPEN: u64 = price::OPEN as u64;
const TOO_LARGE: &str =
    "this number does not fit: numbers go from -9223372036854775808 to 9223372036854775807";
const TOO_DEEP: &str = "more than 64 lists inside each other, or a list that contains itself";

impl Heap {
    pub fn new(limit: u64) -> Self {
        let limit = limit.min(MAX_CELLS);
        Self {
            lists: Vec::new(),
            held: Vec::new(),
            marks: Vec::new(),
            roots: Vec::new(),
            free: Vec::new(),
            used: 0,
            peak: 0,
            limit,
            sweep_at: FREE_CELLS,
            trip: limit.min(FREE_CELLS),
            due: false,
        }
    }

    /// The most cells that were counted at any time.
    pub fn peak(&self) -> u64 {
        self.peak.max(self.used)
    }

    // --- room ---

    pub fn take(&mut self, cells: u64) -> Done<()> {
        self.used = self.used.saturating_add(cells);
        if self.used > self.trip {
            return self.tripped();
        }
        Ok(())
    }

    #[cold]
    pub fn tripped(&mut self) -> Done<()> {
        if self.used > self.limit {
            return Err(Halt::Memory);
        }
        self.due = true;
        self.trip = self.limit;
        Ok(())
    }

    /// A place whose cells were taken.
    fn place(&mut self, items: Vec<Cell>) -> Cell {
        let at = match self.free.pop() {
            Some(at) => {
                self.lists[at as usize] = items;
                at
            }
            None => {
                self.lists.push(items);
                self.marks.push(false);
                u32::try_from(self.lists.len() - 1).expect("fewer lists than cells, and those fit")
            }
        };
        self.held.push(at);
        Cell::List(at)
    }

    /// An empty list, in the room of an old one if there is any.
    pub fn new_list(&mut self) -> Done<Cell> {
        self.take(LIST_CELLS)?;
        Ok(match self.free.pop() {
            Some(at) => {
                self.held.push(at);
                Cell::List(at)
            }
            None => self.place(Vec::new()),
        })
    }

    fn make(&mut self, length: u64, items: impl FnOnce(&Self) -> Vec<Cell>) -> Done<Cell> {
        self.take(length.saturating_add(LIST_CELLS))?;
        let items = items(self);
        Ok(self.place(items))
    }

    /// Clears away every list that no place leads to. The first `same` places hold what they held at the last sweep, so
    /// that a sweep below a thousand unfinished calls does not have to look at all of them again.
    pub fn sweep(&mut self, places: &[Cell], same: usize) {
        /// Rooms up to this size stay for the next list, which saves the way to the allocator.
        const KEEP: usize = 16;
        /// The smallest room a list gets when something is added to it.
        const LEAST: usize = 4;
        let marks = &mut self.marks;
        let mut found = |cell: &Cell| match *cell {
            Cell::List(at) if !std::mem::replace(&mut marks[at as usize], true) => Some(at),
            _ => None,
        };
        let known = self.roots.partition_point(|(place, _)| *place < same);
        self.roots.truncate(known);
        self.roots.iter().for_each(|(_, at)| {
            found(&Cell::List(*at));
        });
        let new = places.iter().enumerate().skip(same);
        let new = new.filter_map(|(place, cell)| found(cell).map(|at| (place, at)));
        self.roots.extend(new);
        let mut way: Vec<u32> = self.roots.iter().map(|(_, at)| *at).collect();
        while let Some(at) = way.pop() {
            way.extend(self.lists[at as usize].iter().filter_map(&mut found));
        }
        self.peak = self.peak();
        let mut used = 0;
        self.held.retain(|at| {
            let list = &mut self.lists[*at as usize];
            if std::mem::take(&mut self.marks[*at as usize]) {
                used += LIST_CELLS + list.len() as u64;
                // Room that was given up counts no longer, so it has to go.
                if list.capacity() > 2 * list.len() + LEAST {
                    list.shrink_to(list.len());
                }
                return true;
            }
            if list.capacity() > KEEP {
                *list = Vec::new();
            }
            list.clear();
            self.free.push(*at);
            false
        });
        self.used = used;
        self.sweep_at = 2 * used + FREE_CELLS;
        self.trip = self.limit.min(self.sweep_at);
        self.due = false;
    }

    // --- values from outside and back ---

    pub fn bring(&mut self, value: &Value, meter: &mut Meter, depth: usize) -> Done<Cell> {
        let items = match value {
            Value::Int(number) => return Ok(Cell::Int(*number)),
            Value::List(_) if depth == MAX_LISTS => return fault(TOO_DEEP),
            Value::List(items) => items,
        };
        meter.pay(OPEN + items.len() as u64)?;
        self.take(LIST_CELLS + items.len() as u64)?;
        let cells = items.iter().map(|item| self.bring(item, meter, depth + 1));
        let cells = cells.collect::<Done<Vec<_>>>()?;
        Ok(self.place(cells))
    }

    pub fn give(&mut self, cell: Cell, meter: &mut Meter, depth: usize) -> Done<Value> {
        let at = match cell {
            Cell::List(_) if depth == MAX_LISTS => return fault(TOO_DEEP),
            Cell::List(at) => at as usize,
            Cell::Int(number) => return Ok(Value::Int(number)),
            Cell::Empty => return Ok(Value::Int(0)),
        };
        let length = self.lists[at].len();
        meter.pay(OPEN + length as u64)?;
        // A list can stand in many places of the result, and each is a copy.
        self.take(LIST_CELLS + length as u64)?;
        let items = (0..length).map(|n| self.give(self.lists[at][n], meter, depth + 1));
        Ok(Value::List(items.collect::<Done<_>>()?))
    }

    // --- looking ---

    pub fn truth(&self, cell: Cell) -> bool {
        match cell {
            Cell::Empty => false,
            Cell::Int(number) => number != 0,
            Cell::List(at) => !self.lists[at as usize].is_empty(),
        }
    }

    fn items(&self, cell: Cell, what: &str) -> Done<usize> {
        match cell {
            Cell::List(at) => Ok(at as usize),
            _ => fault(format!("{what} needs a list, and this is a number")),
        }
    }

    pub fn length(&self, cell: Cell) -> Done<Cell> {
        let at = self.items(cell, "len")?;
        Ok(Cell::Int(self.lists[at].len() as i64))
    }

    fn same(&self, a: Cell, b: Cell, meter: &mut Meter, depth: usize) -> Done<bool> {
        let (a, b) = match (a, b) {
            (Cell::Int(a), Cell::Int(b)) => return Ok(a == b),
            (Cell::List(a), Cell::List(b)) => (a as usize, b as usize),
            _ => return Ok(false),
        };
        if a == b {
            return Ok(true);
        }
        let (a, b) = (&self.lists[a], &self.lists[b]);
        if a.len() != b.len() {
            return Ok(false);
        }
        if depth == MAX_LISTS {
            return fault(TOO_DEEP);
        }
        meter.pay(OPEN + a.len() as u64)?;
        for (a, b) in a.iter().zip(b) {
            if !self.same(*a, *b, meter, depth + 1)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Numbers by size and before lists, lists item by item, a shorter one before its continuations.
    fn order(&self, a: Cell, b: Cell, meter: &mut Meter, depth: usize) -> Done<Ordering> {
        let (a, b) = match (a, b) {
            (Cell::Int(a), Cell::Int(b)) => return Ok(a.cmp(&b)),
            (Cell::List(a), Cell::List(b)) => (a as usize, b as usize),
            (Cell::List(_), _) => return Ok(Ordering::Greater),
            _ => return Ok(Ordering::Less),
        };
        if a == b {
            return Ok(Ordering::Equal);
        }
        if depth == MAX_LISTS {
            return fault(TOO_DEEP);
        }
        let (a, b) = (&self.lists[a], &self.lists[b]);
        meter.pay(OPEN + a.len().min(b.len()) as u64)?;
        for (a, b) in a.iter().zip(b) {
            let order = self.order(*a, *b, meter, depth + 1)?;
            if order != Ordering::Equal {
                return Ok(order);
            }
        }
        Ok(a.len().cmp(&b.len()))
    }

    pub fn compare(&self, by: Order, a: Cell, b: Cell, meter: &mut Meter) -> Done<bool> {
        match by {
            Order::Eq => return self.same(a, b, meter, 0),
            Order::Ne => return self.same(a, b, meter, 0).map(|same| !same),
            Order::In => return self.find(b, a, "in", meter).map(|at| at.is_some()),
            Order::NotIn => return self.find(b, a, "not in", meter).map(|at| at.is_none()),
            _ => {}
        }
        if matches!(a, Cell::List(_)) != matches!(b, Cell::List(_)) {
            return fault("a number and a list cannot be put in order");
        }
        let order = self.order(a, b, meter, 0)?;
        Ok(match by {
            Order::Lt => order.is_lt(),
            Order::Le => order.is_le(),
            Order::Gt => order.is_gt(),
            _ => order.is_ge(),
        })
    }

    /// The first place of a value in a list.
    fn find(&self, list: Cell, value: Cell, what: &str, meter: &mut Meter) -> Done<Option<usize>> {
        let items = &self.lists[self.items(list, what)?];
        meter.pay(items.len() as u64)?;
        if let Cell::Int(number) = value {
            return Ok(items
                .iter()
                .position(|item| matches!(item, Cell::Int(n) if *n == number)));
        }
        for (at, item) in items.iter().enumerate() {
            if self.same(*item, value, meter, 0)? {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    /// The smaller or the larger of two values, the first of equal ones.
    pub fn best(&self, least: bool, a: Cell, b: Cell, meter: &mut Meter) -> Done<Cell> {
        let order = match (a, b) {
            (Cell::Empty, _) => return Ok(b),
            (Cell::Int(a), Cell::Int(b)) => b.cmp(&a),
            _ => self.order(b, a, meter, 0)?,
        };
        Ok(if if least { order.is_lt() } else { order.is_gt() } {
            b
        } else {
            a
        })
    }

    // --- arithmetic ---

    pub fn math(&mut self, by: Math, a: Cell, b: Cell, meter: &mut Meter) -> Done<Cell> {
        let (list, times) = match (by, a, b) {
            (_, Cell::Int(a), Cell::Int(b)) => {
                return whole(by, a, b)
                    .map(Cell::Int)
                    .map_err(|say| Halt::Fault(say.into()))
            }
            (Math::Add, Cell::List(a), Cell::List(b)) => {
                return self.join(a as usize, b as usize, meter)
            }
            (Math::Mul, Cell::List(list), Cell::Int(times))
            | (Math::Mul, Cell::Int(times), Cell::List(list)) => {
                (list as usize, u64::try_from(times).unwrap_or(0))
            }
            (Math::Add, ..) => {
                return fault("+ joins two numbers or two lists: write xs + [x] to add an item")
            }
            _ => return fault(format!("{} needs numbers, and this is a list", by.sign())),
        };
        let length = (self.lists[list].len() as u64).saturating_mul(times);
        meter.pay(length.saturating_add(price::LIST.into()))?;
        self.make(length, |heap| {
            heap.lists[list].repeat(usize::try_from(times).unwrap_or(0))
        })
    }

    fn join(&mut self, a: usize, b: usize, meter: &mut Meter) -> Done<Cell> {
        let length = (self.lists[a].len() + self.lists[b].len()) as u64;
        meter.pay(length + u64::from(price::LIST))?;
        self.make(length, |heap| {
            [&heap.lists[a][..], &heap.lists[b][..]].concat()
        })
    }

    /// `a += b`: a list grows in place, as in Python.
    pub fn grow(&mut self, a: Cell, b: Cell, meter: &mut Meter) -> Done<Cell> {
        if let (Cell::List(list), Cell::List(more)) = (a, b) {
            self.extend(list as usize, more as usize, meter)?;
            return Ok(a);
        }
        self.math(Math::Add, a, b, meter)
    }

    fn extend(&mut self, list: usize, more: usize, meter: &mut Meter) -> Done<()> {
        let length = self.lists[more].len();
        meter.pay(length as u64)?;
        self.take(length as u64)?;
        if list == more {
            self.lists[list].extend_from_within(..);
            return Ok(());
        }
        let items = std::mem::take(&mut self.lists[more]);
        self.lists[list].extend_from_slice(&items);
        self.lists[more] = items;
        Ok(())
    }

    // --- items ---

    fn place_of(&self, list: Cell, index: Cell) -> Done<(usize, usize)> {
        let Cell::List(list) = list else {
            return fault("only a list has items, and this is a number");
        };
        let length = self.lists[list as usize].len();
        let Cell::Int(index) = index else {
            return fault("the place in a list is a number, and this is a list");
        };
        let at = if index < 0 {
            index + length as i64
        } else {
            index
        };
        match usize::try_from(at) {
            Ok(at) if at < length => Ok((list as usize, at)),
            _ => fault(format!("there is no item {index} in a list of {length}")),
        }
    }

    pub fn get(&self, list: Cell, index: Cell) -> Done<Cell> {
        let (list, at) = self.place_of(list, index)?;
        Ok(self.lists[list][at])
    }

    pub fn put(&mut self, list: Cell, index: Cell, value: Cell) -> Done<()> {
        let (list, at) = self.place_of(list, index)?;
        self.lists[list][at] = value;
        Ok(())
    }

    pub fn push(&mut self, list: Cell, value: Cell) -> Done<()> {
        let list = self.items(list, ".append")?;
        self.take(1)?;
        self.lists[list].push(value);
        Ok(())
    }

    /// Takes a list of exactly `count` items apart.
    pub fn apart(&self, list: Cell, count: usize) -> Done<&[Cell]> {
        let Cell::List(at) = list else {
            return fault(format!(
                "{count} names need a list of {count}, and this is a number"
            ));
        };
        let items = &self.lists[at as usize];
        if items.len() != count {
            return fault(format!(
                "{count} names need a list of {count}, and this one has {}",
                items.len()
            ));
        }
        Ok(items)
    }

    /// `list[from:to:step]` with the rules of Python.
    pub fn slice(&mut self, list: Cell, parts: [Cell; 3], meter: &mut Meter) -> Done<Cell> {
        let Cell::List(list) = list else {
            return fault("only a list has parts, and this is a number");
        };
        let list = list as usize;
        let length = self.lists[list].len() as i64;
        let mut given = [None; 3];
        for (part, given) in parts.into_iter().zip(&mut given) {
            *given = match part {
                Cell::Empty => None,
                Cell::Int(number) => Some(number),
                Cell::List(_) => {
                    return fault("the places in xs[from:to:step] are numbers, and this is a list")
                }
            };
        }
        let step = given[2].unwrap_or(1);
        if step == 0 {
            return fault("the step of xs[from:to:step] cannot be 0");
        }
        // Going up, places run from 0 to the length. Going down, from -1 to the last.
        let (low, high) = if step > 0 {
            (0, length)
        } else {
            (-1, length - 1)
        };
        let place = |given: Option<i64>, missing: i64| match given {
            Some(at) if at < 0 => at.saturating_add(length).max(low),
            Some(at) => at.min(high),
            None => missing,
        };
        let (from, to) = if step > 0 {
            (place(given[0], low), place(given[1], high))
        } else {
            (place(given[0], high), place(given[1], low))
        };
        let count = turns(from, to, step);
        meter.pay(count)?;
        self.make(count, |heap| {
            let items = &heap.lists[list];
            if step == 1 {
                // `count` is 0 when `to` is not above `from`.
                return items[from as usize..from as usize + count as usize].to_vec();
            }
            (0..count as i64)
                .map(|n| items[(from + n * step) as usize])
                .collect()
        })
    }

    // --- built-in functions ---

    /// What a sort has to look at: every item, and every item of the lists inside.
    fn weigh(&self, list: usize, meter: &mut Meter, depth: usize) -> Done<u64> {
        if depth == MAX_LISTS {
            return fault(TOO_DEEP);
        }
        let items = &self.lists[list];
        let mut weight = OPEN + items.len() as u64;
        meter.pay(weight)?;
        for item in items {
            if let Cell::List(inner) = item {
                weight = weight.saturating_add(self.weigh(*inner as usize, meter, depth + 1)?);
            }
        }
        Ok(weight)
    }

    fn pay_sort(&self, list: usize, meter: &mut Meter) -> Done<()> {
        let weight = self.weigh(list, meter, 0)?;
        meter.pay(weight.saturating_mul(price::passes(self.lists[list].len() as u64)))
    }

    fn sorted(&self, list: usize) -> Vec<Cell> {
        let items = &self.lists[list];
        let numbers = items.iter().map(|item| match item {
            Cell::Int(number) => Some(*number),
            _ => None,
        });
        if let Some(mut numbers) = numbers.collect::<Option<Vec<i64>>>() {
            numbers.sort_unstable();
            return numbers.into_iter().map(Cell::Int).collect();
        }
        let mut items = items.clone();
        items.sort_by(|a, b| {
            // The weighing paid for this and found no list too deep.
            let mut paid = Meter::of(u64::MAX);
            self.order(*a, *b, &mut paid, 0).unwrap_or(Ordering::Equal)
        });
        items
    }

    pub fn call(&mut self, which: Builtin, given: &[Cell], meter: &mut Meter) -> Done<Cell> {
        use Builtin as B;
        let name = which.name();
        let first = given[0];
        match which {
            B::Append => {
                self.push(first, given[1])?;
                return Ok(Cell::Int(0));
            }
            B::Bool => return Ok(Cell::Int(self.truth(first).into())),
            B::Len => return self.length(first),
            B::Range => return self.range(given, meter),
            B::Zip => return self.zip(given, meter),
            B::Min | B::Max if given.len() > 1 => {
                return given[1..].iter().try_fold(first, |best, next| {
                    self.best(which == B::Min, best, *next, meter)
                })
            }
            B::Abs
            | B::BitLength
            | B::Divmod
            | B::Gcd
            | B::Int
            | B::Isqrt
            | B::Mix
            | B::Mulmod
            | B::Popcount
            | B::Pow => return self.number(which, given, meter),
            _ => {}
        }
        let list = self.items(first, name)?;
        let length = self.lists[list].len();
        match which {
            B::All | B::Any | B::Max | B::Min | B::Reverse | B::Sum | B::Reversed | B::List => {
                meter.pay(length as u64)?
            }
            _ => {}
        }
        let items = &self.lists[list];
        match which {
            B::All => return Ok(Cell::Int(items.iter().all(|item| self.truth(*item)).into())),
            B::Any => return Ok(Cell::Int(items.iter().any(|item| self.truth(*item)).into())),
            B::Sum => return total(items),
            B::Max | B::Min => {
                let Some((first, rest)) = items.split_first() else {
                    return fault(format!("{name} of an empty list"));
                };
                let mut rest = rest.iter();
                return rest.try_fold(*first, |best, next| {
                    self.best(which == B::Min, best, *next, meter)
                });
            }
            B::Index => {
                return match self.find(first, given[1], name, meter)? {
                    Some(at) => Ok(Cell::Int(at as i64)),
                    None => fault(".index: this value is not in the list, test with in first"),
                }
            }
            B::Count => {
                meter.pay(length as u64)?;
                let mut count = 0;
                for item in items {
                    count += i64::from(self.same(*item, given[1], meter, 0)?);
                }
                return Ok(Cell::Int(count));
            }
            B::List => return self.make(length as u64, |heap| heap.lists[list].clone()),
            B::Reversed => {
                return self.make(length as u64, |heap| {
                    heap.lists[list].iter().rev().copied().collect()
                })
            }
            B::Sorted => {
                self.pay_sort(list, meter)?;
                return self.make(length as u64, |heap| heap.sorted(list));
            }
            B::Set => return self.set(list, meter),
            B::Enumerate => {
                let numbers = |n| Cell::Int(n as i64);
                return self.pairs(length, 2, meter, |heap, n| {
                    vec![numbers(n), heap.lists[list][n]]
                });
            }
            B::Pop => return self.pop(list, given.get(1).copied(), meter),
            B::Sort => {
                self.pay_sort(list, meter)?;
                self.lists[list] = self.sorted(list);
            }
            B::Extend => {
                let more = self.items(given[1], name)?;
                self.extend(list, more, meter)?;
            }
            B::Insert => self.insert(list, given[1], given[2], meter)?,
            B::Reverse => self.lists[list].reverse(),
            _ => self.lists[list].clear(),
        }
        Ok(Cell::Int(0))
    }

    /// Functions of numbers.
    fn number(&mut self, which: Builtin, given: &[Cell], meter: &mut Meter) -> Done<Cell> {
        use Builtin as B;
        let mut numbers = [0; 3];
        for (cell, number) in given.iter().zip(&mut numbers) {
            let Cell::Int(value) = cell else {
                return fault(format!(
                    "{} needs numbers, and this is a list",
                    which.name()
                ));
            };
            *number = *value;
        }
        let [a, b, m] = numbers;
        let result = match which {
            B::Int => a,
            B::Abs => a.checked_abs().map_or_else(|| fault(TOO_LARGE), Ok)?,
            B::BitLength => 64 - i64::from(a.unsigned_abs().leading_zeros()),
            B::Popcount if a < 0 => return fault("popcount needs a number from 0 up"),
            B::Popcount => a.count_ones().into(),
            B::Isqrt if a < 0 => return fault("isqrt needs a number from 0 up"),
            B::Isqrt => a.isqrt(),
            B::Mix => mix(a),
            B::Gcd => i64::try_from(gcd(a.unsigned_abs(), b.unsigned_abs()))
                .or_else(|_| fault(TOO_LARGE))?,
            B::Divmod => {
                let halt = |say: &'static str| Halt::Fault(say.into());
                let quotient = whole(Math::Div, a, b).map_err(halt)?;
                let rest = whole(Math::Mod, a, b).map_err(halt)?;
                return self.make(2, |_| vec![Cell::Int(quotient), Cell::Int(rest)]);
            }
            _ if m <= 0 => {
                return fault(format!(
                    "{} divides by its last value, which has to be above 0",
                    which.name()
                ))
            }
            B::Mulmod => mulmod(a, b, m),
            _ if b < 0 => return fault("a power needs an exponent from 0 up"),
            _ => {
                meter.pay(price::power(b))?;
                powmod(a, b, m)
            }
        };
        Ok(Cell::Int(result))
    }

    fn range(&mut self, given: &[Cell], meter: &mut Meter) -> Done<Cell> {
        let [from, to, step] = span(given)?;
        let count = turns(from, to, step);
        meter.pay(count)?;
        let number = |n| Cell::Int(from.wrapping_add(step.wrapping_mul(n as i64)));
        self.make(count, |_| (0..count).map(number).collect())
    }

    /// A list of `count` new lists with `width` items each.
    fn pairs(
        &mut self,
        count: usize,
        width: usize,
        meter: &mut Meter,
        items: impl Fn(&Self, usize) -> Vec<Cell>,
    ) -> Done<Cell> {
        let (many, wide) = (count as u64, width as u64);
        meter.pay(many * (u64::from(price::LIST) + wide + 1))?;
        self.take(LIST_CELLS + many * (LIST_CELLS + wide + 1))?;
        let mut out = Vec::with_capacity(count);
        for n in 0..count {
            let items = items(self, n);
            out.push(self.place(items));
        }
        Ok(self.place(out))
    }

    fn zip(&mut self, given: &[Cell], meter: &mut Meter) -> Done<Cell> {
        let lists = given.iter().map(|cell| self.items(*cell, "zip"));
        let lists = lists.collect::<Done<Vec<_>>>()?;
        let count = lists
            .iter()
            .map(|list| self.lists[*list].len())
            .min()
            .unwrap_or(0);
        self.pairs(count, lists.len(), meter, |heap, n| {
            lists.iter().map(|list| heap.lists[*list][n]).collect()
        })
    }

    /// The sorted list without repeats.
    fn set(&mut self, list: usize, meter: &mut Meter) -> Done<Cell> {
        self.pay_sort(list, meter)?;
        let length = self.lists[list].len() as u64;
        self.make(length, |heap| {
            let mut items = heap.sorted(list);
            items.dedup_by(|a, b| {
                // The sort paid for a comparison of neighbours.
                let mut paid = Meter::of(u64::MAX);
                heap.same(*a, *b, &mut paid, 0).unwrap_or(false)
            });
            items
        })
    }

    fn pop(&mut self, list: usize, index: Option<Cell>, meter: &mut Meter) -> Done<Cell> {
        let Some(index) = index else {
            return self.lists[list]
                .pop()
                .map_or_else(|| fault("pop from an empty list"), Ok);
        };
        let (_, at) = self.place_of(Cell::List(list as u32), index)?;
        let items = &mut self.lists[list];
        meter.pay((items.len() - 1 - at) as u64 / price::MOVED)?;
        Ok(items.remove(at))
    }

    fn insert(&mut self, list: usize, index: Cell, value: Cell, meter: &mut Meter) -> Done<()> {
        let Cell::Int(index) = index else {
            return fault("the place in a list is a number, and this is a list");
        };
        let length = self.lists[list].len();
        let at = if index < 0 {
            index.saturating_add(length as i64).max(0)
        } else {
            index
        };
        let at = usize::try_from(at).unwrap_or(length).min(length);
        meter.pay((length - at) as u64 / price::MOVED)?;
        self.take(1)?;
        self.lists[list].insert(at, value);
        Ok(())
    }
}

/// Where a `range` begins, ends and how far it goes at once.
pub fn span(given: &[Cell]) -> Done<[i64; 3]> {
    let mut numbers = [0; 3];
    for (cell, number) in given.iter().zip(&mut numbers) {
        let Cell::Int(value) = cell else {
            return fault("range needs numbers, and this is a list");
        };
        *number = *value;
    }
    match (given.len(), numbers) {
        (1, [to, ..]) => Ok([0, to, 1]),
        (2, [from, to, _]) => Ok([from, to, 1]),
        (_, [_, _, 0]) => fault("the step of a range cannot be 0"),
        (_, numbers) => Ok(numbers),
    }
}

/// How many numbers there are from `from` to before `to`.
fn turns(from: i64, to: i64, step: i64) -> u64 {
    let ahead = if step > 0 { from < to } else { from > to };
    if ahead {
        (from.abs_diff(to) - 1) / step.unsigned_abs() + 1
    } else {
        0
    }
}

fn total(items: &[Cell]) -> Done<Cell> {
    let mut sum = 0_i64;
    for item in items {
        let Cell::Int(number) = item else {
            return fault("sum needs a list of numbers, and there is a list inside");
        };
        let Some(next) = sum.checked_add(*number) else {
            return fault(TOO_LARGE);
        };
        sum = next;
    }
    Ok(Cell::Int(sum))
}

/// Arithmetic of whole numbers, exact or refused.
pub fn whole(by: Math, a: i64, b: i64) -> Result<i64, &'static str> {
    let result = match by {
        Math::Add => a.checked_add(b),
        Math::Sub => a.checked_sub(b),
        Math::Mul => a.checked_mul(b),
        Math::Div | Math::Mod if b == 0 => return Err("division by zero"),
        Math::Div => divide(a, b),
        Math::Mod => Some(rest(a, b)),
        Math::And => Some(a & b),
        Math::Or => Some(a | b),
        Math::Xor => Some(a ^ b),
        Math::Pow | Math::Shl | Math::Shr if b < 0 => {
            return Err("the number after **, << or >> has to be 0 or more")
        }
        Math::Pow => match a {
            0 | 1 => Some(if b == 0 { 1 } else { a }),
            -1 => Some(if b % 2 == 0 { 1 } else { -1 }),
            // 2 ** 64 is too large already.
            _ => a.checked_pow(b.min(64) as u32),
        },
        Math::Shl => match a.wrapping_shl(b.min(63) as u32) {
            _ if a == 0 => Some(0),
            shifted if b < 64 && shifted >> b == a => Some(shifted),
            _ => None,
        },
        Math::Shr => Some(a >> b.min(63)),
    };
    result.ok_or(TOO_LARGE)
}

/// Rounds down, unless the result does not fit.
pub fn divide(a: i64, b: i64) -> Option<i64> {
    let quotient = a.checked_div(b)?;
    Some(quotient - i64::from(quotient * b != a && (a < 0) != (b < 0)))
}

/// What a division that rounds down leaves: it has the sign of `b`, which is not 0.
pub fn rest(a: i64, b: i64) -> i64 {
    let rest = a.wrapping_rem(b);
    if rest != 0 && (rest < 0) != (b < 0) {
        rest + b
    } else {
        rest
    }
}

/// Only shifts and differences: a division takes some computers ten times as long as others.
fn gcd(mut a: u64, mut b: u64) -> u64 {
    if a == 0 || b == 0 {
        return a | b;
    }
    let twos = (a | b).trailing_zeros();
    a >>= a.trailing_zeros();
    while b != 0 {
        b >>= b.trailing_zeros();
        (a, b) = (a.min(b), a.abs_diff(b));
    }
    a << twos
}

/// `a * b % m` for `m` above 0. The result is from 0 to `m - 1`.
fn mulmod(a: i64, b: i64, m: i64) -> i64 {
    (i128::from(a) * i128::from(b)).rem_euclid(i128::from(m)) as i64
}

fn powmod(a: i64, mut b: i64, m: i64) -> i64 {
    let (mut result, mut square) = (1 % m, a.rem_euclid(m));
    while b > 0 {
        if b & 1 == 1 {
            result = mulmod(result, square, m);
        }
        square = mulmod(square, square, m);
        b >>= 1;
    }
    result
}

/// The finish of SplitMix64: every bit of the input changes about half of the bits of the result, which is not
/// negative.
fn mix(a: i64) -> i64 {
    let mut bits = (a as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((bits ^ (bits >> 31)) >> 1) as i64
}
