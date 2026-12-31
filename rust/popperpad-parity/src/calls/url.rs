use crate::{text, Answer};
use popperpad_core::discovery::url::{unquote, urljoin, SplitUrl};
use popperpad_core::{object, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let given = text(&arguments[0]);
    Ok(match call {
        "join" => urljoin(given, text(&arguments[1]))?.into(),
        "unquote" => unquote(given).into(),
        "parts" => {
            let parts = SplitUrl::new(given)?;
            object! {
                "text" => parts.to_string(),
                "host" => parts.hostname(),
                "user" => parts.username(),
                "port" => parts.port()?.map(u64::from),
            }
        }
        _ => panic!("no such call: url.{call}"),
    })
}
