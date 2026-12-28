//! How many units of fuel the engine burns in a second, for loops of different kinds:
//! `cargo run --release -p popperpad-pocket --example pocket_speed`
//!
//! A price is fair when a unit takes about as long everywhere. The rows at the end are the most time a unit can take.

// A benchmark reads a clock. The engine never does.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use popperpad_pocket::{compile, run, Limits, Value};
use std::time::Instant;

const PROGRAMS: [(&str, &str); 35] = [
    ("count in while", "def main():\n    i = 0\n    while i < 30000000: i += 1\n    return i"),
    ("sum a range", "def main():\n    s = 0\n    for i in range(30000000): s += i\n    return s"),
    ("arithmetic", "def main():\n    s = 1\n    for i in range(10000000):\n        s = s * 31 + i & 0xffffffff\n        if s > 5: s -= 3\n    return s"),
    ("divisions", "def main():\n    s = 0\n    for i in range(1, 10000000): s += 1000000007 % i + i // 7\n    return s"),
    ("read a list", "def main():\n    xs = range(1000)\n    s = 0\n    for r in range(10000):\n        for i in range(1000): s += xs[i]\n    return s"),
    ("over a list", "def main():\n    xs = range(1000)\n    s = 0\n    for r in range(20000):\n        for x in xs: s += x\n    return s"),
    ("sieve", "def main():\n    n = 5000000\n    s = [1] * n\n    for p in range(2, isqrt(n) + 1):\n        if s[p]:\n            for q in range(p * p, n, p): s[q] = 0\n    return sum(s)"),
    ("fold", "def main():\n    return sum(x * x for x in range(3000000) if x % 3)"),
    ("matrix", "def main():\n    n = 100\n    a = [[i * j % 7 for j in range(n)] for i in range(n)]\n    c = [[sum(a[i][k] * a[k][j] for k in range(n)) for j in range(n)] for i in range(n)]\n    return c[3][4]"),
    ("calls", "def main():\n    return fib(30)\ndef fib(n):\n    if n < 2: return n\n    return fib(n - 1) + fib(n - 2)"),
    ("short lists", "def main():\n    s = 0\n    for i in range(2000000):\n        p = [i, i + 1]\n        s += p[1]\n    return s"),
    ("pairs", "def main():\n    s = 0\n    ps = [[i, i + 1] for i in range(1000)]\n    for r in range(3000):\n        for a, b in ps: s += a * b\n    return s"),
    ("push and pop", "def main():\n    xs = []\n    for i in range(5000000):\n        xs.append(i)\n        if len(xs) > 50: xs.pop()\n    return len(xs)"),
    ("sort numbers", "def main():\n    xs = [mix(i) for i in range(1000000)]\n    return sorted(xs)[0]"),
    ("sort pairs", "def main():\n    xs = [[mix(i) % 1000, i] for i in range(200000)]\n    return sorted(xs)[0][1]"),
    ("bit tricks", "def main():\n    s = 0\n    for i in range(10000000): s ^= (i << 3 | i >> 5) & ~i\n    return s"),
    ("powers mod m", "def main():\n    s = 0\n    for i in range(20000): s ^= pow(i, 4611686018427387847, 9223372036854775783)\n    return s"),
    ("gcd", "def main():\n    s = 0\n    for i in range(1000000): s += gcd(i * 7919, 7540113804746346429)\n    return s"),
    ("isqrt and mix", "def main():\n    s = 0\n    for i in range(3000000): s ^= isqrt(mix(i))\n    return s"),
    ("far reads", "def main():\n    n = 16000000\n    xs = [1] * n\n    s = 0\n    x = 12345\n    for i in range(5000000):\n        x = x * 1103515245 + 12345 & 0x7fffffff\n        s += xs[x % n]\n    return s"),
    ("large lists", "def main():\n    s = 0\n    for i in range(300): s += len([i] * 1000000)\n    return s"),
    ("far lists", "def main():\n    n = 2000000\n    xs = [[i] for i in range(n)]\n    s = 0\n    x = 12345\n    for i in range(3000000):\n        x = x * 1103515245 + 12345 & 0x7fffffff\n        s += xs[x % n][0]\n    return s"),
    ("far compares", "def main():\n    n = 1000000\n    xs = [[i] for i in range(n)]\n    s = 0\n    x = 12345\n    for i in range(3000000):\n        x = x * 1103515245 + 12345 & 0x7fffffff\n        s += xs[x % n] < xs[i % n]\n    return s"),
    ("far chain", "def main():\n    return chain(2 ** 21)\ndef chain(n):\n    xs = [[] for i in range(n)]\n    at = 0\n    for i in range(n):\n        to = (at * 5 + 12345) % n\n        xs[at].append(xs[to])\n        at = to\n    x = xs[0]\n    for i in range(20000000): x = x[0]\n    return len(x)"),
    ("near chain", "def main():\n    return chain(2 ** 15)\ndef chain(n):\n    xs = [[] for i in range(n)]\n    at = 0\n    for i in range(n):\n        to = (at * 5 + 12345) % n\n        xs[at].append(xs[to])\n        at = to\n    x = xs[0]\n    for i in range(20000000): x = x[0]\n    return len(x)"),
    ("queue", "def main():\n    xs = range(10000)\n    for i in range(200000): xs.append(xs.pop(0))\n    return xs[0]"),
    ("search", "def main():\n    xs = range(10000)\n    s = 0\n    for i in range(10000): s += i in xs\n    return s"),
    ("join", "def main():\n    s = 0\n    a = range(1000)\n    for i in range(50000): s += len(a + a)\n    return s"),
    ("slices", "def main():\n    s = 0\n    a = range(1000)\n    for i in range(500000): s += len(a[i % 900:][:9])\n    return s"),
    ("zip", "def main():\n    s = 0\n    a = range(1000)\n    for i in range(1000):\n        for x, y in zip(a, a): s += x * y\n    return s"),
    ("set", "def main():\n    s = 0\n    a = [mix(i) % 500 for i in range(1000)]\n    for i in range(2000): s += len(set(a))\n    return s"),
    ("sum and max", "def main():\n    s = 0\n    a = range(1000)\n    for i in range(50000): s += sum(a) + max(a)\n    return s"),
    ("shuffled places", "def main():\n    n = 1000000\n    p = sorted([[mix(i), i] for i in range(n)])\n    s = 0\n    for r in range(3):\n        for a, b in p: s += b\n    return s"),
    ("mulmod", "def main():\n    x = 3\n    for i in range(5000000): x = mulmod(x, x, 9223372036854775783)\n    return x"),
    ("many live lists", "def main():\n    xs = [[i] for i in range(1000000)]\n    for r in range(3000000): y = [r]\n    return len(xs)"),
];

