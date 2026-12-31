//! Words into a tree. What cannot be said here is refused with a sentence that says what to write instead.

use crate::lex::{lex, Token, Word};
use crate::tree::{Act, Arm, Builtin, Expr, Function, Line, Loop, Math, Order, Statement, Target};
use crate::{refuse, Refused};

type Parsed<T> = Result<T, Refused>;

/// How many expressions may stand inside each other. Nobody can read more, and every walk over a tree fits on a small
/// stack.
pub const MAX_NEST: usize = 60;
/// How many blocks may stand inside each other: as many as Python allows.
pub const MAX_BLOCKS: usize = 20;
/// One level of a tree opens at most three levels of the parser: a bracket and both ways to continue.
const MAX_OPEN: usize = 3 * MAX_NEST + 20;

/// How tightly the signs hold their two sides, weakest first.
pub mod hold {
    pub const CHOICE: u8 = 0;
    pub const OR: u8 = 1;
    pub const AND: u8 = 2;
    pub const NOT: u8 = 3;
    pub const COMPARE: u8 = 4;
    pub const SIGN: u8 = 11;
    pub const POWER: u8 = 12;
    pub const ITEM: u8 = 13;
}

impl Math {
    pub fn hold(self) -> u8 {
        match self {
            Self::Or => 5,
            Self::Xor => 6,
            Self::And => 7,
            Self::Shl | Self::Shr => 8,
            Self::Add | Self::Sub => 9,
            Self::Mul | Self::Div | Self::Mod => 10,
            Self::Pow => hold::POWER,
        }
    }
}

pub fn parse(source: &str) -> Parsed<Vec<Function>> {
    let mut parser = Parser {
        tokens: lex(source)?,
        at: 0,
        open: 0,
        blocks: 0,
        depth: 0,
    };
    let mut functions = Vec::new();
    while *parser.word() != Word::End {
        match parser.word() {
            Word::Name(name) if name == "def" => functions.push(parser.function()?),
            Word::Text(_) => parser.note()?,
            Word::Name(name) if matches!(name.as_str(), "import" | "from" | "class") => {
                return parser.unknown_word()
            }
            _ => {
                return parser
                    .refuse("only functions stand at the left edge: put this line inside a def")
            }
        }
    }
    Ok(functions)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    /// Levels of the parser that are at work.
    open: usize,
    blocks: usize,
    /// How deep the expression is that was read last.
    depth: usize,
}

impl Parser {
    fn word(&self) -> &Word {
        &self.tokens[self.at].word
    }

    /// The words end with [`Word::End`], which is never passed.
    fn next_word(&self) -> &Word {
        let last = self.tokens.len() - 1;
        &self.tokens[(self.at + 1).min(last)].word
    }

    fn line(&self) -> Line {
        self.tokens[self.at].line
    }

    fn pass(&mut self) {
        self.at = (self.at + 1).min(self.tokens.len() - 1);
    }

    fn refuse<T>(&self, say: impl Into<String>) -> Parsed<T> {
        refuse(self.line(), say)
    }

    /// Takes a sign or a word like `if` when it comes next.
    fn take(&mut self, expected: &str) -> bool {
        let found = match self.word() {
            Word::Sign(sign) => *sign == expected,
            Word::Name(name) => name == expected,
            _ => false,
        };
        if found {
            self.pass();
        }
        found
    }

    fn need(&mut self, expected: &str) -> Parsed<()> {
        if self.take(expected) {
            return Ok(());
        }
        let shown = self.shown();
        self.refuse(format!("{expected} is missing before {shown}"))
    }

    fn shown(&self) -> String {
        match self.word() {
            Word::Name(name) => name.clone(),
            Word::Number(number) => number.to_string(),
            Word::Text(_) => "the text".into(),
            Word::Sign(sign) => (*sign).into(),
            Word::NewLine | Word::Indent | Word::Dedent => "the end of the line".into(),
            Word::End => "the end of the program".into(),
        }
    }

