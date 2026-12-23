use super::market::{show_decision, show_effects, show_policy, show_terms};
use crate::arguments::{integer, list, map, position};
use crate::damage::problems;
use crate::{bytes, rejected, text, Answer};
use popperpad_core::codec::{canonical_json_bytes, sha256_bytes};
use popperpad_core::json::Map;
use popperpad_core::market::market_state_json;
use popperpad_core::market_events::*;
use popperpad_core::pyrepr::to_str;
use popperpad_core::result::Reject;
use popperpad_core::{object, Error, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match (call, arguments) {
        ("bounty", [raw]) => parse_bounty(raw).map_or_else(rejected, show_bounty),
        ("event", [raw]) => match parse_market_event(raw) {
            Ok(event) => show_event(&event, &bytes(&map(raw)["signature_hex"])),
            Err(reject) => rejected(reject),
        },
        ("bounty_problems", [raw, damages]) => {
            problems(raw, damages, |raw| refused(parse_bounty(raw)))
        }
        ("event_problems", [raw, damages]) => {
            problems(raw, damages, |raw| refused(parse_market_event(raw)))
        }
        ("decide", [bounty, before, events]) => {
            let before = read_events(before);
            let book = before.iter().fold(read_book(bounty), |book, signed| {
                let decision = apply_market_event(&book, &signed.0, &signed.1);
                decision.expect("an accepted event").next_state
            });
            let decide = |(event_ref, event): &(String, MarketEvent)| {
                show_decision(&apply_market_event(&book, event_ref, event), show_book)
            };
            Json::Array(read_events(events).iter().map(decide).collect())
        }
        ("history", [bounty, events, log]) => {
            show_history(&replay(bounty, &read_events(events), log))
        }
        ("replays", [bounty, events, logs]) => {
            let events = read_events(events);
            let outcomes = list(logs)
                .iter()
                .map(|log| outcome(&replay(bounty, &events, log)));
            Json::Array(outcomes.collect())
        }
        ("tour", [bounty, moves, steps]) => tour(read_book(bounty), list(moves), list(steps)),
        _ => panic!("no such call: market_events.{call}"),
    })
}

/// A refusal as an error, for `damage::problems`.
fn refused<T>(parsed: Result<T, Reject>) -> Result<(), Error> {
    parsed.map(drop).map_err(|reject| {
        let reason = to_str(&reject.details["reason"]);
        Error::value(format!("{}: {reason}", reject.code))
    })
}

/// A log has entries `[number of the event, recorded_at]`. A third item is a ref that the event gets instead of its own.
fn replay(bounty: &Json, events: &[(String, MarketEvent)], log: &Json) -> BountyHistory {
    let recorded = |entry: &Json| {
        let entry = list(entry);
        let (event_ref, event) = &events[position(&entry[0])];
        RecordedEvent {
            event_ref: entry.get(2).map_or(event_ref.as_str(), text).to_owned(),
            event: event.clone(),
            recorded_at: integer(&entry[1]).try_into().expect("a time"),
        }
    };
    let log: Vec<_> = list(log).iter().map(recorded).collect();
    replay_bounty(&ref_of(bounty), read_bounty(bounty), &log)
}

/// How many events count, the codes of the refusals, and a hash of the complete history.
pub(super) fn outcome(history: &BountyHistory) -> Json {
    let codes: Vec<_> = history
        .refused
        .iter()
        .map(|it| it.reason.code.clone())
        .collect();
    vec![
        Json::from(history.applied.len()),
        codes.into(),
        ref_of(&show_history(history)).into(),
    ]
    .into()
}

