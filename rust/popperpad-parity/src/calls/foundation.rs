use crate::{bytes, text, Answer};
use popperpad_core::json::{dumps, loads, loads_utf8, Layout};
use popperpad_core::values::{freeze_json, Amount};
use popperpad_core::{canonical, codec, pyrepr, refs, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    Ok(match call {
        "loads" => loads(text(first))?,
        "loads_utf8" => loads_utf8(&bytes(first))?,
        "compact" => dumps(&loads(text(first))?, Layout::Compact)?.into(),
        "line" => dumps(&loads(text(first))?, Layout::Line)?.into(),
        "pretty" => dumps(&loads(text(first))?, Layout::Pretty)?.into(),
        "v1_bytes" => hex(&canonical::canonical_json_bytes(&loads(text(first))?)?),
        "v2_bytes" => hex(&codec::canonical_json_bytes(&loads(text(first))?)?),
        "freeze" => freeze_json(&loads(text(first))?)?,
        "domain_sha256" => codec::domain_sha256(text(first), &bytes(&arguments[1]))?.into(),
        "repr" => pyrepr::repr(&loads(text(first))?).into(),
        "truthy" => loads(text(first))?.is_truthy().into(),
        "equal" => loads(text(first))?
            .py_eq(&loads(text(&arguments[1]))?)
            .into(),
        "is_ref" => refs::as_ref(first).is_some().into(),
        "parse_ref" => refs::parse_ref(first)?.into(),
        "amount" => Amount::from_json(first)?.into(),
        "plus" => Amount::from_json(first)?
            .plus(Amount::from_json(&arguments[1])?)?
            .into(),
        "minus" => Amount::from_json(first)?
            .minus(Amount::from_json(&arguments[1])?)?
            .into(),
        _ => panic!("no such call: foundation.{call}"),
    })
}

fn hex(data: &[u8]) -> Json {
    data.iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .into()
}
