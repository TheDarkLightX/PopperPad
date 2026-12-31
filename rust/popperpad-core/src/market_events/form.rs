//! The JSON form of bounties and events: what each field may hold, and the bytes that an author signs.

use super::{
    refusal, Bounty, EventAction, MarketEvent, Verdict, FIRST_VALID, LAST_RECORDABLE_SECOND,
    MAX_ENTRIES, MAX_TEXT,
};
use crate::ed25519_keys::has_no_holder;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::market::{framed, BountyTerms, MarketPolicy, PolicyFields, TermsFields};
use crate::object;
use crate::refs::{as_ref, is_ref};
use crate::result::Reject;
use crate::schemas::{SCHEMA_MARKET_BOUNTY_V1, SCHEMA_MARKET_EVENT_V1};
use crate::values::{freeze_json, Amount};
use crate::verifier::verify_ed25519_signature;
use crate::verifier_receipts::is_sorted_unique;

// The fields of each object, sorted as the error texts list them.
const BOUNTY_FIELDS: [&str; 6] = [
    "asset",
    "bounty_id",
    "payout_rule",
    "policy",
    "schema",
    "terms",
];
const TERMS_FIELDS: [&str; 9] = [
    "accepted_recipe_refs",
    "accepted_verifier_refs",
    "challenge_window_seconds",
    "claim_ref",
    "context_ref",
    "deadline_epoch_s",
    "minimum_submission_bond_atoms",
    "reward_atoms",
    "sponsor_ref",
];
const POLICY_FIELDS: [&str; 6] = [
    "challenge_resolution_seconds",
    "minimum_bounty_atoms",
    "minimum_challenge_deposit_atoms",
    "minimum_submission_bond_atoms",
    "slashable_findings",
    "treasury_ref",
];
const EVENT_FIELDS: [&str; 7] = [
    "action",
    "bounty_ref",
    "occurred_at",
    "previous_ref",
    "schema",
    "signature_hex",
    "signer_key_hex",
];
const SUBMIT_FIELDS: [&str; 7] = [
    "artifact_refs",
    "bond_atoms",
    "evidence_refs",
    "kind",
    "recipe_ref",
    "submission_id",
    "verifier_ref",
];
const VERIFY_FIELDS: [&str; 4] = ["accepted", "kind", "receipt_signature_hex", "submission_id"];
const CHALLENGE_FIELDS: [&str; 6] = [
    "challenge_id",
    "deposit_atoms",
    "evidence_refs",
    "finding_kind",
    "kind",
    "submission_id",
];
const RESOLVE_FIELDS: [&str; 4] = ["challenge_id", "kind", "receipt_signature_hex", "upheld"];

pub fn parse_bounty(raw: &Json) -> Result<Bounty, Reject> {
    read_bounty(raw).map_err(|error| refusal("INVALID_BOUNTY", error.message))
}

/// Check an event's form and its signature. Whether it may happen is decided by replay.
pub fn parse_market_event(raw: &Json) -> Result<MarketEvent, Reject> {
    let (event, signature) =
        read_event(raw).map_err(|error| refusal("INVALID_EVENT", error.message))?;
    if !verify_ed25519_signature(&event.signer_key, &signature, &event_signing_bytes(&event)) {
        return Err(refusal(
            "INVALID_SIGNATURE",
            "the signature does not match the event and its signer",
        ));
    }
    Ok(event)
}

#[must_use]
pub fn event_json(event: &MarketEvent, signature: &[u8]) -> Json {
    let mut signed = event_statement(event);
    signed.insert("signature_hex".to_owned(), hex::encode(signature).into());
    signed.into()
}

/// The exact bytes an author signs.
#[must_use]
pub fn event_signing_bytes(event: &MarketEvent) -> Vec<u8> {
    framed("market-event/v1", &event_statement(event).into())
}

fn event_statement(event: &MarketEvent) -> Map {
    let fields: [(&str, Json); 6] = [
        ("schema", SCHEMA_MARKET_EVENT_V1.into()),
        ("bounty_ref", (&event.bounty_ref).into()),
        ("previous_ref", (&event.previous_ref).into()),
        ("occurred_at", event.occurred_at.into()),
        ("action", event.action.as_json()),
        ("signer_key_hex", hex::encode(event.signer_key).into()),
    ];
    let owned = fields.map(|(name, value)| (name.to_owned(), value));
    owned.into_iter().collect()
}

// Rust evaluates the fields of a struct in the order they are written in, so that order is the order of the checks.

