//! One file per module, each with a `run` that knows the calls of that module.

mod foundation;

use crate::Answer;
use popperpad_core::Json;

pub fn run(name: &str, arguments: &[Json]) -> Answer {
    let (module, call) = name.split_once('.').expect("a name is module.call");
    match module {
        "foundation" => foundation::run(call, arguments),
        _ => panic!("no such call: {name}"),
    }
}
