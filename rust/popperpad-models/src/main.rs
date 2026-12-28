//! `cargo run -p popperpad-models -- list | export DIR | check ZENOFCIS CHECKOUT DIR | designs`

use popperpad_models::arena::Kind;
use popperpad_models::outside::{export, Checked, Outside};
use popperpad_models::{cases, designs};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
popperpad-models list                          answer every question with the solver of this crate
popperpad-models export DIR                    write the games for ZenoFCIS into a new directory
popperpad-models check ZENOFCIS CHECKOUT DIR   solve them there, too, and check the certificates
popperpad-models designs                       compare designs for sharing work and pay";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["list"] => list(),
        ["export", out] => export(&cases(), Path::new(out)),
        ["check", binary, checkout, out] => list().and_then(|()| {
            let outside = Outside {
                binary: binary.into(),
                checkout: checkout.into(),
                out: out.into(),
            };
            outside.check(&cases(), |said| println!("{said}"))
        }),
        ["designs"] => {
            print!("{}", designs::table());
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn list() -> Checked {
    let mut asked = "";
    for case in cases() {
        if case.asks != asked {
            asked = case.asks;
            println!("\n{asked}");
        }
        let holds = case.arena.holds();
        let answer = if holds { "yes" } else { "no" };
        let (kind, states) = (case.kind.name(), case.arena.nodes.len());
        println!("  {answer:<4}{kind:<8}{:<46}{states:>5} states", case.name);
        if holds != case.kind.holds() {
            return Err(format!("{}: the model answers otherwise", case.name));
        }
    }
    let count = |kind| cases().iter().filter(|case| case.kind == kind).count();
    let [rules, wanted, limits, defects] =
        [Kind::Rule, Kind::Wanted, Kind::Limit, Kind::Defect].map(count);
    println!(
        "\n{rules} rules hold, {wanted} would hold, {limits} limits, {defects} broken variants that lose"
    );
    Ok(())
}
