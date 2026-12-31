use crate::damage::problems;
use crate::{map, padded, text, texts, Answer};
use popperpad_core::discovery::code_and_detail;
use popperpad_core::discovery::kurate::{self, KurateBatch, KurateRequest};
use popperpad_core::error::Result;
use popperpad_core::json::{dumps, Layout, Map};
use popperpad_core::{object, Json};
use std::sync::LazyLock;

/// The settings of the search whose answer holds one damaged row.
static REQUEST: LazyLock<Map> = LazyLock::new(|| {
    let request = object! {"limit" => 2, "offset" => 3};
    map(&request).clone()
});

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match (call, arguments) {
        ("fetch", [base_url, request, timeout, response]) => {
            show(&fetch(text(base_url), request, timeout, response)?)
        }
        ("failure", [base_url, request, timeout, response]) => {
            match fetch(text(base_url), request, timeout, response) {
                Ok(_) => Json::Null,
                Err(error) if error.class == "KurateAdapterError" => {
                    let (code, detail) = code_and_detail(&error);
                    kurate::build_failure_object(map(request).clone(), code, detail)
                }
                Err(error) => return Err(error),
            }
        }
        ("batch_object", [request, body, refs]) => {
            kurate::build_batch_object(&respond(map(request), text(body))?, &texts(refs))?
        }
        ("check", [kind, value]) => {
            check(text(kind), value)?;
            Json::Null
        }
        ("problems", [kind, value, damages]) => {
            problems(value, damages, |value| check(text(kind), value))
        }
        _ => panic!("no such call: kurate.{call}"),
    })
}

/// `response` is the status, the text and how many spaces follow it, or null when there is no connection.
fn fetch(base_url: &str, request: &Json, timeout: &Json, response: &Json) -> Result<KurateBatch> {
    let timeout = timeout.as_u64().expect("whole seconds");
    let request = KurateRequest::new(base_url, map(request), timeout)?;
    request.read(response.as_array().map(|response| {
        let status = response[0]
            .as_u64()
            .and_then(|status| status.try_into().ok());
        (
            status.expect("a status"),
            padded(&response[1], &response[2]),
        )
    }))
}

/// The batch of a response with this body.
fn respond(request: &Map, body: &str) -> Result<KurateBatch> {
    let request = KurateRequest::new(kurate::KURATE_BASE_URL, request, 1)?;
    request.read(Some((200, body.as_bytes().to_vec())))
}

fn show(batch: &KurateBatch) -> Json {
    object! {
        "request_uri" => &batch.request_uri,
        "query" => batch.query.to_json(),
        "candidates" => batch.candidates.clone(),
        "raw_response" => batch.raw_response.len(),
        "raw_response_ref" => &batch.raw_response_ref,
        "snapshot_ref" => &batch.snapshot_ref,
    }
}

fn check(kind: &str, value: &Json) -> Result<()> {
    match kind {
        "row" => {
            let body = object! {"rows" => vec![value.clone()]};
            respond(&REQUEST, &dumps(&body, Layout::Line)?).map(drop)
        }
        "candidate" => kurate::validate_discovery_candidate(map(value)),
        "batch" => kurate::validate_discovery_batch(map(value)),
        "failure" => kurate::validate_discovery_failure(map(value)),
        _ => panic!("no such object: {kind}"),
    }
}
