//! One file per module, each with a `run` that knows the calls of that module.

mod adapter;
mod commit;
mod evidence;
mod experiment_plan;
mod foundation;
mod gamification;
mod graph;
mod imports;
mod index;
mod kurate;
mod literature;
mod log;
mod market;
mod market_book;
mod market_events;
mod mechanism;
mod node;
mod outbox;
mod pad;
mod pyre;
mod recipe;
mod refinement;
mod robust_prefix;
mod runner;
mod session;
mod strict_json;
mod tui;
mod url;
mod validate;
mod verifier;

use crate::Answer;
use popperpad_core::Json;

pub fn run(name: &str, arguments: &[Json]) -> Answer {
    let (module, call) = name.split_once('.').expect("a name is module.call");
    match module {
        "adapter" => adapter::run(call, arguments),
        "commit" => commit::run(call, arguments),
        "evidence" => evidence::run(call, arguments),
        "experiment_plan" => experiment_plan::run(call, arguments),
        "foundation" => foundation::run(call, arguments),
        "gamification" => gamification::run(call, arguments),
        "graph" => graph::run(call, arguments),
        "imports" => imports::run(call, arguments),
        "index" => index::run(call, arguments),
        "kurate" => kurate::run(call, arguments),
        "literature" => literature::run(call, arguments),
        "log" => log::run(call, arguments),
        "market" => market::run(call, arguments),
        "bundle" | "cli" | "dashboard" | "doctor" | "internet" | "ipfs" | "market_book" => {
            market_book::run(call, arguments)
        }
        "market_events" => market_events::run(call, arguments),
        "mechanism" => mechanism::run(call, arguments),
        "outbox" => outbox::run(call, arguments),
        "pad" => pad::run(call, arguments),
        "pyre" => pyre::run(call, arguments),
        "recipe" => recipe::run(call, arguments),
        "refinement" => refinement::run(call, arguments),
        "robust_prefix" => robust_prefix::run(call, arguments),
        "runner" => runner::run(call, arguments),
        "strict_json" => strict_json::run(call, arguments),
        "tui" => tui::run(call, arguments),
        "url" => url::run(call, arguments),
        "validate" => validate::run(call, arguments),
        "verifier" => verifier::run(call, arguments),
        _ => panic!("no such call: {name}"),
    }
}
