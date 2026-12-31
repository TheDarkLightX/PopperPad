//! Programs with the results, fuel, memory and stored forms they had when the language was fixed. Others have published
//! results that rest on them. If this fails, the language changed: raise `VERSION`, or undo the change.

mod random;

use popperpad_core::canonical::stable_sha256;
use popperpad_core::json::{dumps, loads, Layout};
use popperpad_core::{object, Json};
use popperpad_pocket::{compile, run, Limits, Program, Stop, Value, EXAMPLES};

const FUEL: u64 = 200_000;
const MEMORY: u64 = 100_000;

/// Every price at least once, small enough to work out by hand.
const PROGRAMS: [(&str, &str); 48] = [
    ("nothing", "pass"),
    ("copy", "x = 1\ny = x\nx = x"),
    ("sum", "return 1 + 2 - 3"),
    ("division", "x = 17\nreturn x // 5 + x % 5"),
    ("power", "x = 3\nreturn x ** 5"),
    ("bits", "x = 12\nreturn (x & 10 | 3 ^ 5) << 2 >> 1"),
    ("signs", "x = 5\nreturn [-x, ~x, not x]"),
    ("order", "x = 5\nreturn 1 < x <= 5 != 7"),
    ("and or", "x = 5\ny = 0\nreturn [x and y, x or y, y and x, y or x]"),
    ("choice", "x = 5\nreturn 1 if x > 3 else 2"),
    ("if", "x = 5\nif x == 1: return 1\nelif x == 2: return 2\nelif x == 5: return 3\nelse: return 4"),
    ("while", "i = 0\nwhile i < 10: i += 1\nreturn i"),
    ("range", "s = 0\nfor i in range(10): s += i\nreturn s"),
    ("range with step", "s = 0\nfor i in range(10, 0, -3): s += i\nreturn s"),
    ("over a list", "s = 0\nfor x in [5, 6, 7]: s += x\nreturn s"),
    ("over pairs", "s = 0\nfor a, b in [[5, 6], [7, 8]]: s += a * b\nreturn s"),
    ("over triples", "s = 0\nfor a, b, c in [[5, 6, 1], [7, 8, 2]]: s += a * b * c\nreturn s"),
    ("break and continue", "s = 0\nfor i in range(9):\n    if i % 2: continue\n    if i > 6: break\n    s += i\nreturn s"),
    ("items", "xs = [1, 2, 3]\nxs[0] = xs[1]\nxs[2] += xs[-1]\nreturn xs"),
    ("slices", "xs = range(9)\nreturn [xs[2:5], xs[::3], xs[::-1], xs[7:]]"),
    ("join and repeat", "xs = [1, 2]\nxs += [3]\nreturn xs + xs * 3"),
    ("several names", "a, b = 1, 2\na, b = b, a\nc, d, e = [a, b, 3]\nreturn [a, b, c, d, e]"),
    ("compare lists", "a = [1, [2, 3]]\nb = [1, [2, 4]]\nreturn [a == b, a < b, a == a, [2, 3] in a, 7 not in b]"),
    ("list of loops", "return [x * y for x in range(3) for y in range(3) if x < y]"),
    ("sum of a loop", "return sum(x * x for x in range(10))"),
    ("least of a loop", "return [min(x % 5 for x in range(3, 9)), max(x % 5 for x in range(3, 9))]"),
    ("any and all", "return [any(x > 3 for x in range(9)), all(x < 3 for x in range(9)), any([0, 1]), all([0, 1])]"),
    ("numbers", "return [abs(-3), min(3, 1, 2), max(3, 1), gcd(84, 36), isqrt(80), popcount(255), bit_length(8), mix(1)]"),
    ("modular", "return [pow(3, 200, 1000007), mulmod(1234567890123, 9876543210987, 1000000007), divmod(17, 5)]"),
    ("conversions", "return [int(5), bool([1]), list((1, 2)), len([1, 2])]"),
    ("whole lists", "xs = [3, 1, 2, 3]\nreturn [sum(xs), min(xs), max(xs), sorted(xs), set(xs), reversed(xs)]"),
    ("sort lists", "return sorted([[2, 1], [1, 5], [1, 2, 3], [], [1, 2]])"),
    ("pairs", "return [enumerate([7, 8]), zip([1, 2], [3, 4], [5, 6])]"),
    ("change a list", "xs = [3, 1]\nxs.append(2)\nxs.sort()\nxs.reverse()\nxs.insert(1, 9)\nxs.extend([4, 5])\nreturn xs"),
    ("take from a list", "xs = range(20)\na = xs.pop()\nb = xs.pop(0)\nc = xs.index(7)\nd = xs.count(7)\nxs.clear()\nreturn [a, b, c, d, xs]"),
    ("assert", "assert 1 < 2, \"fine\"\nassert 2 < 1, \"two is more than one\""),
    ("division by zero", "x = 0\nreturn 5 // x"),
    ("too large", "x = 2 ** 62\nreturn x * 2"),
    ("no item", "xs = [1, 2]\nreturn xs[2]"),
    ("no value", "if 0: x = 1\nreturn x"),
    ("endless", "while True: pass"),
    ("too much memory", "return len([0] * 150000)"),
    ("garbage", "for i in range(100): xs = [i] * 1000\nreturn xs[5]"),
    ("large numbers", "return [9223372036854775807, -9223372036854775807 - 1, 9007199254740992]"),
    ("shared lists", "xs = [[0] * 2] * 2\nxs[0][1] = 5\nreturn xs"),
    ("list in itself", "xs = [0]\nxs[0] = xs\nreturn xs"),
    ("stop at the last unit", "for i in range(100000): pass"),
    ("long sort", "xs = [mix(i) % 1000 for i in range(1000)]\nreturn [sorted(xs)[500], len(set(xs))]"),
];