    fn name(&mut self, what: &str) -> Parsed<String> {
        let Word::Name(name) = self.word() else {
            let shown = self.shown();
            return self.refuse(format!("the name of {what} is missing before {shown}"));
        };
        if known_word(name).is_some() {
            return self.unknown_word();
        }
        let name = name.clone();
        self.pass();
        Ok(name)
    }

    /// A text on a line of its own says something to the reader and does nothing.
    fn note(&mut self) -> Parsed<()> {
        self.pass();
        self.end_of_line()
    }

    fn end_of_line(&mut self) -> Parsed<()> {
        match self.word() {
            Word::NewLine => {
                self.pass();
                Ok(())
            }
            Word::Sign(";") => self.refuse("write each step on a line of its own, without ;"),
            Word::Sign(":") => {
                self.refuse("leave out the type after the name: every value is a number or a list")
            }
            Word::Sign("=") => self.refuse("write one = per line: b = 0, then a = b"),
            Word::Sign("!") => self.refuse("write not x, or x != y"),
            Word::Name(name) if known_word(name).is_some() => self.unknown_word(),
            _ => {
                let shown = self.shown();
                self.refuse(format!("the line should end before {shown}"))
            }
        }
    }

    fn unknown_word<T>(&self) -> Parsed<T> {
        let Word::Name(name) = self.word() else {
            return self.refuse("a name is missing here");
        };
        let say = known_word(name).unwrap_or("this word means nothing here");
        self.refuse(format!("{name}: {say}"))
    }

    // --- functions and statements ---

    fn function(&mut self) -> Parsed<Function> {
        let line = self.line();
        self.pass();
        let name = self.name("the function")?;
        self.need("(")?;
        let mut takes = Vec::new();
        while !self.take(")") {
            if matches!(self.word(), Word::Sign("*" | "**")) {
                return self
                    .refuse("a function takes a fixed number of values: use a list for more");
            }
            takes.push(self.name("a value the function takes")?);
            match self.word() {
                Word::Sign("=") => {
                    return self.refuse("a function has no defaults: give every value in the call")
                }
                Word::Sign(":") => {
                    return self.refuse("leave out the types: every value is a number or a list")
                }
                Word::Sign(")") => {}
                _ => self.need(",")?,
            }
        }
        if *self.word() == Word::Sign("->") {
            return self.refuse("leave out the -> part: every value is a number or a list");
        }
        let body = self.block()?;
        Ok(Function {
            line,
            name,
            takes,
            body,
        })
    }

    /// `:` and either one step on the same line or an indented block.
    fn block(&mut self) -> Parsed<Vec<Statement>> {
        self.need(":")?;
        let mut body = Vec::new();
        if *self.word() != Word::NewLine {
            self.simple(&mut body)?;
            return Ok(body);
        }
        self.pass();
        if *self.word() != Word::Indent {
            return self
                .refuse("the block after : is missing: indent it by four spaces, or write pass");
        }
        self.pass();
        self.blocks += 1;
        if self.blocks > MAX_BLOCKS {
            return self
                .refuse("too many blocks inside each other: move the inner ones into a function");
        }
        while *self.word() != Word::Dedent {
            self.statement(&mut body)?;
        }
        self.blocks -= 1;
        self.pass();
        Ok(body)
    }

    fn statement(&mut self, out: &mut Vec<Statement>) -> Parsed<()> {
        let line = self.line();
        let act =
            match self.word() {
                Word::Indent => return self.refuse("this line begins too far to the right"),
                Word::Name(name) => match name.as_str() {
                    "if" => self.choice()?,
                    "while" => {
                        self.pass();
                        let test = self.expr()?;
                        let body = self.block()?;
                        self.no_else()?;
                        Act::While { test, body }
                    }
                    "for" => {
                        self.pass();
                        let names = self.loop_names()?;
                        let items = self.value()?;
                        let body = self.block()?;
                        self.no_else()?;
                        Act::For { names, items, body }
                    }
                    "def" => return self.refuse(
                        "a function cannot stand inside another: move this def to the left edge",
                    ),
                    "elif" | "else" => return self.refuse(
                        "there is no if above this line at the same distance from the left edge",
                    ),
                    _ => return self.simple(out),
                },
                _ => return self.simple(out),
            };
        out.push(Statement { line, act });
        Ok(())
    }

