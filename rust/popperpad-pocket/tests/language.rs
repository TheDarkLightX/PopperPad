//! What programs do, as a person who knows Python expects it, and what is refused.

use popperpad_core::json::{dumps, loads, Layout};
use popperpad_core::Json;
use popperpad_pocket::{
    compile, run, Limits, Machine, Program, Ran, Stop, Value, FREE_CELLS, MAX_PROGRAM, POLL,
};

fn read(text: &str) -> Value {
    Value::try_from(&loads(text).unwrap()).unwrap()
}

/// `main` with these values, which are written as one JSON list.
fn eval(source: &str, args: &str) -> Result<Value, Stop> {
    let program = compile(source).unwrap_or_else(|refused| panic!("{refused}\n{source}"));
    let args = read(args);
    run(
        &program,
        args.as_list().unwrap(),
        Limits::new(10_000_000, 1_000_000),
    )
    .map(|ran| ran.value)
}

/// One expression, without any names.
fn value(expression: &str) -> Result<Value, Stop> {
    eval(&format!("def main():\n    return {expression}\n"), "[]")
}

/// The body of a `main` that takes nothing.
fn body(lines: &str) -> Result<Value, Stop> {
    eval(
        &format!("def main():\n    {}\n", lines.replace('\n', "\n    ")),
        "[]",
    )
}

fn fault(result: Result<Value, Stop>) -> (u32, String) {
    match result {
        Err(Stop::Fault { line, say }) => (line, say),
        other => panic!("{other:?}"),
    }
}

fn refused(source: &str) -> (u32, String) {
    match compile(source) {
        Err(refused) => (refused.line, refused.say),
        Ok(_) => panic!("accepted:\n{source}"),
    }
}

#[test]
fn expressions_give_what_python_gives() {
    // The right side was written by Python 3.13.
    for (expression, expected) in [
        ("1 + 2 * 3 - 4 // 3 % 5", "6"),
        ("[-7 // 2, -7 % 2, 7 // -2, 7 % -2, -7 // -2, -7 % -2]", "[-4,1,-4,-1,3,-1]"),
        ("-2 ** 2", "-4"),
        ("2 ** 3 ** 2", "512"),
        ("(-1) ** 9223372036854775807 + 0 ** 0", "0"),
        ("5 & 3 | 4 ^ 1", "5"),
        ("~5 + (-9 >> 1) + (3 << 4)", "37"),
        ("-9 >> 100", "-1"),
        ("1 < 2 < 3 != 3", "0"),
        ("[1 < 2, 2 <= 1, 3 == 3, 3 != 3, 2 > 1, 1 >= 2]", "[1,0,1,0,1,0]"),
        ("not 1 == 2", "1"),
        ("0 or [] or 7", "7"),
        ("3 and [] and 7", "[]"),
        ("1 if [] else 2 if 0 else 3", "3"),
        ("[1, 2] + [3] * 2 + 0 * [4]", "[1,2,3,3]"),
        ("[1, 2] < [1, 2, 0] < [1, 3] < [2]", "1"),
        ("[2, [1]] == [2, [1]] != [2, [2]]", "1"),
        ("[1] in [[2], [1]] and 3 not in [1, 2]", "1"),
        ("[5, 6, 7][-1] + [5, 6, 7][0]", "12"),
        ("range(10)[2:8:3]", "[2,5]"),
        ("range(10)[::-4]", "[9,5,1]"),
        ("range(10)[-3:]", "[7,8,9]"),
        ("range(5)[3:-99:-1]", "[3,2,1,0]"),
        ("range(5)[9:1]", "[]"),
        ("range(5)[::9223372036854775807] + range(5)[::-9223372036854775807]", "[0,4]"),
        ("[a + b * c for a, b, c in zip([1, 2], [3, 4], [5, 6]) if a]", "[16,26]"),
        ("[range(3), range(2, 5), range(5, 0, -2), range(0, 5, -1)]", "[[0,1,2],[2,3,4],[5,3,1],[]]"),
        ("range(9223372036854775800, 9223372036854775807, 5)", "[9223372036854775800,9223372036854775805]"),
        ("[x * y for x in range(4) if x % 2 for y in (1, 10)]", "[1,10,3,30]"),
        ("[a - b for a, b in [[5, 1], [7, 2]]]", "[4,5]"),
        ("[sum(range(101)), sum([]), sum(x for x in [1, 2])]", "[5050,0,3]"),
        ("[min(3, 1, 2), max([1, 5, 2]), min(x % 3 for x in range(3, 5)), max([1], [0, 9])]", "[1,5,0,[1]]"),
        ("[any([]), all([]), any([0, 2]), all([1, 0]), any(x > 3 for x in range(5))]", "[0,1,1,0,1]"),
        ("sorted([[2, 1], [1, 9], [1, 2, 0], [1, 2]])", "[[1,2],[1,2,0],[1,9],[2,1]]"),
        ("[len(set([3, 1, 3])), set([3, 1, 3])]", "[2,[1,3]]"),
        ("reversed([1, 2, 3]) + list([4])", "[3,2,1,4]"),
        ("enumerate([7, 8])", "[[0,7],[1,8]]"),
        ("zip([1, 2, 3], [4, 5], [6, 7])", "[[1,4,6],[2,5,7]]"),
        ("divmod(-7, 2) + [abs(-3), int(4), bool([0]), bool(0)]", "[-4,1,3,4,1,0]"),
        ("[gcd(12, -18), gcd(0, 0), isqrt(99), isqrt(9223372036854775807)]", "[6,0,9,3037000499]"),
        ("[popcount(255), bit_length(256), bit_length(-1), bit_length(0), 6.bit_count()]", "[8,9,1,0,2]"),
        ("[pow(2, 100, 1000007), pow(-3, 3, 7), pow(5, 0, 1), mulmod(9223372036854775807, 9223372036854775807, 9223372036854775805)]", "[698635,1,0,4]"),
        ("0xff + 0b11 + 0o7 + 1_000", "1265"),
        ("[1, 2, 3].index(3) + [1, 1].count(1)", "4"),
        ("(1, 2) + (3,)", "[1,2,3]"),
        ("[True, False, ()]", "[1,0,[]]"),
        ("-9223372036854775807 - 1", "-9223372036854775808"),
    ] {
        assert_eq!(value(expression), Ok(read(expected)), "{expression}");
    }
}