impl EventAction {
    /// The action, once every field has its form. An event with it is authentic only with a signature.
    pub fn from_json(raw: &Json) -> Result<Self> {
        let bare = |action| exact(raw, &["kind"], "action").map(|_| action);
        match raw.get("kind").and_then(Json::as_str) {
            Some("open") => bare(Self::Open),
            Some("advance") => bare(Self::Advance),
            Some("settle") => bare(Self::Settle),
            Some("cancel") => bare(Self::Cancel),
            Some("submit") => {
                let fields = exact(raw, &SUBMIT_FIELDS, "action")?;
                Ok(Self::Submit {
                    artifact_refs: refs(fields, "artifact_refs")?,
                    bond: atoms(fields, "bond_atoms")?,
                    evidence_refs: refs(fields, "evidence_refs")?,
                    recipe_ref: reference(fields, "recipe_ref")?,
                    submission_id: text(fields, "submission_id")?,
                    verifier_ref: reference(fields, "verifier_ref")?,
                })
            }
            Some("verify") => {
                let fields = exact(raw, &VERIFY_FIELDS, "action")?;
                let accepted = flag(fields, "accepted")?;
                Ok(Self::Judge {
                    receipt_signature: bytes(fields, "receipt_signature_hex")?,
                    verdict: Verdict::Verify {
                        submission_id: text(fields, "submission_id")?,
                        accepted,
                    },
                })
            }
            Some("challenge") => {
                let fields = exact(raw, &CHALLENGE_FIELDS, "action")?;
                Ok(Self::Challenge {
                    challenge_id: text(fields, "challenge_id")?,
                    deposit: atoms(fields, "deposit_atoms")?,
                    evidence_refs: refs(fields, "evidence_refs")?,
                    finding_kind: text(fields, "finding_kind")?,
                    submission_id: text(fields, "submission_id")?,
                })
            }
            Some("resolve") => {
                let fields = exact(raw, &RESOLVE_FIELDS, "action")?;
                let challenge_id = text(fields, "challenge_id")?;
                Ok(Self::Judge {
                    receipt_signature: bytes(fields, "receipt_signature_hex")?,
                    verdict: Verdict::Resolve {
                        challenge_id,
                        upheld: flag(fields, "upheld")?,
                    },
                })
            }
            _ => Err(Error::value("action.kind is unknown")),
        }
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        match self {
            Self::Open => object! {"kind" => "open"},
            Self::Submit {
                submission_id,
                recipe_ref,
                verifier_ref,
                evidence_refs,
                artifact_refs,
                bond,
            } => object! {
                "kind" => "submit",
                "submission_id" => submission_id,
                "recipe_ref" => recipe_ref,
                "verifier_ref" => verifier_ref,
                "evidence_refs" => evidence_refs.clone(),
                "artifact_refs" => artifact_refs.clone(),
                "bond_atoms" => *bond,
            },
            Self::Judge {
                verdict:
                    Verdict::Verify {
                        submission_id,
                        accepted,
                    },
                receipt_signature,
            } => object! {
                "kind" => "verify",
                "submission_id" => submission_id,
                "accepted" => *accepted,
                "receipt_signature_hex" => hex::encode(receipt_signature),
            },
            Self::Judge {
                verdict:
                    Verdict::Resolve {
                        challenge_id,
                        upheld,
                    },
                receipt_signature,
            } => object! {
                "kind" => "resolve",
                "challenge_id" => challenge_id,
                "upheld" => *upheld,
                "receipt_signature_hex" => hex::encode(receipt_signature),
            },
            Self::Challenge {
                challenge_id,
                submission_id,
                finding_kind,
                evidence_refs,
                deposit,
            } => object! {
                "kind" => "challenge",
                "challenge_id" => challenge_id,
                "submission_id" => submission_id,
                "finding_kind" => finding_kind,
                "evidence_refs" => evidence_refs.clone(),
                "deposit_atoms" => *deposit,
            },
            Self::Advance => object! {"kind" => "advance"},
            Self::Settle => object! {"kind" => "settle"},
            Self::Cancel => object! {"kind" => "cancel"},
        }
    }
}

fn read_bounty(raw: &Json) -> Result<Bounty> {
    let owned = freeze_json(raw)?;
    let bounty = exact(&owned, &BOUNTY_FIELDS, "bounty")?;
    let terms = exact(&bounty["terms"], &TERMS_FIELDS, "terms")?;
    let policy = exact(&bounty["policy"], &POLICY_FIELDS, "policy")?;
    require_text(bounty, "schema", SCHEMA_MARKET_BOUNTY_V1)?;
    require_text(bounty, "payout_rule", FIRST_VALID)?;
    let waits = [
        time(terms, "deadline_epoch_s")?,
        time(terms, "challenge_window_seconds")?,
        time(policy, "challenge_resolution_seconds")?,
    ];
    if waits.map(u128::from).iter().sum::<u128>() >= u128::from(LAST_RECORDABLE_SECOND) {
        return Err(Error::value(
            "a pad could never record that the last waiting period is over",
        ));
    }
    let [deadline_epoch_s, challenge_window_seconds, challenge_resolution_seconds] = waits;
    Ok(Bounty {
        terms: BountyTerms::new(TermsFields {
            bounty_id: text(bounty, "bounty_id")?,
            sponsor_ref: reference(terms, "sponsor_ref")?,
            claim_ref: reference(terms, "claim_ref")?,
            context_ref: match terms["context_ref"] {
                Json::Null => None,
                _ => Some(reference(terms, "context_ref")?),
            },
            reward: atoms(terms, "reward_atoms")?,
            minimum_submission_bond: atoms(terms, "minimum_submission_bond_atoms")?,
            deadline_epoch_s,
            challenge_window_seconds,
            accepted_recipe_refs: refs(terms, "accepted_recipe_refs")?.into_iter().collect(),
            accepted_verifier_refs: refs(terms, "accepted_verifier_refs")?.into_iter().collect(),
        })?,
        policy: MarketPolicy::new(PolicyFields {
            minimum_bounty: atoms(policy, "minimum_bounty_atoms")?,
            minimum_submission_bond: atoms(policy, "minimum_submission_bond_atoms")?,
            minimum_challenge_deposit: atoms(policy, "minimum_challenge_deposit_atoms")?,
            slashable_findings: sorted_texts(policy, "slashable_findings")?
                .into_iter()
                .collect(),
            treasury_ref: text(policy, "treasury_ref")?,
            challenge_resolution_seconds,
            version: "popperpad/market-policy/v1".to_owned(),
        })?,
        asset: text(bounty, "asset")?,
    })
}