    fn no_else(&self) -> Parsed<()> {
        match self.word() {
            Word::Name(name) if name == "else" => {
                self.refuse("a loop has no else: set a flag before break instead")
            }
            _ => Ok(()),
        }
    }

    fn choice(&mut self) -> Parsed<Act> {
        let (mut arms, mut other) = (Vec::new(), Vec::new());
        loop {
            let line = self.line();
            self.pass();
            let test = self.expr()?;
            let body = self.block()?;
            arms.push(Arm { line, test, body });
            if matches!(self.word(), Word::Name(name) if name == "elif") {
                continue;
            }
            if self.take("else") {
                if matches!(self.word(), Word::Name(name) if name == "if") {
                    return self.refuse("write elif instead of else if");
                }
                other = self.block()?;
            }
            return Ok(Act::If { arms, other });
        }
    }

    /// One step that fits on a line.
    fn simple(&mut self, out: &mut Vec<Statement>) -> Parsed<()> {
        let line = self.line();
        let word = match self.word() {
            Word::Text(_) => return self.note(),
            Word::Name(name) => name.as_str(),
            _ => "",
        };
        let act = match word {
            "pass" => {
                self.pass();
                return self.end_of_line();
            }
            "break" => {
                self.pass();
                Act::Break
            }
            "continue" => {
                self.pass();
                Act::Continue
            }
            "return" => {
                self.pass();
                Act::Return(if *self.word() == Word::NewLine {
                    Expr::Number(0)
                } else {
                    self.exprs()?
                })
            }
            "assert" => {
                self.pass();
                let test = self.expr()?;
                let say = if self.take(",") {
                    self.say()?
                } else {
                    String::new()
                };
                Act::Assert { test, say }
            }
            "if" | "while" | "for" => {
                return self.refuse(format!(
                    "{word} begins a line of its own below the line before"
                ));
            }
            _ => self.assignment()?,
        };
        out.push(Statement { line, act });
        self.end_of_line()
    }

    fn say(&mut self) -> Parsed<String> {
        let Word::Text(text) = self.word() else {
            return self.refuse("after the comma of an assert stands a plain text in quotes");
        };
        let text = text.clone();
        self.pass();
        Ok(text)
    }

    fn assignment(&mut self) -> Parsed<Act> {
        let (mut left, comma) = self.list_of(&[])?;
        let sign = match self.word() {
            Word::Sign(sign) => *sign,
            _ => "",
        };
        if sign == "=" {
            let targets = left
                .into_iter()
                .map(|expr| self.target(expr))
                .collect::<Parsed<Vec<_>>>()?;
            self.pass();
            let (mut values, _) = self.list_of(&[])?;
            if targets.len() == 1 && comma {
                return self.refuse("to take one item out of a list write x = xs[0]");
            }
            if targets.len() == 1 && values.len() > 1 {
                self.grown()?;
                values = vec![Expr::List(values)];
            }
            if values.len() > 1 && values.len() != targets.len() {
                let (names, given) = (targets.len(), values.len());
                return self.refuse(format!(
                    "{names} names on the left of = and {given} values on the right"
                ));
            }
            return Ok(Act::Set { targets, values });
        }
        if left.len() > 1 || comma {
            return self.refuse(
                "this line works out values and drops them: store them with =, or return them",
            );
        }
        let first = left.pop().expect("list_of gives at least one");
        if let Some(by) = sign.strip_suffix('=').and_then(Math::of) {
            let target = self.target(first)?;
            self.pass();
            let value = self.exprs()?;
            return Ok(Act::Change { target, by, value });
        }
        match (sign, &first) {
            ("/=", _) => self.refuse("write //= : division gives whole numbers and rounds down"),
            (":=", _) => self.refuse("write the assignment on a line of its own, with ="),
            (_, Expr::Call(..)) => Ok(Act::Do(first)),
            (_, Expr::Compare(..)) if !matches!(self.word(), Word::Sign(_)) => {
                self.refuse("this line compares and drops the answer: = stores, == compares")
            }
            (_, Expr::Name(name)) if known_word(name).is_some() => {
                self.at -= 1;
                self.unknown_word()
            }
            ("", _) if *self.word() == Word::NewLine => self
                .refuse("this line works out a value and drops it: store it with =, or return it"),
            _ => {
                self.end_of_line()?;
                self.refuse("this line does nothing")
            }
        }
    }

