//! The checked tree of a program: what a source text means, without its spelling.

/// The line of the text a part came from. It helps to find a mistake and says nothing about what a program does, so
/// all lines are equal.
#[derive(Debug, Clone, Copy, Default)]
pub struct Line(pub u32);

impl PartialEq for Line {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub line: Line,
    pub name: String,
    pub takes: Vec<String>,
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub line: Line,
    pub act: Act,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// `a = 1`, `a, b = b, a` or `a, b = pair`: as many values as targets, or one value to take apart.
    Set {
        targets: Vec<Target>,
        values: Vec<Expr>,
    },
    /// `a += 1`
    Change {
        target: Target,
        by: Math,
        value: Expr,
    },
    If {
        arms: Vec<Arm>,
        other: Vec<Statement>,
    },
    While {
        test: Expr,
        body: Vec<Statement>,
    },
    For {
        names: Vec<String>,
        items: Expr,
        body: Vec<Statement>,
    },
    Break,
    Continue,
    Return(Expr),
    Assert {
        test: Expr,
        say: String,
    },
    /// A call on a line of its own.
    Do(Expr),
}

/// One `if` or `elif`.
#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub line: Line,
    pub test: Expr,
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Name(String),
    Item(Expr, Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// Never negative: `-1` is the opposite of 1.
    Number(i64),
    Truth(bool),
    Name(String),
    List(Vec<Expr>),
    Opposite(Box<Expr>),
    Flip(Box<Expr>),
    Not(Box<Expr>),
    Math(Math, Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    /// `a < b <= c`: the first value and at least one step.
    Compare(Box<Expr>, Vec<(Order, Expr)>),
    /// `yes if test else no`
    Choose {
        test: Box<Expr>,
        yes: Box<Expr>,
        no: Box<Expr>,
    },
    Item(Box<Expr>, Box<Expr>),
    /// `list[from:to:step]`
    Slice(Box<Expr>, [Option<Box<Expr>>; 3]),
    Call(String, Vec<Expr>),
    /// `[item for ... in ... if ...]`
    Each(Box<Expr>, Vec<Loop>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Loop {
    pub names: Vec<String>,
    pub items: Expr,
    pub tests: Vec<Expr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Math {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    And,
    Or,
    Xor,
    Shl,
    Shr,
}

impl Math {
    pub const ALL: [(Self, &'static str); 11] = [
        (Self::Add, "+"),
        (Self::Sub, "-"),
        (Self::Mul, "*"),
        (Self::Div, "//"),
        (Self::Mod, "%"),
        (Self::Pow, "**"),
        (Self::And, "&"),
        (Self::Or, "|"),
        (Self::Xor, "^"),
        (Self::Shl, "<<"),
        (Self::Shr, ">>"),
    ];

    pub fn of(sign: &str) -> Option<Self> {
        let row = Self::ALL.iter().find(|row| row.1 == sign);
        row.map(|row| row.0)
    }

    pub fn sign(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
}

impl Order {
    pub const ALL: [(Self, &'static str); 8] = [
        (Self::Eq, "=="),
        (Self::Ne, "!="),
        (Self::Lt, "<"),
        (Self::Le, "<="),
        (Self::Gt, ">"),
        (Self::Ge, ">="),
        (Self::In, "in"),
        (Self::NotIn, "not in"),
    ];

    pub fn of(sign: &str) -> Option<Self> {
        let row = Self::ALL.iter().find(|row| row.1 == sign);
        row.map(|row| row.0)
    }

    pub fn sign(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

/// The functions every program has. There is no other way to reach anything, and none of these reaches out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Abs,
    All,
    Any,
    Append,
    BitLength,
    Bool,
    Clear,
    Count,
    Divmod,
    Enumerate,
    Extend,
    Gcd,
    Index,
    Insert,
    Int,
    Isqrt,
    Len,
    List,
    Max,
    Min,
    Mix,
    Mulmod,
    Pop,
    Popcount,
    Pow,
    Range,
    Reverse,
    Reversed,
    Set,
    Sort,
    Sorted,
    Sum,
    Zip,
}

/// How a built-in function is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// `len(xs)`
    Plain,
    /// `xs.pop()`: changes the list and gives something back.
    Method,
    /// `xs.append(1)`: changes the list and gives nothing back, so it stands on a line of its own.
    Change,
}

/// The most values `min`, `max` and `zip` take, and the most a function can be given.
pub const MOST_TAKEN: usize = 16;

impl Builtin {
    /// Name, form, and the fewest and most values it takes, a method's own list included. The name of a method begins
    /// with its dot, so that a program can still call something else `count`.
    pub const ALL: [(Self, &'static str, Form, usize, usize); 33] = [
        (Self::Abs, "abs", Form::Plain, 1, 1),
        (Self::All, "all", Form::Plain, 1, 1),
        (Self::Any, "any", Form::Plain, 1, 1),
        (Self::Append, ".append", Form::Change, 2, 2),
        (Self::BitLength, "bit_length", Form::Plain, 1, 1),
        (Self::Bool, "bool", Form::Plain, 1, 1),
        (Self::Clear, ".clear", Form::Change, 1, 1),
        (Self::Count, ".count", Form::Method, 2, 2),
        (Self::Divmod, "divmod", Form::Plain, 2, 2),
        (Self::Enumerate, "enumerate", Form::Plain, 1, 1),
        (Self::Extend, ".extend", Form::Change, 2, 2),
        (Self::Gcd, "gcd", Form::Plain, 2, 2),
        (Self::Index, ".index", Form::Method, 2, 2),
        (Self::Insert, ".insert", Form::Change, 3, 3),
        (Self::Int, "int", Form::Plain, 1, 1),
        (Self::Isqrt, "isqrt", Form::Plain, 1, 1),
        (Self::Len, "len", Form::Plain, 1, 1),
        (Self::List, "list", Form::Plain, 1, 1),
        (Self::Max, "max", Form::Plain, 1, MOST_TAKEN),
        (Self::Min, "min", Form::Plain, 1, MOST_TAKEN),
        (Self::Mix, "mix", Form::Plain, 1, 1),
        (Self::Mulmod, "mulmod", Form::Plain, 3, 3),
        (Self::Pop, ".pop", Form::Method, 1, 2),
        (Self::Popcount, "popcount", Form::Plain, 1, 1),
        (Self::Pow, "pow", Form::Plain, 3, 3),
        (Self::Range, "range", Form::Plain, 1, 3),
        (Self::Reverse, ".reverse", Form::Change, 1, 1),
        (Self::Reversed, "reversed", Form::Plain, 1, 1),
        (Self::Set, "set", Form::Plain, 1, 1),
        (Self::Sort, ".sort", Form::Change, 1, 1),
        (Self::Sorted, "sorted", Form::Plain, 1, 1),
        (Self::Sum, "sum", Form::Plain, 1, 1),
        (Self::Zip, "zip", Form::Plain, 2, MOST_TAKEN),
    ];

    pub fn of(name: &str) -> Option<Self> {
        let row = Self::ALL.iter().find(|row| row.1 == name);
        row.map(|row| row.0)
    }

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn form(self) -> Form {
        Self::ALL[self as usize].2
    }

    pub fn takes(self) -> (usize, usize) {
        let row = Self::ALL[self as usize];
        (row.3, row.4)
    }

    /// These work through `[... for ...]` without making the list, and `any` and `all` stop at the first answer.
    pub fn folds(self) -> bool {
        matches!(
            self,
            Self::All | Self::Any | Self::Max | Self::Min | Self::Sum
        )
    }
}

/// Words that cannot be the name of anything: those of Python, so that a program means the same to a Python reader.
pub const RESERVED: [&str; 35] = [
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];

/// Long enough for a clear name, short enough for one line.
pub const MAX_NAME: usize = 40;

pub fn is_name(text: &str) -> bool {
    let mut letters = text.bytes();
    letters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && letters.all(|letter| letter.is_ascii_alphanumeric() || letter == b'_')
        && text.len() <= MAX_NAME
        && !RESERVED.contains(&text)
}

/// A sentence that fits on two lines of a screen.
pub const MAX_SAY: usize = 200;

/// Words of a stranger that are shown when an `assert` fails. No control characters, and none that are invisible or
/// turn the direction of the text around them.
pub fn is_say(text: &str) -> bool {
    let sly = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
    };
    text.chars().count() <= MAX_SAY && !text.chars().any(sly)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_are_in_the_order_of_their_enums() {
        for (at, row) in Math::ALL.iter().enumerate() {
            assert_eq!(row.0 as usize, at);
        }
        for (at, row) in Order::ALL.iter().enumerate() {
            assert_eq!(row.0 as usize, at);
        }
        for (at, row) in Builtin::ALL.iter().enumerate() {
            assert_eq!(row.0 as usize, at);
            assert!(is_name(row.1.trim_start_matches('.')));
            assert_eq!(row.1.starts_with('.'), row.2 != Form::Plain);
        }
    }

    #[test]
    fn names_and_messages_are_plain() {
        assert!(is_name("_a9") && is_name(&"x".repeat(MAX_NAME)));
        for wrong in [
            "",
            "9a",
            "a b",
            "é",
            "if",
            "None",
            &"x".repeat(MAX_NAME + 1),
        ] {
            assert!(!is_name(wrong), "{wrong}");
        }
        assert!(is_say("Größe ≤ 5") && is_say(""));
        assert!(!is_say("a\nb") && !is_say("a\u{202e}b") && !is_say(&"x".repeat(MAX_SAY + 1)));
    }
}
