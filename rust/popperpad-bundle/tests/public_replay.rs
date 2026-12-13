#![cfg(not(target_arch = "wasm32"))]

use popperpad_bundle::{check_public_term, Reason, MAX_TERM_BYTES};
use popperpad_core::sha256_bytes;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(lean: &str, statement: &str, term: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_popperpad-bundle"))
        .args(["check-proof", lean, statement])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(term).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn malformed_proofs_stop_before_opening_a_compiler() {
    let statement = "0 = 0";
    let no_executable = Path::new("lean");
    for term in [
        "",
        "sorry",
        "by rfl",
        "admit",
        "Eq.sorry",
        "(rfl",
        "rfl)",
        "rfl\nTrue.intro",
        "rfl\n\n",
        "7rfl",
        "rfl -- comment",
        "rfl\0",
        "run_tac",
        "nonASCII.α",
        "184467440737095516150",
        &"id ".repeat(257),
        &format!("{}rfl{}", "(".repeat(33), ")".repeat(33)),
        &format!("rfl{}", " ".repeat(MAX_TERM_BYTES)),
    ] {
        assert_eq!(
            check_public_term(no_executable, statement, term),
            Err(Reason::ResultMismatch),
            "{term}"
        );
    }
    assert_eq!(
        check_public_term(no_executable, statement, "rfl"),
        Err(Reason::WrapperMismatch)
    );
    for bad in ["", "False\n", "#print True", "0 := 1"] {
        assert_eq!(
            check_public_term(no_executable, bad, "rfl"),
            Err(Reason::StatementMismatch)
        );
    }
    for term in [b"rfl".as_slice(), &[0xff], &vec![b' '; MAX_TERM_BYTES + 1]] {
        let failed = run("lean", statement, term);
        assert!(!failed.status.success());
        assert!(failed.stdout.is_empty());
    }
}

#[test]
#[ignore = "requires the pinned local Lean compiler"]
fn check_without_account_or_sponsor_in_lean() {
    let lean = std::env::var("POPPERPAD_TEST_LEAN").unwrap();
    for (ty, proof) in [
        ("0 = 0", "rfl\n"),
        ("1 + 2 = 2 + 1", "Nat.add_comm 1 2"),
        ("True ∧ 1 = 1", "And.intro True.intro rfl"),
    ] {
        let reply = run(&lean, ty, proof.as_bytes());
        assert!(
            reply.status.success(),
            "{}",
            String::from_utf8_lossy(&reply.stderr)
        );
        let result: Value = serde_json::from_slice(&reply.stdout).unwrap();
        assert_eq!(
            result,
            json!({
                "checker":"popperpad/offline-lean-init/1", "verified":true,
                "statement":{
                    "source":ty, "sha256":sha256_bytes(ty.as_bytes()), "toolchain":"4.30.0",
                    "lean_commit":"d024af099ca4bf2c86f649261ebf59565dc8c622",
                    "mathlib":null,"axioms":[]
                },
                "proof_sha256":sha256_bytes(proof.as_bytes()), "axioms":[]
            })
        );
    }
    for (ty, proof, reason) in [
        ("0 = 1", "rfl", "ResultMismatch"),
        (
            "Nonempty Bool",
            "Nonempty.intro (Classical.choice (Nonempty.intro true))",
            "ForbiddenAxiom",
        ),
    ] {
        let reply = run(&lean, ty, proof.as_bytes());
        assert!(!reply.status.success());
        assert!(reply.stdout.is_empty());
        assert!(String::from_utf8_lossy(&reply.stderr).contains(reason));
    }
}