    fn target(&self, expr: Expr) -> Parsed<Target> {
        match expr {
            Expr::Name(name) => Ok(Target::Name(name)),
            Expr::Item(list, index) => Ok(Target::Item(*list, *index)),
            Expr::Slice(..) => self.refuse(
                "only one item can be set at a time: use a loop, or build a new list with +",
            ),
            Expr::List(_) => self.refuse("write the names on the left of = without brackets"),
            _ => self.refuse("only a name or an item like xs[i] can stand on the left of ="),
        }
    }

    /// The names of `for`, up to and including `in`.
    fn loop_names(&mut self) -> Parsed<Vec<String>> {
        let brackets = self.take("(");
        let mut names = vec![self.name("the loop")?];
        while self.take(",") {
            if matches!(self.word(), Word::Name(name) if name == "in")
                || *self.word() == Word::Sign(")")
            {
                break;
            }
            if *self.word() == Word::Sign("(") {
                return self.refuse(
                    "only plain names stand after for: take the inner list apart in the next line",
                );
            }
            names.push(self.name("the loop")?);
        }
        if brackets {
            self.need(")")?;
        }
        self.need("in")?;
        Ok(names)
    }

    // --- expressions ---

    /// Values with commas between them, until something else follows. Whether the last comma had nothing after it.
    fn list_of(&mut self, ends: &[&str]) -> Parsed<(Vec<Expr>, bool)> {
        let mut out = vec![self.value()?];
        let mut deepest = self.depth;
        let mut comma = false;
        while self.take(",") {
            comma = match self.word() {
                Word::NewLine | Word::End | Word::Sign("=") => true,
                Word::Sign(sign) => ends.contains(sign),
                _ => false,
            };
            if comma {
                break;
            }
            out.push(self.value()?);
            deepest = deepest.max(self.depth);
        }
        self.depth = deepest;
        Ok((out, comma))
    }

    /// One value, or several with commas between them, which are a list.
    fn exprs(&mut self) -> Parsed<Expr> {
        let (mut values, comma) = self.list_of(&[])?;
        Ok(if values.len() == 1 && !comma {
            values.pop().expect("one value")
        } else {
            self.grown()?;
            Expr::List(values)
        })
    }

    fn value(&mut self) -> Parsed<Expr> {
        if *self.word() == Word::Sign("*") {
            return self.refuse("a list cannot be spread out with *: join lists with +");
        }
        self.expr()
    }

    fn expr(&mut self) -> Parsed<Expr> {
        let yes = self.binary(hold::OR)?;
        if !self.take("if") {
            return Ok(yes);
        }
        let deepest = self.depth;
        let test = self.binary(hold::OR)?;
        if !self.take("else") {
            return self.refuse("a choice needs both sides: write x if test else y");
        }
        let deepest = deepest.max(self.depth);
        self.opened()?;
        let no = self.expr()?;
        self.open -= 1;
        self.depth = deepest.max(self.depth);
        self.grown()?;
        Ok(Expr::Choose {
            test: Box::new(test),
            yes: Box::new(yes),
            no: Box::new(no),
        })
    }

