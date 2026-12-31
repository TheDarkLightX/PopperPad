//! The programs that come with the language do what they say.

use popperpad_pocket::{compile, run, Limits, Program, Ran, Stop, Value, EXAMPLES};
use std::collections::BTreeSet;

fn program(name: &str) -> Program {
    let (_, source) = EXAMPLES.iter().find(|row| row.0 == name).unwrap();
    compile(source).unwrap_or_else(|refused| panic!("{name}: {refused}"))
}

fn play(name: &str, args: &[Value]) -> Result<Ran, Stop> {
    run(&program(name), args, Limits::new(1 << 32, 1 << 20))
}

fn told(result: Result<Ran, Stop>) -> String {
    match result {
        Err(Stop::Fault { say, .. }) => say,
        other => panic!("{other:?}"),
    }
}

fn numbers(value: &Value) -> Vec<i64> {
    value
        .as_list()
        .unwrap()
        .iter()
        .map(|item| item.as_int().unwrap())
        .collect()
}

/// Pairs that differ from seed to seed.
fn mix(n: u64) -> u64 {
    let bits = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb) >> 20
}

#[test]
fn all_can_be_sent_and_read() {
    for (name, _) in EXAMPLES {
        let program = program(name);
        assert_eq!(
            Program::from_json(&program.to_json()),
            Ok(program.clone()),
            "{name}"
        );
        assert_eq!(compile(&program.source()), Ok(program), "{name}");
    }
}

/// A text without its comments and empty lines, and with every number in ten digits.
fn bare(text: &str) -> Vec<String> {
    let ten = |line: &str| {
        let mut parts = line.split("0x");
        let mut out = parts.next().unwrap().to_owned();
        for part in parts {
            let end = part
                .find(|c: char| !c.is_ascii_hexdigit())
                .unwrap_or(part.len());
            out += &u64::from_str_radix(&part[..end], 16).unwrap().to_string();
            out += &part[end..];
        }
        out
    };
    let lines = text.lines().map(str::trim_end);
    lines
        .filter(|line| !line.is_empty() && !line.trim_start().starts_with('#'))
        .map(ten)
        .collect()
}

#[test]
fn a_program_reads_as_a_person_wrote_it() {
    for (name, text) in EXAMPLES {
        let sent = Program::from_json(&program(name).to_json()).unwrap();
        assert_eq!(bare(&sent.source()), bare(text), "{name}");
    }
}

fn is_prime(n: i64) -> bool {
    n > 1 && (2..).take_while(|d| d * d <= n).all(|d| n % d != 0)
}

#[test]
fn lemoine_checks_every_number_of_a_stretch() {
    let first = 10_001;
    let witness = |n: i64| (2..).find(|q| is_prime(*q) && is_prime(n - 2 * q)).unwrap();
    let answer: Vec<i64> = (0..200).map(|i| witness(first + 2 * i)).collect();
    let check = |answer: &[i64], first: i64, count: i64| {
        play(
            "lemoine",
            &[Value::from(answer), Value::Int(first), Value::Int(count)],
        )
    };
    let ran = check(&answer, first, 200).unwrap();
    assert_eq!(ran.value, Value::Int(200));
    assert!(ran.fuel < 2_000_000, "{}", ran.fuel);
    // One number that was skipped or faked spoils the stretch.
    assert_eq!(
        told(check(&answer[1..], first, 200)),
        "one q is needed for every number"
    );
    let mut faked = answer.clone();
    faked[117] = 4;
    assert_eq!(told(check(&faked, first, 200)), "q is not a prime number");
    faked[117] = (2..)
        .find(|q| is_prime(*q) && !is_prime(first + 234 - 2 * q))
        .unwrap();
    assert_eq!(
        told(check(&faked, first, 200)),
        "n - 2 * q is not a prime number"
    );
    assert!(told(check(&answer, first + 1, 200)).contains("begins with an odd number"));
}

#[test]
fn lemoine_is_not_fooled_by_numbers_that_look_prime() {
    let program = program("lemoine");
    let settles = |q: i64, n: i64| {
        let args = [vec![q].into(), Value::Int(n), Value::Int(1)];
        run(&program, &args, Limits::new(1 << 20, 1 << 10)).is_ok()
    };
    // Products of primes that pass the test for the first bases: up to 7, 13, 17 and 23.
    for liar in [
        3_215_031_751,
        3_474_749_660_383,
        341_550_071_728_321,
        3_825_123_056_546_413_051,
    ] {
        assert!(!settles(3, liar + 6), "{liar}");
    }
    for prime in [
        2_147_483_647,
        2_305_843_009_213_693_951,
        9_223_372_036_854_775_783,
    ] {
        assert!(settles(3, prime + 6), "{prime}");
    }
    for n in 7..150 {
        for q in 0..60 {
            let right = n % 2 == 1 && is_prime(q) && is_prime(n - 2 * q);
            assert_eq!(settles(q, n), right, "{n} {q}");
        }
    }
}