/// Tries every move in every book of a tour. The reference's side explains the arguments and the answer.
fn tour(start: BountyBook, moves: &[Json], steps: &[Json]) -> Json {
    let mut books = vec![start];
    let mut answers = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        let [onward, signatures] = list(step) else {
            panic!("a step has two parts")
        };
        let book = &books[at];
        let mut decisions = Vec::new();
        for (number, one) in moves.iter().enumerate() {
            let signature = map(signatures).get(&number.to_string());
            let event = made(book, map(one), signature);
            let event_ref = sha256_bytes(&event_signing_bytes(&event));
            decisions.push(apply_market_event(book, &event_ref, &event));
        }
        let shown = decisions.iter().map(|it| show_decision(it, show_book));
        let codes = decisions.iter().map(|decision| match decision {
            Ok(committed) => committed.receipt.event_kind,
            Err(reject) => &reject.code,
        });
        answers.push(Json::from(vec![
            Json::from(codes.collect::<Vec<_>>()),
            ref_of(&Json::Array(shown.collect())).into(),
        ]));
        for number in list(onward) {
            let accepted = decisions[position(number)].as_ref();
            books.push(accepted.expect("a move is accepted").next_state.clone());
        }
    }
    answers.into()
}

/// The next event of a book: a move, with the receipt's signature if it is a verdict. What the move says about its
/// place comes before the truth.
fn made(book: &BountyBook, one: &Map, signature: Option<&Json>) -> MarketEvent {
    let mut action = one["action"].clone();
    if let (Some(signature), Json::Object(fields)) = (signature, &mut action) {
        fields.insert("receipt_signature_hex".to_owned(), signature.clone());
    }
    let place = |name, truth: &str| one.get(name).map_or(truth, text).to_owned();
    let signer_key = bytes(&one["signer_key_hex"]);
    MarketEvent {
        bounty_ref: place("bounty_ref", &book.bounty_ref),
        previous_ref: place("previous_ref", &book.head_ref),
        occurred_at: one["occurred_at"].as_u64().expect("a time"),
        action: EventAction::from_json(&action).expect("a valid action"),
        signer_key: signer_key.try_into().expect("a key of 32 bytes"),
    }
}

fn read_bounty(raw: &Json) -> Bounty {
    parse_bounty(raw).expect("a valid bounty")
}

fn read_book(raw: &Json) -> BountyBook {
    open_book(&ref_of(raw), read_bounty(raw))
}

/// Signed events, each with its ref.
fn read_events(raw: &Json) -> Vec<(String, MarketEvent)> {
    let read = |raw| (ref_of(raw), parse_market_event(raw).expect("a valid event"));
    list(raw).iter().map(read).collect()
}

/// The ref under which a pad stores an object.
fn ref_of(object: &Json) -> String {
    sha256_bytes(&canonical_json_bytes(object).expect("an object without floats"))
}

fn show_bounty(bounty: Bounty) -> Json {
    object! {
        "terms" => show_terms(bounty.terms),
        "policy" => show_policy(&bounty.policy),
        "asset" => bounty.asset,
    }
}

fn show_event(event: &MarketEvent, signature: &[u8]) -> Json {
    object! {
        "bounty_ref" => &event.bounty_ref,
        "previous_ref" => &event.previous_ref,
        "occurred_at" => event.occurred_at,
        "action" => event.action.as_json(),
        "signer_key_hex" => hex::encode(event.signer_key),
        "signer_ref" => event.signer_ref(),
        "signing_bytes_hash" => sha256_bytes(&event_signing_bytes(event)),
        "json_ref" => ref_of(&event_json(event, signature)),
    }
}

fn show_book(book: &BountyBook) -> Json {
    let net = net_positions(&book.effects).into_iter();
    let net: Map = net
        .map(|(account, atoms)| (account, atoms.into()))
        .collect();
    object! {
        "bounty_ref" => &book.bounty_ref,
        "bounty" => show_bounty(book.bounty.clone()),
        "state" => market_state_json(&book.state),
        "head_ref" => &book.head_ref,
        "last_time" => book.last_time,
        "effects" => show_effects(&book.effects),
        "net_positions" => net,
        "locked_atoms" => locked_atoms(&book.state),
    }
}

fn show_history(history: &BountyHistory) -> Json {
    let refused = history.refused.iter();
    let refused = refused.map(|it| vec![(&it.event_ref).into(), rejected(it.reason.clone())]);
    object! {
        "book" => show_book(&history.book),
        "applied" => history.applied.clone(),
        "refused" => refused.map(Json::from).collect::<Vec<_>>(),
    }
}