/// Seconds this thread had a processor to itself, so that other programs on the computer count as little as possible.
/// Where the system does not tell, seconds of the clock.
fn seconds(since: Instant) -> f64 {
    let told = std::fs::read_to_string("/proc/thread-self/schedstat");
    let spent = told
        .ok()
        .and_then(|text| text.split(' ').next()?.parse::<f64>().ok());
    spent.map_or_else(
        || since.elapsed().as_secs_f64(),
        |nanoseconds| nanoseconds / 1e9,
    )
}

fn main() {
    let since = Instant::now();
    let only = std::env::args().nth(1).unwrap_or_default();
    println!(
        "{:<16} {:>12} {:>9} {:>10} {:>9}",
        "program", "fuel", "ms", "fuel/us", "ns/fuel"
    );
    for (name, source) in PROGRAMS.iter().filter(|row| row.0.contains(&only)) {
        let program = compile(source).unwrap_or_else(|refused| panic!("{name}: {refused}"));
        let mut best = f64::MAX;
        let mut fuel = 0;
        for _ in 0..3 {
            let start = seconds(since);
            let ran = run(&program, &[], Limits::new(u64::MAX, 1 << 26))
                .unwrap_or_else(|stop| panic!("{name}: {stop}"));
            best = best.min(seconds(since) - start);
            fuel = ran.fuel;
            assert!(matches!(ran.value, Value::Int(_)));
        }
        let rate = fuel as f64 / best;
        println!(
            "{name:<16} {fuel:>12} {:>9.1} {:>10.0} {:>9.2}",
            best * 1e3,
            rate / 1e6,
            1e9 / rate
        );
    }
}