#[test]
fn steps_do_what_python_does() {
    for (lines, expected) in [
        ("a, b = 1, 2\na, b = b, a\nreturn a, b", "[2,1]"),
        ("xs = [3, 4]\ni = 0\ni, xs[i] = 1, 9\nreturn xs", "[3,9]"),
        ("a, b, c = [1, 2, 3]\nreturn c", "3"),
        ("xs = ys = [1]", ""),
        ("xs = [1]\nys = xs\nys.append(2)\nys += [3]\nys = ys + [4]\nreturn xs", "[1,2,3]"),
        ("xs = [1, 2]\nxs += xs\nxs[1] -= 5\nreturn xs", "[1,-3,1,2]"),
        ("xs = [5, 1, 4]\nxs.sort()\nxs.reverse()\nxs.insert(1, 9)\nxs.insert(-99, 0)\nxs.insert(99, 7)\nreturn xs", "[0,5,9,4,1,7]"),
        ("xs = [1, 2, 3, 4]\na = xs.pop()\nb = xs.pop(0)\nc = xs.pop(-1)\nreturn [a, b, c, xs]", "[4,1,3,[2]]"),
        ("xs = [1]\nxs.extend([2, 3])\nys = xs.copy()\nxs.clear()\nreturn [xs, ys]", "[[],[1,2,3]]"),
        ("n = 0\nfor i in range(10):\n    if i == 3: continue\n    if i == 6: break\n    n += i\nreturn [n, i]", "[12,6]"),
        ("n = 0\nwhile True:\n    n += 1\n    if n > 4:\n        break\nreturn n", "5"),
        ("for i in range(3):\n    i = 10\nreturn i", "10"),
        ("xs = [1, 2]\nfor x in xs:\n    if len(xs) < 6:\n        xs.append(x)\nreturn xs", "[1,2,1,2,1,2]"),
        ("x = 5\nys = [x for x in range(3)]\nreturn [x, ys]", "[5,[0,1,2]]"),
        ("if 0:\n    return 1\nelif []:\n    return 2\nelse:\n    return 3", "3"),
        ("pass", "0"),
        ("return", "0"),
        ("n = 0\nfor a, (b) in [[1, 2]]: n = a + b\nreturn n", ""),
        ("n = 0\nfor a, b in [[1, 2], [3, 4]]: n += a * b\nreturn n", "14"),
        ("n = 0\nfor i, x in enumerate([5, 6]): n += i * x\nreturn n", "6"),
        ("n = 0\nfor a, b, c in zip([1], [2], [3]): n = [a, b, c]\nreturn n", "[1,2,3]"),
        ("x = 7\nx //= 2\nx **= 3\nx <<= 2\nx |= 1\nx %= 50\nreturn x", "9"),
        ("\"\"\"A note\nin two lines.\"\"\"\nreturn (1 +\n  2)  # and more", "3"),
        ("xs = [[0] * 2] * 2\nxs[0][1] = 5\nreturn xs", "[[0,5],[0,5]]"),
    ] {
        if expected.is_empty() {
            assert!(compile(&format!("def main():\n    {}\n", lines.replace('\n', "\n    "))).is_err(), "{lines}");
        } else {
            assert_eq!(body(lines), Ok(read(expected)), "{lines}");
        }
    }
}

#[test]
fn functions_call_each_other_in_any_order() {
    let source = "
def main(n):
    return [fib(n), even(n), grown([0])]

def fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)

def even(n):
    return n == 0 or odd(n - 1)

def odd(n):
    return n != 0 and even(n - 1)

def grown(xs):
    grow(xs)
    return xs

def grow(xs):
    xs.append(len(xs))
";
    assert_eq!(eval(source, "[15]"), Ok(read("[610,0,[0,1]]")));
}

#[test]
fn a_value_may_be_called_like_a_function() {
    let source = "
def main(count):
    sum = 0
    for index in range(count):
        sum += index
    double = double(sum)
    return [sum, double, sum([1, 2]), [sum, sum].count(sum)]

def double(n):
    return 2 * n
";
    assert_eq!(eval(source, "[4]"), Ok(read("[6,12,3,2]")));
}

