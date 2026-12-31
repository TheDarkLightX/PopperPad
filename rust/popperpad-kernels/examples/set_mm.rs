//! Rebuilds the library of theorems that proof games use, for people who trust nobody:
//!
//! ```text
//! curl -O https://raw.githubusercontent.com/metamath/set.mm/b8eaa8cb3509c421bb558beedf4a7dbfa41c3622/set.mm
//! cargo run --release -p popperpad-kernels --example set_mm -- set.mm
//! ```
//!
//! It checks every proof of set.mm with the checker of this program, writes the statements without proofs, reads them
//! back, and says whether the result is byte for byte the file that this program carries. With a second name, it writes
//! the file there.

// Files and the clock belong to the examples, outside the pure library.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use popperpad_kernels::proof::library::{build, COMMIT, PACKED, PACKED_SHA256, SOURCE_SHA256};
use sha2::{Digest, Sha256};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut names = std::env::args().skip(1);
    let source = names.next().ok_or("say where set.mm is")?;
    let source = std::fs::read(source)?;
    let hash = hex(&source);
    println!("set.mm: {} bytes, SHA-256 {hash}", source.len());
    if hash == SOURCE_SHA256 {
        println!("  This is the one this program was made with, commit {COMMIT}.");
    } else {
        println!("  This is another one than {SOURCE_SHA256}, commit {COMMIT}.");
    }
    let begun = Instant::now();
    let built = build(std::str::from_utf8(&source)?)?;
    let report = &built.report;
    println!(
        "{} proofs are right, from {} axioms, definitions and rules of grammar.",
        report.proofs, report.axioms
    );
    println!("  That and writing the file took {:?}.", begun.elapsed());
    println!(
        "  Symbols copied and compared: {}. The hardest proof is {} with {}, and none wrote more than {}.",
        report.work, report.hardest.0, report.hardest.1, report.written
    );
    println!(
        "The library: {} theorems and {} axioms, definitions and rules of grammar, {} bytes packed, {} unpacked, about \
         {} in memory, SHA-256 {}",
        built.theorems,
        built.others,
        built.packed.len(),
        built.unpacked,
        built.memory,
        hex(&built.packed)
    );
    if let Some(target) = names.next() {
        std::fs::write(&target, &built.packed)?;
        println!("  Written to {target}.");
    }
    if built.packed == PACKED && hex(PACKED) == PACKED_SHA256 {
        println!("It is byte for byte the file that this program carries.");
        Ok(())
    } else {
        Err("it is NOT the file that this program carries".into())
    }
}

fn hex(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}