#[test]
fn the_colouring_is_right_and_uses_few_colours() {
    let colour = |n: i64, edges: &[(i64, i64)]| {
        let list: Vec<Value> = edges.iter().map(|(a, b)| vec![*a, *b].into()).collect();
        let colours = numbers(
            &play("colouring", &[Value::Int(n), Value::List(list)])
                .unwrap()
                .value,
        );
        assert_eq!(colours.len() as i64, n);
        for (a, b) in edges {
            assert_ne!(colours[*a as usize], colours[*b as usize], "{a} {b}");
        }
        colours.into_iter().collect::<BTreeSet<_>>().len()
    };
    let ring = |n: i64| (0..n).map(|i| (i, (i + 1) % n)).collect::<Vec<_>>();
    assert_eq!(colour(8, &ring(8)), 2);
    assert_eq!(colour(9, &ring(9)), 3);
    let all: Vec<_> = (0..7).flat_map(|a| (0..a).map(move |b| (a, b))).collect();
    assert_eq!(colour(7, &all), 7);
    let mut petersen = ring(5);
    petersen.extend((0..5).flat_map(|i| [(i, i + 5), (5 + i, 5 + (i + 2) % 5)]));
    assert_eq!(colour(10, &petersen), 3);
    // Two sides without edges inside: always two colours.
    let sides: Vec<_> = (0..300)
        .map(|n| ((mix(n) % 20) as i64, 20 + (mix(n + 999) % 20) as i64))
        .collect();
    assert_eq!(colour(40, &sides), 2);
    assert_eq!(colour(3, &[]), 1);
}

#[test]
fn quiet_finds_the_best_known_energies() {
    let energy = |signs: &[i64]| {
        let shifted = |k: usize| {
            signs
                .iter()
                .zip(&signs[k..])
                .map(|(a, b)| a * b)
                .sum::<i64>()
        };
        (1..signs.len()).map(|k| shifted(k).pow(2)).sum::<i64>()
    };
    // Proven for these lengths: 5, 7, 11 and 13 have Barker sequences.
    for (n, best) in [(5, 2), (7, 3), (11, 5), (13, 6), (14, 19)] {
        let ran = play("quiet", &[Value::Int(n), Value::Int(1), Value::Int(100)]).unwrap();
        let [least, signs] = ran.value.as_list().unwrap() else {
            panic!("two values");
        };
        let signs = numbers(signs);
        assert_eq!(
            (signs.len() as i64, energy(&signs)),
            (n, best),
            "length {n}"
        );
        assert_eq!(least.as_int(), Some(best));
        assert!(signs.iter().all(|sign| sign.abs() == 1));
    }
}

#[test]
fn the_network_checker_agrees_with_trying_every_input() {
    let list = |network: &[(i64, i64)]| {
        Value::List(network.iter().map(|(a, b)| vec![*a, *b].into()).collect())
    };
    let check = |n: i64, network: &[(i64, i64)]| play("network", &[Value::Int(n), list(network)]);
    let sorts = |n: i64, network: &[(i64, i64)]| {
        (0..1_u32 << n).all(|row| {
            let mut wires: Vec<u32> = (0..n).map(|wire| row >> wire & 1).collect();
            for (a, b) in network {
                if wires[*a as usize] > wires[*b as usize] {
                    wires.swap(*a as usize, *b as usize);
                }
            }
            wires.is_sorted()
        })
    };
    // Batcher's networks, whose sizes are known.
    let batcher = |n: i64| {
        let mut out = Vec::new();
        let mut p = 1;
        while p < n {
            let mut k = p;
            while k >= 1 {
                for j in (k % p..n - k).step_by(2 * k as usize) {
                    for i in 0..k.min(n - j - k) {
                        if (i + j) / (2 * p) == (i + j + k) / (2 * p) {
                            out.push((i + j, i + j + k));
                        }
                    }
                }
                k /= 2;
            }
            p *= 2;
        }
        out
    };
    for (n, size) in [(2, 1), (4, 5), (5, 9), (8, 19), (16, 63)] {
        let network = batcher(n);
        assert_eq!(check(n, &network).unwrap().value, Value::Int(size));
        for at in 0..network.len() {
            let mut less = network.clone();
            less.remove(at);
            assert_eq!(
                check(n, &less).is_ok(),
                n < 16 && sorts(n, &less),
                "{n} without {at}"
            );
        }
    }
    let mut both = [0, 0];
    for seed in 0..300 {
        let n = 3 + (mix(seed) % 4) as i64;
        let length = 3 + mix(seed + 7_000) % 24;
        let pair = |i: u64| {
            let a = (mix(seed * 1_000 + i) % (n as u64 - 1)) as i64;
            (
                a,
                a + 1 + (mix(seed * 3_000 + i) % (n - 1 - a) as u64) as i64,
            )
        };
        let network: Vec<_> = (0..length).map(pair).collect();
        let right = sorts(n, &network);
        both[usize::from(right)] += 1;
        assert_eq!(check(n, &network).is_ok(), right, "{n} {network:?}");
    }
    assert!(both.iter().all(|count| *count > 20), "{both:?}");
    assert!(told(check(4, &[(1, 0)])).contains("the upper one first"));
    assert!(told(check(17, &[])).contains("between 2 and 16"));
}
