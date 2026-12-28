//! How long a unit of fuel can take. These are the slowest programs we know how to write.

// A measurement reads a clock. The engine never does.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use popperpad_pocket::{compile, run, Limits, Stop};
use std::time::Instant;

/// `x`, `x[0]`, `x[0][0]` and so on.
fn deep(inner: &str, times: usize) -> String {
    format!("{inner}{}", "[0]".repeat(times))
}

/// `xs[xs[...x...]]`
fn places(times: usize) -> String {
    format!("{}x{}", "xs[".repeat(times), "]".repeat(times))
}

/// `n` lists that hold each other in a scattered circle, `a` is one of them.
fn circle(n: usize, extra: &str) -> String {
    format!(
        "    n = {n}\n    xs = [[0]{extra} for i in range(n)]\n    x = 0\n    for i in range(n):\n        \
         y = (x * 1664521 + 12347) % n\n        xs[x][0] = xs[y]\n        x = y\n    a = xs[0]\n    xs = 0\n"
    )
}

fn programs() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add =
        |name: &str, body: String| out.push((name.to_owned(), format!("def main():\n{body}")));
    add("count", "    i = 0\n    while True: i += 1\n".into());
    for n in [1024, 2048, 4096, 5184] {
        add(
            &format!("circle of {n}"),
            format!("{}    while True: a = {}\n", circle(n, ""), deep("a", 55)),
        );
    }
    add(
        "circle, turns",
        format!("{}    while True: a = a[0]\n", circle(4096, "")),
    );
    add("circle, branches", format!("{}    s = 0\n    while True:\n        a = a[0][0][0][0]\n        if a in [0]: s += 1\n", circle(2304, "")));
    // Lists whose room is larger than what is counted.
    add("wide circle", format!(
        "    n = 2304\n    xs = [0] * n\n    for i in range(n):\n        x = [0] * 14\n        x.append(0)\n        while len(x) > 1: x.pop()\n        xs[i] = x\n    x = 0\n    for i in range(n):\n        y = (x * 1664521 + 12347) % n\n        xs[x][0] = xs[y]\n        x = y\n    a = xs[0]\n    xs = 0\n    while True: a = {}\n", deep("a", 55)));
    add("one long list", format!("    n = 16384\n    xs = [(i * 2862933 + 12345) % n for i in range(n)]\n    x = 0\n    while True: x = {}\n", places(55)));
    add("longest list", format!("    n = 32000\n    xs = [0] * n\n    x = 0\n    for i in range(16384):\n        y = (x * 2862933 + 12345) % 16384\n        xs[x + 13] = y + 13\n        x = y\n    x = 13\n    while True: x = {}\n", places(55)));
    // Lists that are compared.
    let pairs = "    n = 2000\n    xs = [[i, i] for i in range(n)]\n    ys = [0] * n\n    for i in range(n): ys[i] = xs[(i * 777) % n]\n";
    add(
        "in",
        format!("{pairs}    v = [1, 0]\n    while True: x = v in ys\n"),
    );
    add(
        "in, other length",
        format!("{pairs}    v = [1]\n    while True: x = v in ys\n"),
    );
    add("all", format!("{pairs}    while True: x = all(ys)\n"));
    add("max", format!("{pairs}    while True: x = max(ys)\n"));
    add(
        "count of",
        format!("{pairs}    v = [1, 0]\n    while True: x = ys.count(v)\n"),
    );
    // Sorting.
    add(
        "sort numbers",
        "    xs = [mix(i) for i in range(4000)]\n    while True:\n        ys = sorted(xs)\n".into(),
    );
    add(
        "sort few",
        "    xs = [mix(i) for i in range(20)]\n    while True:\n        ys = sorted(xs)\n".into(),
    );
    add("sort short lists", "    n = 1800\n    xs = [[mix(i)] for i in range(n)]\n    while True:\n        ys = sorted(xs)\n".into());
    add("sort pairs", "    n = 1500\n    xs = [[mix(i) % 9, mix(-i)] for i in range(n)]\n    while True:\n        ys = sorted(xs)\n".into());
    add(
        "sort long equal lists",
        "    xs = [[0] * 700 + [mix(i)] for i in range(20)]\n    while True: ys = sorted(xs)\n"
            .into(),
    );
    add("sort down", "    xs = [[0] * 700 + [mix(i)] for i in range(17)]\n    while True:\n        xs.sort()\n        xs.append(xs.pop(0))\n        xs.append(xs.pop(1))\n".into());
    add(
        "sort numbers and a list",
        "    xs = [mix(i) for i in range(4000)] + [[]]\n    while True: ys = sorted(xs)\n".into(),
    );
    add("sort nested", "    n = 400\n    xs = [[[[[mix(i)]]]] for i in range(n)]\n    while True: ys = sorted(xs)\n".into());
    add(
        "set",
        "    xs = [mix(i) % 500 for i in range(8000)]\n    while True: ys = set(xs)\n".into(),
    );
    add(
        "set of lists",
        "    xs = [[mix(i) % 500] for i in range(1800)]\n    while True: ys = set(xs)\n".into(),
    );
    // Moving and making.
    add(
        "insert",
        "    xs = [0] * 30000\n    while True: xs.insert(0, xs.pop())\n".into(),
    );
    add(
        "insert short",
        "    xs = [0] * 3\n    while True: xs.insert(0, xs.pop())\n".into(),
    );
    add("long lists", "    while True: xs = [0] * 9000\n".into());
    add(
        "empty lists",
        "    while True: x = [[], [], [], [], [], [], [], [], [], [], [], [], [], [], [], []]\n"
            .into(),
    );
    add(
        "lists of 17",
        "    x = [0] * 17\n    while True: y = [x + [], x + [], x + [], x + [], x + [], x + []]\n"
            .into(),
    );
    add(
        "empty slices",
        "    x = [0]\n    while True: y = x[1:]\n".into(),
    );
    add(
        "grow",
        "    while True:\n        xs = []\n        for i in range(8000): xs.append(i)\n".into(),
    );
    add(
        "clear",
        "    xs = []\n    while True:\n        xs.append(1)\n        xs.clear()\n".into(),
    );
    add(
        "zip",
        "    x = range(900)\n    while True: y = zip(x, x)\n".into(),
    );
    add(
        "enumerate",
        "    x = range(900)\n    while True: y = enumerate(x)\n".into(),
    );
    add(
        "much kept",
        format!("{}    while True: y = [a]\n", circle(2200, "")),
    );
    // Arithmetic.
    add(
        "gcd",
        format!(
            "    a = 7540113804746346429\n    b = 4660046610375530309\n    while True: x = {}\n",
            vec!["gcd(a, b)"; 12].join(" ^ ")
        ),
    );
    add("gcd of any", format!("    a = 7540113804746346429\n    b = 4660046610375530309\n    while True:\n        a = mix(a)\n        x = {}\n", vec!["gcd(a, b)"; 12].join(" ^ ")));
    add(
        "division",
        format!(
            "    a = 7540113804746346429\n    b = 3\n    while True: x = {}\n",
            vec!["a // b"; 40].join(" ^ ")
        ),
    );
    add(
        "rest",
        format!(
            "    a = 7540113804746346429\n    b = 4660046610375\n    while True: x = {}\n",
            vec!["a % b"; 40].join(" ^ ")
        ),
    );
    add("mulmod", format!("    a = 7540113804746346429\n    b = 4660046610375530309\n    m = 9223372036854775783\n    while True: a = {}\n", (0..40).fold("a".to_owned(), |x, _| format!("mulmod({x}, b, m)"))));
    add("pow of three", "    a = 7540113804746346429\n    m = 9223372036854775783\n    while True: a = pow(a, 9223372036854775807, m)\n".into());
    add(
        "power",
        format!(
            "    a = 3\n    b = 39\n    while True: x = {}\n",
            vec!["a ** b"; 40].join(" ^ ")
        ),
    );
    add(
        "isqrt",
        format!(
            "    a = 7540113804746346429\n    while True: x = {}\n",
            vec!["isqrt(a)"; 40].join(" ^ ")
        ),
    );
    // Ways that nobody can foresee.
    add("wild branches", "    i = 0\n    s = 0\n    while True:\n        i += 1\n        x = mix(i)\n        while x:\n            if x & 1: s += 1\n            x >>= 1\n".into());
    add("wild choices", "    xs = [mix(i) & 1 for i in range(4096)]\n    s = 0\n    while True:\n        for x in xs: s += x and 1 or 0\n".into());
    // Steps in a sequence that never repeats.
    let mut random = 1_u64;
    let mut steps = String::new();
    for _ in 0..2_600 {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        steps += [
            "        a = b + c\n",
            "        b = a & 7\n",
            "        c = a ^ b\n",
            "        a = a | 1\n",
            "        b = c - a\n",
            "        c = x[1]\n",
            "        x[0] = b\n",
            "        a = b\n",
            "        b = ~a\n",
            "        c = -b\n",
        ][(random >> 40) as usize % 10];
    }
    add(
        "long way",
        format!("    a = b = c = 1\n    x = [1, 2]\n    while True:\n{steps}")
            .replace("a = b = c = 1", "a, b, c = 1, 1, 1"),
    );
    // Calls.
    let mut call = |name: &str, body: &str| out.push((name.to_owned(), body.to_owned()));
    call(
        "calls",
        "def main():\n    while True: f()\ndef f():\n    return 0\n",
    );
    call(
        "deep calls",
        "def main():\n    while True: f(990)\ndef f(n):\n    if n: f(n - 1)\n",
    );
    let wide = |inside: &str| {
        (0..8).fold(inside.to_owned(), |x, _| {
            format!("g(1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, {x})")
        })
    };
    call("wide calls", &format!("def main():\n    while True: f(990)\ndef f(n):\n    if n: return {}\n    return 0\ndef g(a, b, c, d, e, h, i, j, k, l, m, n, o, p, q, r):\n    return r\n", wide("f(n - 1)")));
    call("sweeps below deep calls", &format!("def main():\n    while True: f(990)\ndef f(n):\n    if n: return {}\n    while True: x = [0] * 1000\ndef g(a, b, c, d, e, h, i, j, k, l, m, n, o, p, q, r):\n    return r\n", wide("f(n - 1)")));
    call("sweeps, deep calls with lists", &format!("def main():\n    f(990, [])\ndef f(n, x):\n    if n: return {}\n    while True: y = [0] * 1000\ndef g(a, b, c, d, e, h, i, j, k, l, m, n, o, p, q, r):\n    return r\n", wide("f(n - 1, x)").replace("1, 1", "x, x")));
    out
}