/// The event and its signature, which is still to be checked.
fn read_event(raw: &Json) -> Result<(MarketEvent, [u8; 64])> {
    let owned = freeze_json(raw)?;
    let fields = exact(&owned, &EVENT_FIELDS, "event")?;
    require_text(fields, "schema", SCHEMA_MARKET_EVENT_V1)?;
    let event = MarketEvent {
        bounty_ref: reference(fields, "bounty_ref")?,
        previous_ref: reference(fields, "previous_ref")?,
        occurred_at: time(fields, "occurred_at")?,
        action: EventAction::from_json(&fields["action"])?,
        signer_key: bytes(fields, "signer_key_hex")?,
    };
    let signature = bytes(fields, "signature_hex")?;
    if has_no_holder(&event.signer_key) {
        return Err(Error::value("anyone can sign under this signer_key"));
    }
    Ok((event, signature))
}

/// The object, if it has exactly these fields. The functions below read one of them by its name.
fn exact<'a>(value: &'a Json, fields: &[&str], name: &str) -> Result<&'a Map> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be an object")))?;
    if object.len() != fields.len() || !fields.iter().all(|field| object.contains_key(*field)) {
        return Err(Error::value(format!(
            "{name} must have exactly the fields {}",
            fields.join(", ")
        )));
    }
    Ok(object)
}

fn require_text(fields: &Map, name: &str, wanted: &str) -> Result<()> {
    if fields[name].as_str() == Some(wanted) {
        return Ok(());
    }
    Err(Error::value(format!("{name} must be {wanted}")))
}

fn text(fields: &Map, name: &str) -> Result<String> {
    let text = fields[name]
        .as_str()
        .filter(|text| !text.is_empty())
        .ok_or_else(|| Error::wrong_type(format!("{name} must be a non-empty string")))?;
    if is_too_long(text) {
        return Err(Error::value(format!(
            "{name} must have at most {MAX_TEXT} characters"
        )));
    }
    Ok(text.to_owned())
}

fn is_too_long(text: &str) -> bool {
    text.chars().nth(MAX_TEXT).is_some()
}

fn reference(fields: &Map, name: &str) -> Result<String> {
    as_ref(&fields[name])
        .map(str::to_owned)
        .ok_or_else(|| Error::value(format!("{name} must be sha256:<64hex>")))
}

fn refs(fields: &Map, name: &str) -> Result<Vec<String>> {
    let refs = sorted_texts(fields, name)?;
    if !refs.iter().all(|reference| is_ref(reference)) {
        return Err(Error::value(format!(
            "{name} must contain only sha256:<64hex>"
        )));
    }
    Ok(refs)
}

fn sorted_texts(fields: &Map, name: &str) -> Result<Vec<String>> {
    let items = fields[name]
        .as_array()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be an array")))?;
    if items.len() > MAX_ENTRIES {
        return Err(Error::value(format!(
            "{name} must hold at most {MAX_ENTRIES} entries"
        )));
    }
    let texts = items
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .filter(|texts| is_sorted_unique(texts))
        .ok_or_else(|| Error::value(format!("{name} must contain sorted, distinct strings")))?;
    if texts.iter().any(|text| is_too_long(text)) {
        return Err(Error::value(format!(
            "{name} must contain strings of at most {MAX_TEXT} characters"
        )));
    }
    Ok(texts)
}

fn atoms(fields: &Map, name: &str) -> Result<Amount> {
    let number = fields[name]
        .as_int()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be an integer")))?;
    Amount::from_int(number)
}

fn time(fields: &Map, name: &str) -> Result<u64> {
    fields[name]
        .as_u64()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be a time in whole seconds")))
}

fn flag(fields: &Map, name: &str) -> Result<bool> {
    fields[name]
        .as_bool()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be true or false")))
}

fn bytes<const SIZE: usize>(fields: &Map, name: &str) -> Result<[u8; SIZE]> {
    let mut bytes = [0; SIZE];
    fields[name]
        .as_str()
        .filter(|digits| !digits.contains(|digit: char| digit.is_ascii_uppercase()))
        .and_then(|digits| hex::decode_to_slice(digits, &mut bytes).ok())
        .map(|()| bytes)
        .ok_or_else(|| Error::value(format!("{name} must be {SIZE} bytes in lowercase hex")))
}