#[test]
fn what_has_no_result_stops_with_its_line() {
    for (lines, say) in [
        ("x = 1\nreturn x // 0", "division by zero"),
        ("x = 1\nreturn x % 0", "division by zero"),
        ("x = 9223372036854775807\nreturn x + 1", "does not fit"),
        ("x = -9223372036854775807 - 1\nreturn -x", "does not fit"),
        (
            "x = -9223372036854775807 - 1\nreturn x // -1",
            "does not fit",
        ),
        (
            "x = -9223372036854775807 - 1\nreturn abs(x)",
            "does not fit",
        ),
        ("x = 10 ** 10\nreturn x * x", "does not fit"),
        ("x = 1\nreturn x << 63", "does not fit"),
        ("x = 1\nreturn x << -1", "0 or more"),
        ("x = 2\nreturn x ** 63", "does not fit"),
        ("x = [1]\nreturn x[1]", "no item 1 in a list of 1"),
        ("x = [1]\nreturn x[-2]", "no item -2"),
        ("x = [1]\nx[1] = 0", "no item"),
        ("x = 5\nreturn x[0]", "only a list has items"),
        ("x = [1]\nreturn x + 1", "xs + [x]"),
        ("x = [1]\nreturn x < 1", "cannot be put in order"),
        ("x = [1]\nreturn x - [1]", "- needs numbers"),
        (
            "x = [1, 2]\na, b, c = x",
            "3 names need a list of 3, and this one has 2",
        ),
        ("x = [1, 2]\nfor a, b in x: pass", "need a list of 2"),
        ("x = 5\nfor a in x: pass", "goes over a list"),
        ("x = 0\nreturn range(1, 5, x)", "cannot be 0"),
        ("x = []\nreturn min(x)", "min of an empty list"),
        ("x = []\nreturn max(y for y in x)", "max of an empty list"),
        ("x = []\nreturn x.pop()", "empty"),
        ("x = [1]\nreturn x.index(2)", "not in the list"),
        ("x = 3\nassert x < 3, \"x is too big\"", "x is too big"),
        ("x = 3\nassert x < 3", "does not hold"),
        ("x = 3\nif x < 0: y = 1", ""),
        ("if 0: y = 1\nreturn y", "y has no value yet"),
        ("x = []\nx.append(x); ", ""),
        ("x = []\nx.append(x)", ""),
        ("x = [0]\nx[0] = x\nreturn x", ""),
    ] {
        if lines.contains(';') {
            continue;
        }
        let result = body(lines);
        if say.is_empty() && result.is_ok() {
            continue;
        }
        let (line, told) = fault(result);
        let last = 1 + lines.lines().count() as u32;
        assert_eq!(line, last, "{lines}: {told}");
        assert!(told.contains(say), "{lines}: {told}");
    }
}

#[test]
fn a_list_in_itself_harms_nobody() {
    let knot = "x = [0]\nx[0] = x\ny = [0]\ny[0] = y\n";
    for (last, fine) in [
        ("return x == x and x in x and x <= x", true),
        ("return x == y", false),
        ("return x < y", false),
        ("return x", false),
        ("return sorted([x, y])", false),
        ("return len(x[0][0][0])", true),
    ] {
        let result = body(&format!("{knot}{last}"));
        if fine {
            assert_eq!(result, Ok(Value::Int(1)), "{last}");
        } else {
            assert!(fault(result).1.contains("contains itself"), "{last}");
        }
    }
    // A small list that would be endless when written out: 2 ** 40 items.
    let wide = "x = [1]\nfor i in range(40):\n    x = [x, x]\nreturn x";
    assert!(matches!(
        body(wide),
        Err(Stop::OutOfFuel | Stop::OutOfMemory)
    ));
}