fn list(text: &str) -> Vec<Value> {
    Value::try_from(&loads(text).unwrap())
        .unwrap()
        .as_list()
        .unwrap()
        .to_vec()
}

/// Name, source and values for `main`.
fn cases() -> Vec<(String, String, Vec<Value>)> {
    let mut cases = Vec::new();
    for (name, body) in PROGRAMS {
        let source = format!("def main():\n    {}\n", body.replace('\n', "\n    "));
        cases.push((name.to_owned(), source, Vec::new()));
    }
    let calls = "def main(n):\n    return fib(n) + idle(1, 2)\n\ndef fib(n):\n    if n < 2:\n        return n\n    \
                 return fib(n - 1) + fib(n - 2)\n\ndef idle(a, b):\n    c = 1\n    d = 2\n";
    cases.push(("calls".into(), calls.into(), list("[12]")));
    for (name, args) in [
        ("lemoine", "[[3, 3, 2, 2], 11, 4]"),
        ("lemoine", "[[3, 3, 2, 4], 11, 4]"),
        (
            "colouring",
            "[6, [[0, 1], [1, 2], [2, 3], [3, 4], [4, 0], [5, 0], [5, 1], [5, 2]]]",
        ),
        ("quiet", "[13, 1, 5]"),
        ("network", "[4, [[0, 1], [2, 3], [0, 2], [1, 3], [1, 2]]]"),
        ("network", "[4, [[0, 1], [2, 3], [0, 2], [1, 3]]]"),
    ] {
        let source = EXAMPLES.iter().find(|row| row.0 == name).unwrap().1;
        cases.push((format!("{name} {args}"), source.into(), list(args)));
    }
    for seed in 0..60 {
        let (source, args) = random::program(&mut random::Random(77_000 + seed));
        if compile(&source).is_ok() {
            cases.push((format!("random {seed}"), source, args));
        }
    }
    cases
}

fn measured() -> Json {
    let cases = cases().into_iter().map(|(name, source, args)| {
        let program = compile(&source).unwrap_or_else(|refused| panic!("{name}: {refused}"));
        let end = match run(&program, &args, Limits::new(FUEL, MEMORY)) {
            Ok(ran) => object! {"value" => Json::from(&ran.value), "fuel" => ran.fuel, "memory" => ran.memory},
            Err(Stop::Fault { line, say }) => object! {"line" => line, "say" => say},
            Err(stop) => object! {"stop" => stop.to_string()},
        };
        let args = Json::from(&Value::List(args));
        let stored = stable_sha256(&program.to_json()).unwrap();
        object! {"name" => name, "source" => source, "args" => args, "stored" => stored, "end" => end}
    });
    Json::Array(cases.collect())
}

/// The recorded cases, without help from the generator of random programs.
#[test]
fn results_prices_and_stored_forms_are_as_published() {
    let vectors = loads(include_str!("vectors.json")).unwrap();
    let vectors = vectors.as_array().unwrap();
    assert!(vectors.len() > 100);
    for vector in vectors {
        let text = |name: &str| vector.get(name).unwrap().as_str().unwrap();
        let name = text("name");
        let program = compile(text("source")).unwrap();
        let tree = program.to_json();
        assert_eq!(stable_sha256(&tree).unwrap(), text("stored"), "{name}");
        let args = Value::try_from(vector.get("args").unwrap()).unwrap();
        // A program that came from somewhere else runs the same, except that its lines are those of the printed text.
        for program in [&program, &Program::from_json(&tree).unwrap()] {
            let end = vector.get("end").unwrap();
            match run(program, args.as_list().unwrap(), Limits::new(FUEL, MEMORY)) {
                Ok(ran) => {
                    assert_eq!(Some(&Json::from(&ran.value)), end.get("value"), "{name}");
                    assert_eq!(Some(&Json::from(ran.fuel)), end.get("fuel"), "{name}: fuel");
                    assert_eq!(
                        Some(&Json::from(ran.memory)),
                        end.get("memory"),
                        "{name}: memory"
                    );
                }
                Err(Stop::Fault { say, .. }) => {
                    assert_eq!(end.get("say").unwrap().as_str(), Some(&*say), "{name}")
                }
                Err(stop) => assert_eq!(
                    end.get("stop").unwrap().as_str(),
                    Some(&*stop.to_string()),
                    "{name}"
                ),
            }
        }
    }
}

/// Prints what `vectors.json` would be for the language as it is now:
/// `cargo test -p popperpad-pocket --test vectors -- --ignored --nocapture`
#[test]
#[ignore = "prints new vectors"]
fn print_vectors() {
    let Json::Array(cases) = measured() else {
        unreachable!()
    };
    let lines: Vec<String> = cases
        .iter()
        .map(|case| dumps(case, Layout::Compact).unwrap())
        .collect();
    println!("[\n{}\n]", lines.join(",\n"));
}