/// Seconds this thread had a processor to itself, so that other programs count as little as possible.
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

/// As much memory as `popperpad-kernels` gives to a program that everybody has to run.
const CELLS: u64 = 1 << 15;
const FUEL: u64 = 20_000_000;

/// Nanoseconds for one unit of fuel, the best of three runs. The program has to use up all its fuel.
fn speed(name: &str, source: &str, memory: u64, since: Instant) -> f64 {
    let program = compile(source).unwrap_or_else(|refused| panic!("{name}: {refused}\n{source}"));
    let runs = (0..3).map(|_| {
        let start = seconds(since);
        let end = run(&program, &[], Limits::new(FUEL, memory));
        let spent = seconds(since) - start;
        assert_eq!(end, Err(Stop::OutOfFuel), "{name}");
        spent * 1e9 / FUEL as f64
    });
    runs.fold(f64::MAX, f64::min)
}

/// `cargo test --release -p popperpad-pocket --test worst -- --ignored --nocapture`
#[test]
#[ignore = "measures time: run it in release mode"]
fn no_known_program_makes_a_step_slow() {
    let since = Instant::now();
    let mut rows: Vec<(f64, String)> = programs()
        .into_iter()
        .map(|(name, source)| (speed(&name, &source, CELLS, since), name))
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (speed, name) in &rows {
        println!("{name:<32} {speed:7.2}");
    }
    // Why the limit is small: the same circle with as much memory as a search may have.
    let large = format!(
        "def main():\n{}    while True: a = {}\n",
        circle(131_072, ""),
        deep("a", 55)
    );
    println!(
        "{:<32} {:7.2}",
        "circle of 131072, more memory",
        speed("large", &large, 1 << 20, since)
    );
    // Measured on a core with 2 GHz: 12 to 16 for the slowest. Three times that is for slower and busy computers.
    let (slowest, name) = &rows[0];
    assert!(*slowest < 48.0, "{name}: {slowest}");
}