#[test]
fn refusals_name_the_line_and_what_to_write() {
    for (line, source, say) in [
        (1, "import os\n", "nothing can be loaded"),
        (1, "x = 1\n", "inside a def"),
        (1, "if __name__ == 1:\n    main()\n", "inside a def"),
        (
            4,
            "def main():\n    if 1:\n        pass\n    else if 2:\n        pass\n",
            "write elif",
        ),
        (2, "def main():\n    return 1 && 2\n", "write and"),
        (2, "def main():\n    return 1 || 2\n", "write or"),
        (2, "def main():\n    return !1\n", "write not"),
        (1, "def f():\n    pass\n", "called main"),
        (1, "", "called main"),
        (2, "def main():\n    return 1 / 2\n", "//"),
        (2, "def main():\n    return 1.5\n", "whole numbers"),
        (2, "def main():\n    return x\n", "x never gets a value"),
        (2, "def main():\n    return main\n", "is a function"),
        (
            2,
            "def main():\n    print(1)\n",
            "return what you want to show",
        ),
        (2, "def main():\n    foo(1)\n", "there is no such function"),
        (
            2,
            "def main():\n    return len(1, 2)\n",
            "len takes 1 values, and 2 are given",
        ),
        (
            2,
            "def main():\n    return main(1)\n",
            "main takes 0 values",
        ),
        (
            2,
            "def main():\n    [].append()\n",
            ".append takes 1 values, and 0 are given",
        ),
        (2, "def main():\n    1 + 2\n", "drops it"),
        (
            3,
            "def main():\n    x = 1\n    x == 2\n",
            "= stores, == compares",
        ),
        (
            2,
            "def main():\n    sorted([1])\n",
            "store what it gives back",
        ),
        (
            2,
            "def main():\n    x = [].append(1)\n",
            "gives nothing back",
        ),
        (
            2,
            "def main():\n    return \"a\"\n",
            "a text can only stand after an assert",
        ),
        (
            2,
            "def main():\n    return {1: 2}\n",
            "sorted list of pairs",
        ),
        (
            2,
            "def main():\n    return None\n",
            "there is no empty value",
        ),
        (
            1,
            "def len():\n    pass\n",
            "always there: choose another name",
        ),
        (2, "def main():\n    return pop([1])\n", "behind the list"),
        (2, "def main():\n    return lambda x: x\n", "with def"),
        (
            2,
            "def main():\n    try:\n        pass\n",
            "ends the program",
        ),
        (2, "def main():\n    x: int = 3\n", "leave out the type"),
        (2, "def main():\n    a = b = 3\n", "one = per line"),
        (2, "def main():\n    a, b = 1, 2, 3\n", "2 names"),
        (
            2,
            "def main():\n    return sorted([1], reverse=True)\n",
            "reversed(sorted(xs))",
        ),
        (2, "def main():\n    return [1].foo()\n", "cannot do .foo()"),
        (2, "def main():\n    return [1, 2][0, 1]\n", "xs[i][j]"),
        (2, "def main():\n    break\n", "inside a loop"),
        (
            3,
            "def main():\n    if 1:\n    return 2\n",
            "indent it by four spaces",
        ),
        (3, "def main():\n    if 1:\n\treturn 2\n", "tab"),
        (
            3,
            "def main():\n    x = 1\n      y = 2\n",
            "too far to the right",
        ),
        (1, "def main(a, a):\n    pass\n", "two values called a"),
        (
            3,
            "def main():\n    pass\ndef main():\n    pass\n",
            "two functions called main",
        ),
        (1, "def main(a: int):\n    pass\n", "leave out the types"),
        (1, "def main(a=1):\n    pass\n", "no defaults"),
        (
            2,
            "def main():\n    return 1 +\n",
            "missing before the end of the line",
        ),
        (2, "def main():\n    return (1\n", "never closes"),
        (2, "def main():\n    x = [1][0:1] = 3\n", "one = per line"),
        (
            3,
            "def main():\n    xs = [1]\n    xs[0:1] = 3\n",
            "one item",
        ),
        (2, "def main():\n    assert 1, x\n", "plain text"),
        (
            2,
            "def main():\n    assert 1, \"a\u{202e}b\"\n",
            "plain characters",
        ),
        (2, "def main():\n    if (x := 3): pass\n", ":="),
        (2, "def main():\n    return 1 if 2\n", "both sides"),
        (
            2,
            "def main():\n    return 9223372036854775808\n",
            "largest number",
        ),
        (2, "def main():\n    while 1: pass\n    else: pass\n", ""),
    ] {
        let (at, told) = refused(source);
        assert!(told.contains(say), "{source}: {told}");
        assert!(at == line || say.is_empty(), "{source}: line {at}: {told}");
    }
}

#[test]
fn limits_hold_at_their_edges() {
    let nested = |depth: usize| {
        format!(
            "def main():\n    return {}1{}\n",
            "[".repeat(depth),
            "]".repeat(depth)
        )
    };
    assert!(compile(&nested(59)).is_ok());
    assert!(refused(&nested(60)).1.contains("too deep"));
    let sum = |terms: usize| format!("def main():\n    return {}\n", vec!["1"; terms].join(" + "));
    assert!(compile(&sum(60)).is_ok());
    assert!(refused(&sum(61)).1.contains("too deep"));
    for open in [
        "(",
        "[",
        "-",
        "not ",
        "f(",
        "1 if ",
        "x[",
        "~",
        "1 ** ",
        "[x for x in ",
    ] {
        // No depth of nesting reaches the end of the stack.
        assert!(
            compile(&format!("def main():\n    return {}", open.repeat(100_000))).is_err(),
            "{open}"
        );
    }
    let blocks = |depth: usize| {
        let lines = (1..=depth).map(|level| format!("{}if 1:\n", "    ".repeat(level)));
        format!(
            "def main():\n{}{}pass\n",
            lines.collect::<String>(),
            "    ".repeat(depth + 1)
        )
    };
    assert!(compile(&blocks(19)).is_ok());
    assert!(refused(&blocks(20)).1.contains("too many blocks"));
    let names = |count: usize| {
        let lines = (0..count).map(|n| format!("    v{n} = {n}\n"));
        format!("def main():\n{}", lines.collect::<String>())
    };
    assert!(compile(&names(249)).is_ok());
    assert!(refused(&names(250)).1.contains("too many names"));
    // Every program that is accepted has enough places, up to the last one.
    let call = (0..7).fold("1".to_owned(), |inner, _| {
        format!("f({}{inner})", "1, ".repeat(15))
    });
    let mut accepted = 0;
    for count in 100..200 {
        let lines = (0..count).map(|n| format!("    v{n} = {n}\n"));
        let takes: Vec<String> = (0..16).map(|n| format!("a{n}")).collect();
        let takes = takes.join(", ");
        let source = format!(
            "def main():\n{}    return {call} + v7\ndef f({takes}):\n    return a15 + 1\n",
            lines.collect::<String>()
        );
        if compile(&source).is_ok() {
            accepted += 1;
            assert_eq!(eval(&source, "[]"), Ok(Value::Int(15)), "{count}");
        }
    }
    assert!((1..100).contains(&accepted), "{accepted}");
    let long = |items: usize| {
        format!(
            "def main():\n    return [{}]\n",
            vec!["1"; items].join(", ")
        )
    };
    assert!(compile(&long(MAX_PROGRAM / 2 - 100)).is_ok());
    assert!(refused(&long(MAX_PROGRAM / 2)).1.contains("too long"));
    let calls = "def main(n):\n    if n == 0:\n        return 0\n    return main(n - 1)\n";
    assert_eq!(eval(calls, "[999]"), Ok(Value::Int(0)));
    assert!(fault(eval(calls, "[1000]")).1.contains("1000 calls"));
}

