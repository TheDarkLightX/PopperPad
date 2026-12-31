//! Random programs that mostly make sense.

use popperpad_pocket::Value;

/// SplitMix64, so that a seed gives the same programs everywhere.
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut bits = self.0;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bits ^ (bits >> 31)
    }

    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    pub fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }

    pub fn pick<'a, T: ?Sized>(&mut self, items: &[&'a T]) -> &'a T {
        items[self.below(items.len())]
    }
}

pub fn value(random: &mut Random, depth: usize) -> Value {
    if depth == 0 || random.one_in(3) {
        return Value::Int(match random.below(8) {
            0 => i64::MAX - random.below(3) as i64,
            1 => i64::MIN + random.below(3) as i64,
            _ => random.below(40) as i64 - 10,
        });
    }
    let length = random.below(6);
    Value::List((0..length).map(|_| value(random, depth - 1)).collect())
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Number,
    /// Of numbers.
    List,
    /// Of lists of numbers.
    Nested,
}
use Kind::{List, Nested, Number};

impl Kind {
    /// What the items of such a list are.
    fn inside(self) -> Self {
        if self == Nested {
            List
        } else {
            Number
        }
    }
}

fn some_kind(random: &mut Random) -> Kind {
    [Number, Number, List, List, Nested][random.below(5)]
}

fn given(random: &mut Random, kind: Kind) -> Value {
    match kind {
        Number => Value::Int(random.below(30) as i64),
        _ if random.one_in(30) => value(random, 3),
        _ => Value::List(
            (0..random.below(6))
                .map(|_| given(random, kind.inside()))
                .collect(),
        ),
    }
}

struct Function {
    name: String,
    takes: Vec<Kind>,
    gives: Kind,
}

struct Writer<'a> {
    random: &'a mut Random,
    functions: Vec<Function>,
    /// Names that have a value, probably of this kind.
    names: Vec<(String, Kind)>,
    out: String,
    level: usize,
    loops: usize,
    /// Whether the program has [`CHURN`].
    churns: bool,
}

/// Makes enough short-lived lists for a sweep, while whoever calls it is in the middle of something.
const CHURN: &str = "def churn():
    for i in range(8):
        dust = [i] * 9000
    return 2
";

/// The text of a program, and what kind of values `main` expects.
pub fn program(random: &mut Random) -> (String, Vec<Value>) {
    let functions: Vec<Function> = (0..random.below(4))
        .map(|n| Function {
            name: format!("f{n}"),
            takes: (0..random.below(4)).map(|_| some_kind(random)).collect(),
            gives: some_kind(random),
        })
        .collect();
    let takes: Vec<Kind> = (0..random.below(4)).map(|_| some_kind(random)).collect();
    let args = takes.iter().map(|kind| given(random, *kind)).collect();
    let mut writer = Writer {
        random,
        functions,
        names: Vec::new(),
        out: String::new(),
        level: 0,
        loops: 0,
        churns: false,
    };
    writer.churns = writer.random.one_in(3);
    if writer.churns {
        writer.out += CHURN;
    }
    for n in 0..writer.functions.len() {
        let (name, takes, gives) = {
            let function = &writer.functions[n];
            (
                function.name.clone(),
                function.takes.clone(),
                function.gives,
            )
        };
        writer.function(&name, &takes, gives);
    }
    let gives = some_kind(writer.random);
    writer.function("main", &takes, gives);
    (writer.out, args)
}