    fn opened(&mut self) -> Parsed<()> {
        self.open += 1;
        if self.open > MAX_OPEN {
            return self.refuse("too much inside each other: store a part in a name first");
        }
        Ok(())
    }

    /// The expression read last became part of a larger one.
    fn grown(&mut self) -> Parsed<()> {
        self.depth += 1;
        if self.depth > MAX_NEST {
            return self
                .refuse("this expression is too long or too deep: store a part in a name first");
        }
        Ok(())
    }

    /// Everything that holds at least as tightly as `least`.
    fn binary(&mut self, least: u8) -> Parsed<Expr> {
        self.opened()?;
        let mut left = self.unary(least)?;
        loop {
            if let Some(order) = self.order().filter(|_| least <= hold::COMPARE) {
                left = self.comparison(left, order)?;
                continue;
            }
            let (word, level) = match self.word() {
                Word::Name(name) if name == "or" => (None, hold::OR),
                Word::Name(name) if name == "and" => (None, hold::AND),
                Word::Sign("/") => {
                    return self.refuse("write // : division gives whole numbers and rounds down")
                }
                Word::Sign(sign) => match Math::of(sign) {
                    Some(math) => (Some(math), math.hold()),
                    None => break,
                },
                _ => break,
            };
            if level < least {
                break;
            }
            self.pass();
            let deepest = self.depth;
            // Powers are worked out from the right, everything else from the left.
            let right = self.binary(if level == hold::POWER {
                level
            } else {
                level + 1
            })?;
            self.depth = deepest.max(self.depth);
            self.grown()?;
            let (a, b) = (Box::new(left), Box::new(right));
            left = match word {
                Some(math) => Expr::Math(math, a, b),
                None if level == hold::AND => Expr::And(a, b),
                None => Expr::Or(a, b),
            };
        }
        self.open -= 1;
        Ok(left)
    }

    fn comparison(&mut self, first: Expr, order: Order) -> Parsed<Expr> {
        let (mut steps, mut order) = (Vec::new(), Some(order));
        let mut deepest = self.depth;
        while let Some(next) = order {
            self.pass();
            if next == Order::NotIn {
                self.pass();
            }
            steps.push((next, self.binary(hold::COMPARE + 1)?));
            deepest = deepest.max(self.depth);
            order = self.order();
        }
        self.depth = deepest;
        self.grown()?;
        Ok(Expr::Compare(Box::new(first), steps))
    }

    fn order(&self) -> Option<Order> {
        match (self.word(), self.next_word()) {
            (Word::Sign(sign), _) => Order::of(sign),
            (Word::Name(name), _) if name == "in" => Some(Order::In),
            (Word::Name(first), Word::Name(second)) if first == "not" && second == "in" => {
                Some(Order::NotIn)
            }
            _ => None,
        }
    }

    fn unary(&mut self, least: u8) -> Parsed<Expr> {
        if self.take("not") {
            if least > hold::NOT {
                return self.refuse("put brackets around not");
            }
            let value = self.binary(hold::NOT)?;
            self.grown()?;
            return Ok(Expr::Not(Box::new(value)));
        }
        for (sign, build) in [("-", Expr::Opposite as fn(_) -> _), ("~", Expr::Flip)] {
            if self.take(sign) {
                let value = self.binary(hold::SIGN)?;
                self.grown()?;
                return Ok(build(Box::new(value)));
            }
        }
        if self.take("+") {
            return self.binary(hold::SIGN);
        }
        let mut value = self.atom()?;
        loop {
            if self.take("[") {
                value = self.item(value)?;
            } else if self.take(".") {
                value = self.method(value)?;
            } else if *self.word() == Word::Sign("(") {
                return self.refuse("only a function with a name can be called");
            } else {
                return Ok(value);
            }
        }
    }