#[test]
fn fuel_and_memory_are_exact_limits() {
    let source = "def main(n):\n    xs = []\n    for i in range(n):\n        xs.append(i * i)\n    return sum(xs)\n";
    let program = compile(source).unwrap();
    let args = [Value::Int(1_000)];
    let ran = run(&program, &args, Limits::new(u64::MAX, u64::MAX)).unwrap();
    assert_eq!(ran.value, Value::Int(332_833_500));
    let with = |fuel, memory| run(&program, &args, Limits::new(fuel, memory));
    assert_eq!(with(ran.fuel, ran.memory).as_ref(), Ok(&ran));
    assert_eq!(with(ran.fuel - 1, ran.memory), Err(Stop::OutOfFuel));
    assert_eq!(with(ran.fuel, ran.memory - 1), Err(Stop::OutOfMemory));
    assert_eq!(with(0, 0), Err(Stop::OutOfFuel));
}

#[test]
fn a_fault_with_the_last_unit_is_still_a_fault() {
    // The last line costs more than there is, because of the part after the fault, so the engine goes step by step.
    // Meanwhile the new lists make a sweep necessary.
    let source = "
def main(n):
    xs = [0] * n
    if n: return xs[0] + len(range(9)) + (1 >> range(9)) + n ** 2 + n ** 2 + n ** 2
";
    let program = compile(source).unwrap();
    let free = FREE_CELLS as i64;
    for n in [100, free - 35, free - 28, free - 16, free - 6, free + 4] {
        let end = |fuel| run(&program, &[Value::Int(n)], Limits::new(fuel, 1 << 20));
        let (call, first) = (5 + 2, 1 + (16 + 1) + 1 + (16 + n as u64));
        let second = 1 + 1 + 1 + (16 + 9) + 1 + 1 + (16 + 9) + 1;
        let price = call + first + second;
        assert!(
            matches!(end(price), Err(Stop::Fault { line: 4, .. })),
            "{n}: {:?}",
            end(price)
        );
        assert_eq!(end(price - 1), Err(Stop::OutOfFuel), "{n}");
    }
}

#[test]
fn a_huge_request_costs_nothing_but_the_refusal() {
    for expression in [
        "range(9223372036854775807)",
        "[0] * 9223372036854775807",
        "[[0] * 1000] * 1000000000000",
        "range(-9, 9223372036854775807)",
    ] {
        // With 10 million fuel, the price alone stops it.
        assert_eq!(value(expression), Err(Stop::OutOfFuel), "{expression}");
        let source = format!("def main():\n    return {expression}\n");
        let ran = run(
            &compile(&source).unwrap(),
            &[],
            Limits::new(u64::MAX, 100_000),
        );
        assert_eq!(ran, Err(Stop::OutOfMemory), "{expression}");
    }
}

#[test]
fn garbage_does_not_use_up_the_memory() {
    let source = "
def main(turns):
    kept = []
    for i in range(turns):
        row = [i] * 1000
        if i % 100 == 0:
            kept.append(row)
    return [len(kept), sum(sum(row) for row in kept)]
";
    let program = compile(source).unwrap();
    let ran = run(
        &program,
        &[Value::Int(2_000)],
        Limits::new(u64::MAX, 200_000),
    )
    .unwrap();
    assert_eq!(ran.value, read("[20,19000000]"));
    assert!(ran.memory < 110_000, "{}", ran.memory);
}

#[test]
fn a_sweep_keeps_everything_in_use() {
    for (source, expected) in [
        // Only the name of the value that was given leads to the list.
        (
            "
def main():
    return first([7] * 70000)

def first(xs):
    return xs[0] + len(xs)
",
            "70007",
        ),
        // Only the last name does, from one turn to the next.
        (
            "
def main():
    s = 0
    i = 0
    while i < 30:
        i += 1
        if i > 1:
            s += xs[0]
        xs = [i] * 9000
    return s
",
            "435",
        ),
        // Only the unfinished expressions of three calls do.
        (
            "
def main():
    return [[1, 2], [3] + dust([4])] + [[5]] + dust([6])

def dust(xs):
    for i in range(10):
        ys = [xs] * 9000
    return [7] + ys[8999] + xs
",
            "[[1,2],[3,7,4,4],[5],7,6,6]",
        ),
        // Only the loops do, and the best item so far.
        (
            "
def main():
    s = 0
    for a, b in [[[1], [2]], [[3], [4]]]:
        for c in [a + b, b + a]:
            s = s * 10 + max(c + dust(x) for x in [c, a])[0] + a[0]
    return s

def dust(x):
    for i in range(10):
        ys = [i] * 9000
    return [x[0]]
",
            "2367",
        ),
    ] {
        assert_eq!(eval(source, "[]"), Ok(read(expected)), "{source}");
    }
}

