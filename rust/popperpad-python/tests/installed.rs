//! Test the extension from the installed wheel against the actual Python
//! reference modules at the migration boundary. No worker or issuer runs.
#![forbid(unsafe_code)]

use popperpad_core::decisions::{MAX_PRICE, MAX_UNITS};
use popperpad_core::sha256_bytes;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyModule, PyTuple};
use std::path::PathBuf;

fn reference<'py>(py: Python<'py>, name: &str, digest: &str) -> PyResult<Bound<'py, PyModule>> {
    let module = py.import(name)?;
    let source: PathBuf = module.getattr("__file__")?.extract()?;
    assert_eq!(
        sha256_bytes(&std::fs::read(source)?),
        format!("sha256:{digest}"),
        "reference changed for {name}"
    );
    Ok(module)
}

fn service(py: Python<'_>, native: &Bound<'_, PyModule>) -> PyResult<()> {
    let board = reference(
        py,
        "popperpad.core.peer_board",
        "0c2860ebeb0e51321c5c9943c34af8c0eae244ff513db51c077c6a057d804e3e",
    )?;
    let old = board.getattr("service_effect")?;
    let current = native.getattr("service_effect")?;
    let flags = PyDict::new(py);
    let xs = [
        0,
        1,
        2,
        3,
        4,
        MAX_PRICE - 1,
        MAX_PRICE,
        MAX_PRICE + 1,
        MAX_UNITS - MAX_PRICE,
        MAX_UNITS - 1,
        MAX_UNITS,
        MAX_UNITS + 1,
    ];
    let mut seen = [0usize; 4];
    for mask in 0..8 {
        flags.set_item("original", mask & 4 != 0)?;
        flags.set_item("repeated", mask & 2 != 0)?;
        flags.set_item("verified", mask & 1 != 0)?;
        for credit in xs {
            for spent in xs {
                for price in xs {
                    let input = (credit, spent, price);
                    let expected = old.call(input, Some(&flags));
                    let actual = current.call(input, Some(&flags));
                    match (expected, actual) {
                        (Ok(before), Ok(after)) => {
                            let pair = before.extract::<(u8, u64)>()?;
                            assert_eq!(
                                pair,
                                after.extract::<(u8, u64)>()?,
                                "{input:?} flags={mask}"
                            );
                            seen[usize::from(pair.0)] += 1;
                        }
                        (Err(a), Err(b)) => {
                            assert!(
                                a.is_instance_of::<PyValueError>(py)
                                    && b.is_instance_of::<PyValueError>(py)
                            );
                            assert_eq!(a.to_string(), b.to_string());
                            seen[3] += 1;
                        }
                        _ => panic!("different outcome for {input:?} flags={mask}"),
                    }
                }
            }
        }
    }
    assert!(seen.iter().all(|&n| n > 0));
    assert_eq!(seen.iter().sum::<usize>(), 13824);
    for input in [(true, 0, 1), (false, 0, 0)] {
        assert!(current
            .call(input, Some(&flags))
            .unwrap_err()
            .is_instance_of::<PyValueError>(py));
    }
    for key in ["original", "repeated", "verified"] {
        flags.set_item(key, 1)?;
        let a = old.call((1, 0, 1), Some(&flags)).unwrap_err();
        let b = current.call((1, 0, 1), Some(&flags)).unwrap_err();
        assert_eq!(a.to_string(), b.to_string());
        flags.set_item(key, true)?;
    }
    println!("service decisions compared to pinned reference {seen:?}");
    Ok(())
}

fn gate(py: Python<'_>, native: &Bound<'_, PyModule>) -> PyResult<()> {
    let old = reference(
        py,
        "popperpad.core.peer_control",
        "d676f727bc2add5c6f4b2eac76b3ffa086fb13839a8264439066a59ab8e59f0f",
    )?;
    let flags = PyDict::new(py);
    let mut before = old.getattr("Gate")?.call0()?;
    let mut after = native.getattr("Gate")?.call0()?;
    let mut count = 0;
    for start in 0..4 {
        for control in ["enabled", "paused", "disabled", "unexpected"] {
            for live in [false, true] {
                for clear in [Some(false), Some(true), None] {
                    flags.set_item("control", control)?;
                    flags.set_item("live", live)?;
                    flags.set_item("clear", clear)?;
                    let a = before.call_method("poll", (), Some(&flags))?;
                    let b = after.call_method("poll", (), Some(&flags))?;
                    for attr in ["stopped", "clear_polls", "permitted"] {
                        assert!(a.getattr(attr)?.eq(b.getattr(attr)?)?);
                    }
                    count += 1;
                }
            }
        }
        // Enter each reachable pre-state via real transitions.
        flags.set_item("control", if start < 2 { "enabled" } else { "disabled" })?;
        flags.set_item("live", true)?;
        flags.set_item("clear", true)?;
        before = before.call_method("poll", (), Some(&flags))?;
        after = after.call_method("poll", (), Some(&flags))?;
    }
    assert_eq!(count, 96);
    assert!(after.getattr("stopped")?.extract::<bool>()?);
    println!("worker polls compared to pinned reference {count}");
    Ok(())
}

fn science(py: Python<'_>, native: &Bound<'_, PyModule>) -> PyResult<()> {
    let old = reference(
        py,
        "popperpad.core.check",
        "f3ed347b38409a42bb67ed7a301e0d4ef05d94b442813b95a2814e69dfa39616",
    )?;
    let mut count = 0;
    for intent in ["prove", "refute"] {
        let kind = old.getattr("RunIntent")?.call1((intent,))?;
        for verdict in ["support", "refute", "neutral", "other", ""] {
            let expected = old.getattr("recipe_applies")?.call1((verdict, &kind))?;
            assert!(expected.eq(native.getattr("recipe_applies")?.call1((verdict, intent))?)?);
        }
        for len in 0..=6 {
            for mut pattern in 0..3_usize.pow(len) {
                let seq = PyTuple::new(
                    py,
                    (0..len).map(|_| {
                        let c = ["pass", "fail", "inconclusive"][pattern % 3];
                        pattern /= 3;
                        c
                    }),
                )?;
                let summary = old.getattr("CheckSummary")?.call1((&kind, &seq))?;
                let expected = old.getattr("decide_check_summary")?.call1((summary,))?;
                let actual = native.getattr("aggregate")?.call1((intent, &seq))?;
                assert!(expected.getattr("value")?.eq(actual)?);
                count += 1;
            }
        }
    }
    assert_eq!(count, 2186);
    println!("scientific summaries compared to pinned reference {count}");
    Ok(())
}

#[test]
fn installed_decisions_match_the_pinned_implementations() -> PyResult<()> {
    Python::attach(|py| {
        let native = py.import("popperpad._native")?;
        let file: PathBuf = native.getattr("__file__")?.extract()?;
        assert!(matches!(
            file.extension().and_then(|s| s.to_str()),
            Some("so" | "pyd")
        ));
        service(py, &native)?;
        gate(py, &native)?;
        science(py, &native)
    })
}