    fn atom(&mut self) -> Parsed<Expr> {
        let word = self.word().clone();
        self.depth = 1;
        match word {
            Word::Number(number) => {
                self.pass();
                Ok(Expr::Number(number))
            }
            Word::Name(name) if name == "True" || name == "False" => {
                self.pass();
                Ok(Expr::Truth(name == "True"))
            }
            Word::Name(name) if known_word(&name).is_some() => self.unknown_word(),
            Word::Name(name) => {
                self.pass();
                if self.take("(") {
                    return self.call(name);
                }
                Ok(Expr::Name(name))
            }
            Word::Sign("(") => {
                self.pass();
                if self.take(")") {
                    return Ok(Expr::List(Vec::new()));
                }
                let (mut values, comma) = self.list_of(&[")"])?;
                if matches!(self.word(), Word::Name(name) if name == "for") && values.len() == 1 {
                    let item = values.pop().expect("one value");
                    return self.each(item, ")");
                }
                self.need(")")?;
                Ok(if values.len() == 1 && !comma {
                    values.pop().expect("one value")
                } else {
                    self.grown()?;
                    Expr::List(values)
                })
            }
            Word::Sign("[") => {
                self.pass();
                if self.take("]") {
                    return Ok(Expr::List(Vec::new()));
                }
                let (mut values, comma) = self.list_of(&["]"])?;
                if matches!(self.word(), Word::Name(name) if name == "for") && values.len() == 1 && !comma {
                    let item = values.pop().expect("one value");
                    return self.each(item, "]");
                }
                self.need("]")?;
                self.grown()?;
                Ok(Expr::List(values))
            }
            Word::Sign("{") => self.refuse(
                "there are no sets or tables with { }: use a list with one place for each number, or a sorted list of pairs",
            ),
            Word::Sign("!") => self.refuse("write not x, or x != y"),
            Word::Sign("&") => self.refuse("write and between two tests"),
            Word::Sign("|") => self.refuse("write or between two tests"),
            Word::Text(_) => self.refuse("a text can only stand after an assert: values are numbers and lists"),
            _ => {
                let shown = self.shown();
                self.refuse(format!("a value is missing before {shown}"))
            }
        }
    }

    /// The part of `[item for ... in ...]` after the item.
    fn each(&mut self, item: Expr, close: &str) -> Parsed<Expr> {
        let mut loops = Vec::new();
        let mut deepest = self.depth;
        while self.take("for") {
            let names = self.loop_names()?;
            let items = self.binary(hold::OR)?;
            deepest = deepest.max(self.depth);
            let mut tests = Vec::new();
            while self.take("if") {
                tests.push(self.binary(hold::OR)?);
                deepest = deepest.max(self.depth);
            }
            loops.push(Loop {
                names,
                items,
                tests,
            });
        }
        if matches!(self.word(), Word::Name(name) if name == "else") {
            return self.refuse("write the choice first: [x if test else y for ...]");
        }
        self.need(close)?;
        self.depth = deepest;
        self.grown()?;
        Ok(Expr::Each(Box::new(item), loops))
    }

    fn call(&mut self, name: String) -> Parsed<Expr> {
        let args = self.args()?;
        self.grown()?;
        match Builtin::of(&name) {
            Some(Builtin::Pow) if args.len() == 2 => self.refuse("write a ** b"),
            _ => Ok(Expr::Call(name, args)),
        }
    }

    /// What stands between the brackets of a call.
    fn args(&mut self) -> Parsed<Vec<Expr>> {
        let mut args = Vec::new();
        let mut deepest = 0;
        while !self.take(")") {
            if matches!(self.word(), Word::Sign("**")) {
                return self.refuse("give every value by itself");
            }
            if let (Word::Name(name), Word::Sign("=")) = (self.word(), self.next_word()) {
                let say = match name.as_str() {
                    "reverse" => "write reversed(sorted(xs))",
                    "key" => "sort a list of [key, value] pairs instead",
                    _ => "give the values in order, without their names",
                };
                return self.refuse(say);
            }
            let value = self.value()?;
            if args.is_empty() && matches!(self.word(), Word::Name(name) if name == "for") {
                return Ok(vec![self.each(value, ")")?]);
            }
            args.push(value);
            deepest = deepest.max(self.depth);
            if *self.word() != Word::Sign(")") {
                self.need(",")?;
            }
        }
        self.depth = deepest;
        Ok(args)
    }