#[test]
fn a_sweep_happens_at_exactly_its_count() {
    // Each turn makes one cell of garbage, so the most cells in use are one more than the count that is waited for:
    // twice the 4 cells that were kept, and the free ones.
    let source = "def main(n):\n    xs = []\n    for i in range(n):\n        xs.append(i)\n        xs.pop()\n";
    let most = |n| {
        let ran = run(
            &compile(source).unwrap(),
            &[Value::Int(n)],
            Limits::new(u64::MAX, 1 << 20),
        );
        ran.unwrap().memory
    };
    assert_eq!(most(100), 104);
    assert_eq!(most(4_000), 4_004);
    assert_eq!(most(300_000), 2 * 4 + FREE_CELLS + 1);
}

#[test]
fn a_list_that_lost_its_name_is_cleared_away_at_the_next_sweep() {
    // One list of 1,004 cells is in use at each sweep, so the next one comes after 2 * 1,004 + 4,096 cells. Each turn
    // makes 1,009, with the list that is repeated, so that is in the sixth turn. The name is the first of its function,
    // and of a function that is called again and again.
    let body = "    for i in range(100):\n        xs = [i] * 1000\n    return len(xs)\n";
    let own = format!("def main(xs):\n{body}");
    let called =
        format!("def main(xs):\n    for i in range(9): f(1)\n    return f(2)\ndef f(xs):\n{body}");
    for source in [own, called] {
        let args = [Value::Int(0)];
        let ran = run(
            &compile(&source).unwrap(),
            &args,
            Limits::new(u64::MAX, 1 << 20),
        )
        .unwrap();
        assert_eq!(
            (ran.value, ran.memory),
            (Value::Int(1_000), 1_004 + 6 * 1_009),
            "{source}"
        );
    }
}

#[test]
fn a_part_that_was_skipped_gave_nothing_a_value() {
    for test in [
        "c and y",
        "c == 0 or y",
        "y if c else 0",
        "0 if c == 0 else y",
        "1 < c < y",
        "[y for i in range(c)]",
        "[i for i in range(c) if y]",
        "any(y for i in range(c))",
        "not (c and y)",
    ] {
        for use_it in [
            format!("x = {test}"),
            format!("if {test}: pass"),
            format!("while c and ({test}): c = 0"),
        ] {
            let source = format!("def main(c):\n    if c: y = 5\n    {use_it}\n    return y\n");
            assert_eq!(eval(&source, "[2]"), Ok(Value::Int(5)), "{source}");
            assert_eq!(
                fault(eval(&source, "[0]")),
                (4, "y has no value yet".into()),
                "{source}"
            );
        }
    }
    // The same for a name that only some ways through the program give a value.
    for lines in [
        "if c: y = 1\nelse: x = 1",
        "if c: pass\nelif c == 0: x = 1\nelse: y = 1",
        "while c:\n    y = 1\n    c = 0",
        "for y in range(c): pass",
        "for i in range(3):\n    if c == 0: break\n    y = 1",
        "for i in range(3):\n    if c == 0: continue\n    y = 1",
    ] {
        let source = format!(
            "def main(c):\n    {}\n    return y\n",
            lines.replace('\n', "\n    ")
        );
        assert!(
            fault(eval(&source, "[0]")).1.contains("y has no value yet"),
            "{source}"
        );
    }
}

#[test]
fn lists_can_be_nested_to_an_exact_depth() {
    let source = |last: &str| {
        format!(
            "def main(n):\n    x = [1]\n    y = [1]\n    for i in range(n):\n        x = [x]\n        y = [y]\n    {last}\n"
        )
    };
    for (last, most) in [
        ("return x == y", 63),
        ("return x <= y", 63),
        ("return x in [y]", 63),
        ("return len(sorted([x, y]))", 62),
        ("return len(set([x, y]))", 62),
        ("return len(x)", 1_000),
        ("return [] == x", 1_000),
    ] {
        let end = |n: i64| eval(&source(last), &format!("[{n}]"));
        assert!(end(most).is_ok(), "{last} {most}");
        if most < 1_000 {
            assert!(
                fault(end(most + 1)).1.contains("more than 64 lists"),
                "{last}"
            );
        }
    }
    let given = eval(&source("return x"), "[63]").unwrap();
    assert_eq!(
        Json::from(&given),
        loads(&format!("{}1{}", "[".repeat(64), "]".repeat(64))).unwrap()
    );
    assert!(fault(eval(&source("return x"), "[64]"))
        .1
        .contains("more than 64 lists"));
}

#[test]
fn a_run_can_be_stopped_and_taken_in_parts() {
    let program = compile("def main():\n    while True: pass\n").unwrap();
    let mut asked = Vec::new();
    let mut poll = |used| {
        asked.push(used);
        asked.len() < 3
    };
    let limits = Limits {
        fuel: u64::MAX,
        memory: 0,
        poll: Some(&mut poll),
    };
    assert_eq!(run(&program, &[], limits), Err(Stop::Cancelled));
    assert_eq!(asked.len(), 3);
    assert!(asked.windows(2).all(|pair| pair[1] - pair[0] <= POLL + 10));

    let program =
        compile("def main(n):\n    s = 0\n    for i in range(n): s += i\n    return s\n").unwrap();
    let args = [Value::Int(10_000)];
    let whole = run(&program, &args, Limits::new(u64::MAX, 100)).unwrap();
    let mut machine = Machine::start(&program, &args, u64::MAX, 100).unwrap();
    let mut parts = 0;
    let ran: Ran = loop {
        parts += 1;
        let before = machine.used();
        if let Some(result) = machine.step(1_000) {
            break result.unwrap();
        }
        assert!(machine.used() - before <= 1_000);
    };
    assert_eq!(ran, whole);
    assert!(parts > 20);
    assert_eq!(machine.step(1_000), None);
}

