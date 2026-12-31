use super::commit::{at, frozen};
use super::session;
use crate::{rejected, text, Answer};
use popperpad_core::outbox::{
    committed_effects, pending_outbox, plan_acknowledgement, read_acknowledgements,
    verify_ack_chain, CommittedEffect, DeliveryAcknowledgement, DeliveryAttempt, DeliveryStatus,
    OutboxSnapshot,
};
use popperpad_core::{object, Error, Json, Result};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    Ok(match call {
        "pending" => {
            let snapshot = OutboxSnapshot {
                effects: all(first, effect)?,
                acknowledgements: all(&arguments[1], acknowledgement)?,
            };
            pending_outbox(&snapshot).map_or_else(rejected, |effects| {
                effects.iter().map(show_effect).collect::<Vec<_>>().into()
            })
        }
        "plan" => {
            let planned = plan_acknowledgement(
                &effect(first)?,
                text(&arguments[1]),
                text(&arguments[2]),
                frozen(&arguments[3])?,
                text(&arguments[4]),
            )?;
            match planned {
                Ok(planned) => object! {
                    "acknowledgement" => show_acknowledgement(&planned),
                    "json" => &planned.as_json()?,
                },
                Err(reject) => rejected(reject),
            }
        }
        "verify_chain" => {
            let chain = all(first, acknowledgement)?;
            verify_ack_chain(&chain)?.map_or_else(rejected, |()| show_chain(&chain))
        }
        "attempt" => attempt(arguments)?,
        "read_journal" => show_chain(&read_acknowledgements(text(first))?),
        "committed_effects" => {
            let records = first.as_array().expect("a list of records").iter();
            let effects = committed_effects(records.map(|record| Ok(record.clone())))?;
            effects.iter().map(show_effect).collect::<Vec<_>>().into()
        }
        "session" => session::run(first),
        _ => panic!("no such call: outbox.{call}"),
    })
}

fn all<T>(rows: &Json, read: fn(&Json) -> Result<T>) -> Result<Vec<T>> {
    rows.as_array().expect("a list").iter().map(read).collect()
}

fn effect(shown: &Json) -> Result<CommittedEffect> {
    let payload = frozen(at(shown, 3))?;
    let word = |index| text(at(shown, index)).to_owned();
    CommittedEffect::new(word(0), word(1), word(2), payload)
}

fn show_effect(effect: &CommittedEffect) -> Json {
    vec![
        effect.effect_id().into(),
        effect.commit_record_hash().into(),
        effect.kind().into(),
        Json::from(effect.payload()),
    ]
    .into()
}

fn acknowledgement(shown: &Json) -> Result<DeliveryAcknowledgement> {
    let field = |name: &str| shown.get(name).expect("a field of an acknowledgement");
    let word = |name: &str| text(field(name)).to_owned();
    DeliveryAcknowledgement::new(
        word("effect_id"),
        word("commit_record_hash"),
        word("handler_id"),
        word("delivered_at"),
        frozen(field("delivery_receipt"))?,
        word("previous_ack_hash"),
        word("ack_hash"),
    )
}

fn show_acknowledgement(value: &DeliveryAcknowledgement) -> Json {
    object! {
        "effect_id" => value.effect_id(),
        "commit_record_hash" => value.commit_record_hash(),
        "handler_id" => value.handler_id(),
        "delivered_at" => value.delivered_at(),
        "delivery_receipt" => value.delivery_receipt(),
        "previous_ack_hash" => value.previous_ack_hash(),
        "ack_hash" => value.ack_hash(),
    }
}

fn show_chain(chain: &[DeliveryAcknowledgement]) -> Json {
    chain
        .iter()
        .map(show_acknowledgement)
        .collect::<Vec<_>>()
        .into()
}

fn attempt(arguments: &[Json]) -> Answer {
    let word = |index: usize| text(&arguments[index]).to_owned();
    let status = DeliveryStatus::parse(text(&arguments[1]))
        .ok_or_else(|| Error::value("invalid delivery status"))?;
    let attempt = DeliveryAttempt::new(word(0), status, word(2), word(3))?;
    Ok(vec![
        attempt.effect_id(),
        attempt.status().as_str(),
        attempt.acknowledgement_hash(),
        attempt.error(),
    ]
    .into())
}
