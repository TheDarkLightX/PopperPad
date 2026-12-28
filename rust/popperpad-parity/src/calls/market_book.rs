//! Bounties in a pad: the steps that this module adds to those of `calls::pad`.

use super::market_events::outcome;
use super::pad::run_steps;
use crate::arguments::{flag, integer, texts};
use crate::{text, Answer};
use popperpad::keys::SigningKey;
use popperpad::market_book::{Market, PostedEvent, RecordedMarket};
use popperpad::pad::Pad;
use popperpad_core::market_events::{EventAction, Verdict};
use popperpad_core::values::Amount;
use popperpad_core::{object, utc, Json, Map, Result};
use std::collections::BTreeMap;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match call {
        "epoch_seconds" => utc::seconds_of(text(&arguments[0])).unwrap_or(-1).into(),
        "run" => run_steps(&arguments[0]),
        _ => panic!("no such call: market_book.{call}"),
    })
}

pub(super) fn step(pad: &mut Pad, name: &str, given: &[Json]) -> Answer {
    let mut market = Market::new(pad);
    match (name, given) {
        ("open_bounty", [terms, signer, now]) => {
            let posted = market.open(terms, &key(signer), time(now));
            posted.map(show_posted)
        }
        ("post", [bounty_ref, action, signer, now]) => {
            let posted = market.post(
                text(bounty_ref),
                read_action(action),
                &key(signer),
                time(now),
            );
            posted.map(show_posted)
        }
        ("market", []) => show_market(&market.recorded()?),
        ("history", [bounty_ref]) => Ok(outcome(market.recorded()?.history(text(bounty_ref))?)),
        ("untried", [bounty_ref]) => Ok(market.recorded()?.untried(text(bounty_ref))?.into()),
        _ => panic!("no such step: {name}"),
    }
}

/// The key that the reference signs with too: its seed is one number, 32 times.
fn key(signer: &Json) -> SigningKey {
    let seed: u8 = integer(signer).try_into().expect("a small number");
    SigningKey::from_seed(&[seed + 1; 32])
}

fn time(now: &Json) -> Option<u64> {
    now.as_u64()
}

/// An action as its author states it. Its form is for the market to check.
fn read_action(action: &Json) -> EventAction {
    let field = |name: &str| &action.as_object().expect("an object")[name];
    let own = |name: &str| text(field(name)).to_owned();
    let judge = |verdict| EventAction::Judge {
        verdict,
        receipt_signature: [0; 64],
    };
    match text(field("kind")) {
        "open" => EventAction::Open,
        "advance" => EventAction::Advance,
        "settle" => EventAction::Settle,
        "cancel" => EventAction::Cancel,
        "submit" => EventAction::Submit {
            submission_id: own("submission_id"),
            recipe_ref: own("recipe_ref"),
            verifier_ref: own("verifier_ref"),
            evidence_refs: texts(field("evidence_refs")),
            artifact_refs: texts(field("artifact_refs")),
            bond: amount(field("bond_atoms")),
        },
        "challenge" => EventAction::Challenge {
            challenge_id: own("challenge_id"),
            submission_id: own("submission_id"),
            finding_kind: own("finding_kind"),
            evidence_refs: texts(field("evidence_refs")),
            deposit: amount(field("deposit_atoms")),
        },
        "verify" => judge(Verdict::Verify {
            submission_id: own("submission_id"),
            accepted: flag(field("accepted")),
        }),
        "resolve" => judge(Verdict::Resolve {
            challenge_id: own("challenge_id"),
            upheld: flag(field("upheld")),
        }),
        kind => panic!("no such action: {kind}"),
    }
}

fn amount(atoms: &Json) -> Amount {
    Amount::from_int(&integer(atoms)).expect("an amount")
}

fn show_posted(posted: PostedEvent) -> Json {
    vec![
        Json::from(posted.event_ref),
        posted.record_hash.into(),
        posted.failure_code.map_or(Json::Null, Json::from),
        outcome(&posted.history),
    ]
    .into()
}

fn show_market(found: &RecordedMarket) -> Answer {
    let bounties = found.bounties.keys().map(|bounty_ref| {
        let history = outcome(found.history(bounty_ref)?);
        let untried = found.untried(bounty_ref)?.into();
        Ok(vec![bounty_ref.into(), history, untried].into())
    });
    let events = found.events.iter().map(|(bounty_ref, events)| {
        let events = events.iter().map(|it| {
            let recorded_at = i64::try_from(it.recorded_at).expect("a year up to 9999");
            Json::from(vec![Json::from(&it.event_ref), recorded_at.into()])
        });
        (bounty_ref.clone(), events.collect::<Vec<_>>().into())
    });
    let texts_of = |map: &BTreeMap<String, String>| -> Map {
        map.iter()
            .map(|(name, text)| (name.clone(), text.into()))
            .collect()
    };
    let schemas: BTreeMap<_, _> = found.schemas.clone().into_iter().collect();
    let mut uncounted = Vec::new();
    for reference in schemas.keys() {
        if !found.counts(reference)? {
            uncounted.push(reference.clone());
        }
    }
    Ok(object! {
        "bounties" => bounties.collect::<Result<Vec<Json>>>()?,
        "events" => events.collect::<Map>(),
        "bounty_of" => texts_of(&found.bounty_of),
        "unreadable" => texts_of(&found.unreadable),
        "schemas" => texts_of(&schemas),
        "do_not_count" => uncounted,
    })
}