#[test]
fn main_gets_as_many_values_as_it_takes() {
    let program = compile("def main(a, b):\n    return b\n").unwrap();
    assert_eq!(program.takes(), ["a", "b"]);
    let ran = run(&program, &[Value::Int(1)], Limits::new(1_000, 1_000));
    let (line, say) = fault(ran.map(|ran| ran.value));
    assert_eq!(
        (line, say.as_str()),
        (1, "main takes 2 values, and 1 are given")
    );
    let deep = (0..65).fold(Value::Int(1), |inner, _| vec![inner].into());
    let ran = run(&program, &[deep, Value::Int(1)], Limits::new(1_000, 1_000));
    assert!(fault(ran.map(|ran| ran.value))
        .1
        .contains("more than 64 lists"));
}

#[test]
fn a_program_can_move_between_threads_and_needs_little_stack() {
    fn can_move<T: Send>(value: T) -> T {
        value
    }
    let deep = format!("{}x{}", "f([".repeat(29), "])".repeat(29));
    let source = format!("def main(x):\n    return {deep}\ndef f(x):\n    return x[0]\n");
    let work = move || {
        let program = Program::from_json(&compile(&source).unwrap().to_json()).unwrap();
        let machine = Machine::start(&program, &[Value::Int(3)], 10_000, 1_000).unwrap();
        can_move(machine).step(10_000).unwrap().unwrap().value
    };
    // Half of what a thread gets by default, without optimization.
    let thread = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(work)
        .unwrap();
    assert_eq!(thread.join().unwrap(), Value::Int(3));
}

#[test]
fn values_and_json_match() {
    let value = read("[1,[-2,[]],9223372036854775807]");
    assert_eq!(
        dumps(&Json::from(&value), Layout::Compact).unwrap(),
        "[1,[-2,[]],9223372036854775807]"
    );
    let deep =
        |depth: usize| loads(&format!("{}{}", "[".repeat(depth), "]".repeat(depth))).unwrap();
    assert!(Value::try_from(&deep(64)).is_ok() && Value::try_from(&deep(65)).is_err());
    for wrong in [
        "true",
        "null",
        "1.0",
        "\"1\"",
        "{}",
        "[[null]]",
        "9223372036854775808",
    ] {
        assert!(Value::try_from(&loads(wrong).unwrap()).is_err(), "{wrong}");
    }
}