impl Writer<'_> {
    fn function(&mut self, name: &str, takes: &[Kind], gives: Kind) {
        let names = (0..takes.len()).map(|n| format!("a{n}"));
        self.names = names.zip(takes.iter().copied()).collect();
        let given: Vec<&str> = self.names.iter().map(|name| name.0.as_str()).collect();
        self.out += &format!("def {name}({}):\n", given.join(", "));
        self.level = 1;
        let count = 1 + self.random.below(5);
        if self.random.one_in(4) {
            // Enough lists to make a sweep necessary while others are still in use.
            let (turns, length) = (6 + self.random.below(20), 5_000 + self.random.below(9_000));
            self.line(&format!("for turn in range({turns}):"));
            self.level += 1;
            self.loops += 1;
            let kind = [List, Nested][self.random.below(2)];
            let (name, value) = (self.new_name(kind), self.expr(kind.inside(), 1));
            self.line(&format!("{name} = [{value}] * {length}"));
            self.block(count);
            self.loops -= 1;
            self.level -= 1;
        } else {
            self.block(count);
        }
        if !self.random.one_in(8) {
            let result = self.expr(gives, 3);
            self.line(&format!("return {result}"));
        } else if self.out.ends_with(":\n") {
            self.line("pass");
        }
    }

    fn line(&mut self, text: &str) {
        self.out += &format!("{}{text}\n", "    ".repeat(self.level));
    }

    fn block(&mut self, count: usize) {
        for _ in 0..count {
            self.step();
        }
    }

    fn inner(&mut self) {
        self.level += 1;
        let before = self.out.len();
        let count = self.random.below(4);
        self.block(count);
        if self.out.len() == before {
            self.line("pass");
        }
        self.level -= 1;
    }

    fn name(&mut self, kind: Kind) -> Option<String> {
        let known: Vec<&String> = self
            .names
            .iter()
            .filter(|name| name.1 == kind)
            .map(|name| &name.0)
            .collect();
        if known.is_empty() {
            return None;
        }
        Some(known[self.random.below(known.len())].clone())
    }

    /// A name to give a value of this kind. Now and then it had another kind, or has no value on some way here.
    fn new_name(&mut self, kind: Kind) -> String {
        let name = match self.name(kind) {
            Some(name) if self.random.one_in(2) => name,
            _ => format!("v{}", self.random.below(8)),
        };
        self.names.retain(|known| known.0 != name);
        self.names.push((name.clone(), kind));
        name
    }

    fn step(&mut self) {
        let deep = self.level > 4 || self.loops > 2;
        match self.random.below(if deep { 11 } else { 17 }) {
            0..=3 => {
                let kind = some_kind(self.random);
                let value = self.expr(kind, 3);
                let name = self.new_name(kind);
                self.line(&format!("{name} = {value}"));
            }
            4 => {
                let kind = some_kind(self.random);
                let value = self.expr(kind, 2);
                if let Some(name) = self.name(kind) {
                    let sign = if kind == Number {
                        self.random
                            .pick(&["+=", "+=", "-=", "*=", "//=", "%=", "^="])
                    } else {
                        "+="
                    };
                    self.line(&format!("{name} {sign} {value}"));
                }
            }
            5 => {
                let kind = [List, List, Nested][self.random.below(3)];
                if let Some(list) = self.name(kind) {
                    let (index, value) = (self.index(&list), self.expr(kind.inside(), 2));
                    let sign = self.random.pick(&["=", "=", "+="]);
                    self.line(&format!("if {list}: {list}[{index}] {sign} {value}"));
                }
            }
            6 => {
                let (a, b) = (self.expr(Number, 2), self.expr(Number, 2));
                let (x, y) = (self.new_name(Number), self.new_name(Number));
                let list = self.name(List).unwrap_or("[1, 2]".into());
                let index = self.index(&list);
                let line = match self.random.below(6) {
                    0 => format!("{x}, {y} = [{a}, {b}]"),
                    1 => format!("{x}, {y}, {x} = [{a}, {b}, {}]", self.expr(Number, 1)),
                    2 => format!("{x}, {y}, {x} = {a}, {b}, {}", self.expr(Number, 1)),
                    3 if list != "[1, 2]" => format!("if {list}: {list}[{index}], {x} = {a}, {b}"),
                    4 if list != "[1, 2]" => {
                        format!("if {list}: {x}, {list}[{index}] = [{a}, {b}]")
                    }
                    5 => format!("{x}, {y} = divmod({a}, {b})"),
                    _ => format!("{x}, {y} = {a}, {b}"),
                };
                self.line(&line);
            }
            7 | 8 => {
                let kind = [List, List, Nested][self.random.below(3)];
                if let Some(list) = self.name(kind) {
                    let (index, value) = (self.expr(Number, 1), self.expr(kind.inside(), 2));
                    let change = match self.random.below(9) {
                        0..=3 => format!("append({value})"),
                        4 => format!("insert({index}, {value})"),
                        5 => "sort()".into(),
                        6 => "reverse()".into(),
                        7 => format!("extend({})", self.expr(kind, 2)),
                        _ => self.random.pick(&["clear()", "append(0)"]).to_owned(),
                    };
                    self.line(&format!("{list}.{change}"));
                }
            }
            9 => {
                let (test, other) = (self.expr(Number, 2), self.random.below(20));
                self.line(&format!("assert {test} or {other}, \"no\""));
            }
            10 if self.loops > 0 => {
                let test = self.expr(Number, 2);
                let word = self.random.pick(&["break", "continue"]);
                self.line(&format!("if {test}: {word}"));
            }
            10 => {
                let test = self.expr(Number, 2);
                let result = self.any(2);
                self.line(&format!("if {test}: return {result}"));
            }
            11 | 12 => {
                let test = self.test();
                self.line(&format!("if {test}:"));
                let before = self.names.clone();
                self.inner();
                if self.random.one_in(3) {
                    let test = self.test();
                    self.line(&format!("elif {test}:"));
                    self.inner();
                }
                if self.random.one_in(2) {
                    self.line("else:");
                    self.inner();
                }
                // Keep some names that only have a value on one of the ways.
                if !self.random.one_in(4) {
                    self.names = before;
                }
            }
            13 => {
                let test = self.test();
                self.line(&format!("while {test}:"));
                self.turns();
            }
            14 | 15 => {
                let range = self.range();
                let name = self.new_name(Number);
                self.line(&format!("for {name} in {range}:"));
                self.turns();
            }
            _ => {
                let kind = [List, List, Nested][self.random.below(3)];
                let items = self.expr(kind, 2);
                let pairs = self.random.pick(&["zip", "enumerate", ""]);
                let header = match pairs {
                    "zip" => {
                        let other = self.expr(List, 2);
                        let count = 2 + self.random.below(2);
                        let mut names = vec![self.new_name(kind.inside()), self.new_name(Number)];
                        names.extend((2..count).map(|_| self.new_name(kind.inside())));
                        let more = if count == 3 {
                            format!(", {items}")
                        } else {
                            String::new()
                        };
                        format!(
                            "for {} in zip({items}, {other}{more}):",
                            unlike(&names).join(", ")
                        )
                    }
                    "enumerate" => {
                        let (x, y) = (self.new_name(Number), self.new_name(kind.inside()));
                        let names = unlike(&[x, y]).join(", ");
                        format!("for {names} in enumerate({items}):")
                    }
                    _ => format!("for {} in {items}:", self.new_name(kind.inside())),
                };
                self.line(&header);
                self.turns();
            }
        }
    }

    fn turns(&mut self) {
        let before = self.names.clone();
        self.loops += 1;
        self.inner();
        self.loops -= 1;
        if !self.random.one_in(4) {
            self.names = before;
        }
    }

    fn range(&mut self) -> String {
        let end = self.expr(Number, 1);
        match self.random.below(10) {
            0 => format!("range({end}, {})", self.expr(Number, 1)),
            1 => format!(
                "range({end}, {}, {})",
                self.expr(Number, 1),
                self.expr(Number, 1)
            ),
            2 => format!(
                "range(9, {}, -{})",
                self.random.below(4),
                1 + self.random.below(3)
            ),
            _ => format!("range({})", self.random.below(12)),
        }
    }

    /// A place that exists in a list that is not empty.
    fn index(&mut self, list: &str) -> String {
        let index = self.expr(Number, 0);
        match self.random.below(12) {
            0 => index,
            1 => "0".into(),
            2 => "-1".into(),
            _ => format!("({index}) % len({list})"),
        }
    }

    fn any(&mut self, depth: usize) -> String {
        let kind = some_kind(self.random);
        self.expr(kind, depth)
    }

    fn test(&mut self) -> String {
        let (a, b) = (self.expr(Number, 2), self.expr(Number, 1));
        match self.random.below(6) {
            0 => self.any(2),
            1 => format!("{a} in {}", self.any_list(1)),
            2 => format!("(not ({a} < {b}) and {})", self.expr(Number, 1)),
            _ => format!(
                "{a} {} {b}",
                self.random.pick(&["<", "<=", ">", ">=", "==", "!="])
            ),
        }
    }

    fn expr(&mut self, kind: Kind, depth: usize) -> String {
        // Sometimes the wrong kind, which is mostly a fault.
        let kind = if self.random.one_in(500) {
            some_kind(self.random)
        } else {
            kind
        };
        match kind {
            Number => self.number(depth),
            _ => self.list(kind, depth),
        }
    }

    fn number(&mut self, depth: usize) -> String {
        if self.churns && self.random.one_in(12) {
            return "churn()".into();
        }
        if depth == 0 || self.random.one_in(4) {
            if let Some(name) = self.name(Number).filter(|_| !self.random.one_in(3)) {
                return name;
            }
            // Numbers where the engine changes to another way of writing a step, among others.
            let edges = [
                "32767",
                "32768",
                "-32769",
                "2147483647",
                "2147483648",
                "-2147483649",
                "9223372036854775807",
                "(-9223372036854775807 - 1)",
            ];
            return match self.random.below(24) {
                0 => self.random.pick(&edges).into(),
                1 => "2 ** 40".into(),
                2 => "True".into(),
                3 => "300".into(),
                4 => "40000".into(),
                n => format!("{}", n as i64 - 6),
            };
        }
        let down = depth - 1;
        match self.random.below(22) {
            0..=5 => {
                let sign = self.random.pick(&[
                    "+", "+", "-", "*", "//", "%", "&", "|", "^", "<<", ">>", "**",
                ]);
                let left = self.expr(Number, down);
                let safe = !self.random.one_in(8);
                match sign {
                    "//" | "%" | "<<" | ">>" | "**" if safe => {
                        format!("({left} {sign} {})", 1 + self.random.below(5))
                    }
                    _ => format!("({left} {sign} {})", self.expr(Number, down)),
                }
            }
            6 => format!(
                "({}(-{}))",
                self.random.pick(&["", "~", "not ", "-"]),
                self.expr(Number, down)
            ),
            7 | 8 => format!("({})", self.test()),
            9 => {
                let kind = some_kind(self.random);
                let (a, b, c) = (
                    self.expr(kind, down),
                    self.expr(kind, down),
                    self.expr(kind, down),
                );
                let sign = self.random.pick(&["<", "<=", "==", "!="]);
                let other = if kind == Number {
                    "<"
                } else {
                    self.random.pick(&["<", ">=", "==", "in", "not in"])
                };
                format!("({a} {sign} {b} {other} {c})")
            }
            10 | 11 => match self.name(List) {
                Some(list) => format!("({list}[{}] if {list} else 7)", self.index(&list)),
                None => format!("{}[0]", self.expr(List, down)),
            },
            12 => format!("len({})", self.any_list(down)),
            13 => {
                let list = self.expr(List, down);
                let name = self.random.pick(&["sum", "min", "max", "any", "all"]);
                format!(
                    "{name}({list}{})",
                    if self.random.one_in(9) { "" } else { " + [1]" }
                )
            }
            14 => self.fold(down),
            15 => format!(
                "({} if {} else {})",
                self.expr(Number, down),
                self.test(),
                self.expr(Number, down)
            ),
            16 => format!(
                "({} {} {})",
                self.any(down),
                self.random.pick(&["and", "or"]),
                self.expr(Number, down)
            ),
            17 => {
                let name = self.random.pick(&[
                    "abs",
                    "popcount",
                    "isqrt",
                    "mix",
                    "bit_length",
                    "int",
                    "bool",
                ]);
                let number = self.expr(Number, down);
                if self.random.one_in(8) {
                    return format!("{name}({number})");
                }
                format!("{name}(abs({number}))")
            }
            18 => {
                let (a, b, c) = (
                    self.expr(Number, down),
                    self.expr(Number, down),
                    self.expr(Number, down),
                );
                match self.random.below(6) {
                    0 => format!("gcd({a}, {b})"),
                    1 => format!("pow({a}, abs({b}), abs({c}) + 1)"),
                    2 => format!("mulmod({a}, {b}, abs({c}) + 1)"),
                    3 => format!("min({a}, {b}, {c})"),
                    _ => format!("max({a}, {b})"),
                }
            }
            19 => match self.name(List) {
                Some(list) => match self.random.below(4) {
                    0 => format!("({list}.pop() if {list} else 3)"),
                    1 => format!("({list}.pop({}) if {list} else 4)", self.index(&list)),
                    2 => format!("{list}.count({})", self.any(down)),
                    _ => format!("({list}.index({list}[-1]) if {list} else 5)"),
                },
                None => "0".into(),
            },
            _ => self.call(Number, down),
        }
    }

    fn any_list(&mut self, depth: usize) -> String {
        let kind = [List, Nested][self.random.below(2)];
        self.expr(kind, depth)
    }

    fn list(&mut self, kind: Kind, depth: usize) -> String {
        if depth == 0 || self.random.one_in(4) {
            if let Some(name) = self.name(kind).filter(|_| !self.random.one_in(4)) {
                return name;
            }
            let plain = ["[]", "[1, 2, 3]", "[3, 1, 2, 1]", "range(9)", "[5] * 4"];
            let nested = [
                "[]",
                "[[1, 2], [0]]",
                "[[3, 1], [2, 1], [3, 1]]",
                "[range(3), []]",
                "[[1, 2]] * 3",
            ];
            return self
                .random
                .pick(if kind == List { &plain } else { &nested })
                .into();
        }
        let down = depth - 1;
        match self.random.below(16) {
            0 | 1 => {
                let count = self.random.below(5);
                let items: Vec<String> =
                    (0..count).map(|_| self.expr(kind.inside(), down)).collect();
                format!("[{}]", items.join(", "))
            }
            2 => format!("({} + {})", self.expr(kind, down), self.expr(kind, down)),
            3 => {
                let times = self.random.pick(&["0", "3", "3000", "20000", "2"]);
                format!("({} * {times})", self.expr(kind, down))
            }
            4 => {
                let mut part = || {
                    if self.random.one_in(3) {
                        String::new()
                    } else {
                        format!("{}", self.random.below(9) as i64 - 4)
                    }
                };
                let (from, to, step) = (part(), part(), part());
                let step = if step == "0" { "" } else { &step };
                format!("{}[{from}:{to}:{step}]", self.expr(kind, down))
            }
            5 | 6 => {
                let name = self.random.pick(&["sorted", "set", "list", "reversed"]);
                format!("{name}({})", self.expr(kind, down))
            }
            7 if kind == Nested => {
                format!("zip({}, {})", self.expr(List, down), self.expr(List, down))
            }
            7 => format!(
                "divmod({}, {})",
                self.expr(Number, down),
                1 + self.random.below(9)
            ),
            8..=11 => self.each(kind.inside(), down, "[", "]"),
            12 => format!(
                "({} if {} else {})",
                self.expr(kind, down),
                self.test(),
                self.expr(kind, down)
            ),
            13 if kind == Nested => format!("enumerate({})", self.expr(List, down)),
            13 => match self.name(Nested) {
                Some(list) => format!("({list}[{}] if {list} else [])", self.index(&list)),
                None => "[]".into(),
            },
            _ => self.call(kind, down),
        }
    }

    fn fold(&mut self, depth: usize) -> String {
        let name = self.random.pick(&["sum", "min", "max", "any", "all"]);
        let kind = if name == "sum" || self.random.one_in(2) {
            Number
        } else {
            List
        };
        self.each(kind, depth, &format!("{name}("), ")")
    }

    fn each(&mut self, kind: Kind, depth: usize, open: &str, close: &str) -> String {
        let before = self.names.clone();
        let mut loops = String::new();
        for _ in 0..1 + usize::from(self.random.one_in(4)) {
            let from = if self.random.one_in(3) { Nested } else { List };
            let plain = self.random.one_in(2);
            let items = if plain {
                self.range()
            } else {
                self.expr(from, depth)
            };
            let inside = if plain { Number } else { from.inside() };
            let name = ["i", "j", "v1"][self.random.below(3)].to_owned();
            if self.random.one_in(6) {
                self.names.push(("k".into(), inside));
                if self.random.one_in(3) {
                    loops += &format!(" for {name}, k, w in zip(range(5), {items}, {items})");
                    self.names.push(("w".into(), inside));
                } else {
                    loops += &format!(" for {name}, k in enumerate({items})");
                }
                self.names.retain(|known| known.0 != name);
                self.names.push((name, Number));
                continue;
            } else {
                loops += &format!(" for {name} in {items}");
            }
            self.names.retain(|known| known.0 != name);
            self.names.push((name, inside));
            if self.random.one_in(3) {
                loops += &format!(" if {}", self.test());
            }
        }
        let item = self.expr(kind, depth);
        self.names = before;
        format!("{open}{item}{loops}{close}")
    }

    fn call(&mut self, kind: Kind, depth: usize) -> String {
        let known: Vec<usize> = (0..self.functions.len())
            .filter(|n| self.functions[*n].gives == kind)
            .collect();
        if known.is_empty() {
            return self.expr(kind, 0);
        }
        let function = &self.functions[known[self.random.below(known.len())]];
        let (name, takes) = (function.name.clone(), function.takes.clone());
        let args: Vec<String> = takes
            .into_iter()
            .map(|kind| self.expr(kind, depth))
            .collect();
        format!("{name}({})", args.join(", "))
    }
}

/// Names of one loop have to differ.
fn unlike(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let mut name = name.clone();
        while out.contains(&name) {
            name.push('x');
        }
        out.push(name);
    }
    out
}