    fn method(&mut self, list: Expr) -> Parsed<Expr> {
        let Word::Name(name) = self.word().clone() else {
            return self
                .refuse("after a dot stands what to do with the list, for example xs.append(1)");
        };
        self.pass();
        if !self.take("(") {
            return self.refuse(format!(
                "values have no parts with names: .{name} means nothing"
            ));
        }
        let mut args = vec![list];
        let deepest = self.depth;
        args.extend(self.args()?);
        self.depth = deepest.max(self.depth);
        self.grown()?;
        let builtin = match name.as_str() {
            "copy" => Some(Builtin::List),
            "bit_count" => Some(Builtin::Popcount),
            "bit_length" => Some(Builtin::BitLength),
            _ => Builtin::of(&format!(".{name}")),
        };
        if let Some(builtin) = builtin {
            return Ok(Expr::Call(builtin.name().into(), args));
        }
        let say = match name.as_str() {
            "add" => "a set is a sorted list here: mark numbers in a list like seen[x] = 1",
            "remove" => "write xs.pop(xs.index(x))",
            "keys" | "values" | "items" | "get" => {
                "there are no tables: use a sorted list of pairs"
            }
            "popleft" => "write xs.pop(0), or keep a number that says where the queue begins",
            _ if Builtin::of(&name).is_some() => return self.refuse(format!("write {name}(xs)")),
            _ => return self.refuse(format!("a list cannot do .{name}()")),
        };
        self.refuse(say)
    }

    /// The part of `xs[...]` after the bracket.
    fn item(&mut self, list: Expr) -> Parsed<Expr> {
        let mut parts = [None, None, None];
        let mut colons = 0;
        let mut deepest = self.depth;
        loop {
            if self.take(":") {
                colons += 1;
                if colons > 2 {
                    return self
                        .refuse("a part of a list has at most two colons: xs[from:to:step]");
                }
            } else if self.take("]") {
                break;
            } else if parts[colons].is_none() {
                parts[colons] = Some(Box::new(self.expr()?));
                deepest = deepest.max(self.depth);
                if *self.word() == Word::Sign(",") {
                    return self.refuse("write xs[i][j] for an item of a list inside a list");
                }
            } else {
                return self.need("]").map(|()| list);
            }
        }
        self.depth = deepest;
        self.grown()?;
        match parts {
            [Some(index), None, None] if colons == 0 => Ok(Expr::Item(Box::new(list), index)),
            [None, None, None] if colons == 0 => {
                self.refuse("the place in the list is missing: xs[0] is the first item")
            }
            parts => Ok(Expr::Slice(Box::new(list), parts)),
        }
    }
}

/// Words that Python knows and that have no place here, or not where they stand, and what to write instead.
fn known_word(name: &str) -> Option<&'static str> {
    Some(match name {
        "import" | "from" => "nothing can be loaded: the functions in the manual are all there are",
        "class" => "there are no classes: keep what belongs together in a list",
        "lambda" => "write a function with def and call it by its name",
        "try" | "except" | "finally" | "with" => {
            "a mistake always ends the program: test with if before the step"
        }
        "raise" => "write assert False, \"why\"",
        "yield" | "async" | "await" => "return a list instead",
        "global" | "nonlocal" => {
            "a function only sees its own names: pass the value in and return it"
        }
        "del" => "write xs.pop(i)",
        "None" => "there is no empty value: use -1 or an empty list",
        "is" => "write == or !=",
        "as" | "and" | "or" | "in" | "not" | "if" | "elif" | "else" | "for" | "while" => {
            "a value is missing before this word"
        }
        "break" | "continue" | "pass" | "return" | "assert" | "def" => {
            "this word begins a line of its own"
        }
        "True" | "False" => "this is a value, not a name that can be used",
        _ => return None,
    })
}