#[test]
fn the_stored_form_fits_into_a_line_of_a_feed() {
    use popperpad_core::json::Map;
    fn walk(json: &Json, depth: usize) -> usize {
        match json {
            Json::Array(items) => items
                .iter()
                .map(|item| walk(item, depth + 1))
                .max()
                .unwrap_or(depth),
            Json::Object(map) => Map::values(map)
                .map(|item| walk(item, depth + 1))
                .max()
                .unwrap_or(depth),
            Json::Int(_) => {
                assert!(
                    json.as_u64().is_some_and(|number| number < 1 << 53),
                    "{json:?}"
                );
                depth
            }
            _ => depth,
        }
    }
    let source = "def main():\n    return [-1, 9007199254740991, 9007199254740992, -9223372036854775807 - 1]\n";
    let program = compile(source).unwrap();
    assert_eq!(walk(&program.to_json(), 0), 4);
    assert_eq!(Program::from_json(&program.to_json()), Ok(program.clone()));
    let code = r#"["return","[","-x",1,9007199254740991,"9007199254740992","-","-x","9223372036854775807",1,"]"]"#;
    let stored =
        format!(r#"{{"functions":[{{"code":{code},"name":"main","takes":[]}}],"pocket":1}}"#);
    assert_eq!(
        dumps(&program.to_json(), Layout::Canonical).unwrap(),
        stored
    );
    // The same number in another spelling is another tree, and there is only one.
    for (wrong, right) in [
        ("\"9007199254740992\"", "9007199254740992"),
        ("9007199254740991", "\"9007199254740991\""),
    ] {
        let other = loads(&stored.replacen(wrong, right, 1)).unwrap();
        assert!(Program::from_json(&other).is_err(), "{right}");
    }
}

#[test]
fn a_text_can_be_read_back() {
    let source = "def main(xs):
    # comments go
    a, xs[0] = xs[1:], (1 if xs else 2)
    if not (a and (xs or 3)): return ((1, 2), -(-1), 2 ** -1, (2 ** 3) ** 4, 1 - (2 - 3), (1 < 2) == 3)
    elif (yes(xs)): pass
    else:
        if 1: assert 0, 'it\\'s \"so\"'
    for i, (n) in enumerate(xs): xs.append(sum(((x) for x in xs[::2] if (x if 1 else 2))))

def yes(xs):
    return max([x for x in xs])
"
    .replace("i, (n) in", "i, n in");
    let expected = "def main(xs):
    a, xs[0] = xs[1:], 1 if xs else 2
    if not (a and (xs or 3)):
        return [[1, 2], --1, 2 ** -1, (2 ** 3) ** 4, 1 - (2 - 3), (1 < 2) == 3]
    elif yes(xs):
        pass
    else:
        if 1:
            assert 0, \"it's \\\"so\\\"\"
    for i, n in enumerate(xs):
        xs.append(sum(x for x in xs[::2] if (x if 1 else 2)))


def yes(xs):
    return max(x for x in xs)
";
    let program = compile(&source).unwrap();
    assert_eq!(program.source(), expected);
    assert_eq!(compile(expected), Ok(program));
}

#[test]
fn long_lines_are_broken_where_a_line_may_go_on() {
    let source = "
def main(numbers, limit):
    table = [101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120, 121, 122]
    if (numbers[0] + numbers[1] * numbers[2] - numbers[3] * limit + table[4] * table[5] - table[6]) // 2 > limit:
        return [number * number + table[number % 22] for number in numbers if number % 2 == 1 and number < limit]
    assert max(table, numbers) == table, \"a text, (however [long] and full of \\\"signs\\\\, is never broken, because it is one line\"
";
    let expected = "def main(numbers, limit):
    table = [101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115,
            116, 117, 118, 119, 120, 121, 122]
    if (numbers[0] + numbers[1] * numbers[2] - numbers[3] * limit + table[4] * table[5]
            - table[6]) // 2 > limit:
        return [number * number + table[number % 22] for number in numbers
                if number % 2 == 1 and number < limit]
    assert max(table, numbers) == table, \"a text, (however [long] and full of \\\"signs\\\\, is never broken, because it is one line\"
";
    let program = compile(source).unwrap();
    assert_eq!(program.source(), expected);
    assert_eq!(compile(expected).unwrap().to_json(), program.to_json());
}

#[test]
fn the_longest_text_of_a_stored_program_can_be_read_back() {
    let deep = |level: usize| {
        let lines = (1..level).map(|level| format!("{}if 1:\n", " ".repeat(level)));
        format!("def main():\n{}", lines.collect::<String>())
    };
    let space = " ".repeat(19);
    // Empty blocks as far to the right as possible, a list there, and a text of the longest names.
    let arms = format!("{space}elif 1: pass\n").repeat(6_800);
    let name = "n".repeat(40);
    for source in [
        format!("{}{space}if 1: pass\n{arms}", deep(19)),
        format!("{}{space}x = [{}]\n", deep(19), "1, ".repeat(32_000)),
        format!(
            "{}{space}{name} = 1\n{space}x = [{}]\n",
            deep(19),
            format!("{name}, ").repeat(1_500)
        ),
    ] {
        let program = compile(&source).unwrap();
        let text = program.source();
        assert!(
            text.lines().all(|line| line.len() <= 130),
            "every line was broken"
        );
        let again = compile(&text).unwrap();
        assert_eq!(again.to_json(), program.to_json());
        assert_eq!(Program::from_json(&program.to_json()), Ok(program));
    }
}

#[test]
fn the_manual_is_right() {
    use popperpad_pocket::price;
    let manual = include_str!("../../../docs/pocket.md");
    let source = manual
        .split("```python\n")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    assert_eq!(eval(source, "[[1, 2, 3], 6]"), Ok(Value::Int(1)));
    assert_eq!(
        fault(eval(source, "[[1, 2, 2], 5]")).1,
        "a number appears twice"
    );
    let row = |what: &str, price: u32| {
        let row = format!("{what} | {price} |");
        assert!(manual.contains(&row), "{row}");
    };
    row("each look for the next turn of a loop", price::STEP);
    row("`not`, a choice", price::OPERATION);
    row("| `//` and `%`", price::DIVISION);
    row("| `**`", price::POWER);
    row(
        "| opening a list to compare it, to sort it, to bring it in or to give it back",
        price::OPEN,
    );
    for text in [
        format!(
            "| {}, and {} for each name in it |",
            price::CALL,
            price::VARIABLE
        ),
        format!("| a new list | {}, and 1 for each item |", price::LIST),
        format!("for every {} items that move", price::MOVED),
        format!(
            "`mix` {}, `mulmod` {}, `isqrt` {}, `gcd` {} |",
            price::MIX,
            price::MULMOD,
            price::ROOT,
            price::GCD
        ),
        format!(
            "| {}, and {} for each binary digit of `b` |",
            price::MULMOD,
            2 * price::MULMOD
        ),
    ] {
        assert!(manual.contains(&text), "{text}");
    }
}

#[test]
fn a_sweep_below_waiting_calls_keeps_what_they_wait_with() {
    // Each call waits with lists of its own while deeper ones make garbage, return, and call again.
    let source = "
def main(depth):
    return down(depth, [7])

def down(n, given):
    if n == 0:
        return dust(given)
    mine = [n]
    first = sum([n] + down(n - 1, mine))
    second = sum([n] + down(n // 3, mine + given))
    return [mine[0], given[0], first % 1000 + second % 1000, sum(dust(mine))]

def dust(xs):
    for i in range(6):
        ys = [xs, i] * 900
    return [ys[0][0], len(ys)]
";
    fn dust(first: i64) -> Vec<i64> {
        vec![first, 1_800]
    }
    fn down(n: i64, given: i64) -> Vec<i64> {
        if n == 0 {
            return dust(given);
        }
        let first = n + down(n - 1, n).iter().sum::<i64>();
        let second = n + down(n / 3, n).iter().sum::<i64>();
        let sum = first % 1_000 + second % 1_000;
        vec![n, given, sum, dust(n).iter().sum()]
    }
    for depth in [1, 5, 12] {
        let expected = Value::from(down(depth, 7));
        assert_eq!(eval(source, &format!("[{depth}]")), Ok(expected), "{depth}");
    }
}
