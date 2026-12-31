use super::commit::{at, bundle};
use super::session::{self, read_head, until_error};
use crate::{bytes, text, Answer};
use popperpad_core::log::{self, VerifiedLog};
use popperpad_core::{object, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    Ok(match call {
        "raw_records" => until_error(log::raw_records(text(first))),
        "records" => until_error(log::records(text(first))),
        "verify" => log::verify(text(first)).map(|_| Json::Null)?,
        "stats" => {
            let tip = log::stats(text(first))?;
            object! {"event_count" => tip.count, "head" => tip.head}
        }
        "head" => read_head(&joined(first))?.into(),
        "append_to" => {
            let core = arguments[1].as_object().expect("an object argument");
            log::append(&VerifiedLog::default(), joined(first), core)?
                .record_hash
                .into()
        }
        "append_prepared" => {
            let planned = bundle(&arguments[1], &arguments[2])?;
            let expected_head = text(&arguments[3]);
            log::append_prepared(
                &VerifiedLog::default(),
                joined(first),
                &planned,
                expected_head,
            )?
            .record_hash
            .into()
        }
        "session" => session::run(first),
        _ => panic!("no such call: log.{call}"),
    })
}

/// `[[hexadecimal text, times], ...]`, so that long logs stay short in a call.
fn joined(parts: &Json) -> Vec<u8> {
    let parts = parts.as_array().expect("a list of parts");
    parts
        .iter()
        .flat_map(|part| {
            let times = at(part, 1).as_u64().expect("a number of times");
            bytes(at(part, 0)).repeat(times as usize)
        })
        .collect()
}
