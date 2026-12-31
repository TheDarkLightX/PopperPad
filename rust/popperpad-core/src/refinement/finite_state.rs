//! The abstract state of a market with one submission and one challenge, and the abstract commands.
//!
//! A state names no identity, no reference and no time. A profile supplies those. What is left has finitely many
//! values, so every state that commands can reach can be visited.

use crate::codec::canonical_hash;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::market::{BountyPhase, ChallengeStatus, SubmissionStatus};
use crate::pyrepr::{repr, repr_frozen};
use crate::refs::closed_text;
use num_bigint::{BigInt, BigUint};
use std::ops::Deref;

pub const STATE_HASH_DOMAIN: &str = "popperpad-market-abstract-state/v1";

closed_text!(
    /// Each kind has one slot in the mask of processed commands, in this order.
    AbstractCommandKind {
        OpenBounty = "open_bounty",
        SubmitCandidate = "submit_candidate",
        VerifySubmission = "verify_submission",
        OpenChallenge = "open_challenge",
        ResolveChallenge = "resolve_challenge",
        AdvanceBounty = "advance_bounty",
        SettleBounty = "settle_bounty",
        CancelBounty = "cancel_bounty",
    }
);
closed_text!(
    /// The times that the market tells apart. A profile has one representative of each.
    TimeClass {
        PreDeadline = "pre_deadline",
        AtDeadline = "at_deadline",
        ChallengeWindow = "challenge_window",
        PostChallengeWindow = "post_challenge_window",
        PostResolutionDeadline = "post_resolution_deadline",
    }
);

const NONE: &str = "none";
const STATE_FIELDS: [&str; 11] = [
    "bond_atoms",
    "challenge_opened_time_class",
    "challenge_status",
    "deposit_atoms",
    "escrow_atoms",
    "payable",
    "phase",
    "processed_command_mask",
    "settled",
    "submission_status",
    "submission_time_class",
];

impl AbstractCommandKind {
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// What a [`SingleSlotAbstractState`] is made of. The phases and statuses are those of the market.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateFields {
    pub phase: BountyPhase,
    pub escrow_atoms: BigUint,
    pub submission_status: Option<SubmissionStatus>,
    pub submission_time_class: Option<TimeClass>,
    pub bond_atoms: BigUint,
    pub challenge_status: Option<ChallengeStatus>,
    /// The deadline of a challenge follows from the time at which it was opened.
    pub challenge_opened_time_class: Option<TimeClass>,
    pub deposit_atoms: BigUint,
    pub payable: bool,
    pub settled: bool,
    pub processed_command_mask: u8,
}

/// An abstract state in which a submission or a challenge has a time exactly if it exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingleSlotAbstractState(StateFields);

impl Deref for SingleSlotAbstractState {
    type Target = StateFields;

    fn deref(&self) -> &StateFields {
        &self.0
    }
}

impl SingleSlotAbstractState {
    pub fn new(fields: StateFields) -> Result<Self> {
        check_time(
            fields.submission_status.is_some(),
            fields.submission_time_class,
            "submission_time_class must be none when submission_status is none",
            "submission_time_class must not be none when submission exists",
        )?;
        check_time(
            fields.challenge_status.is_some(),
            fields.challenge_opened_time_class,
            "challenge_opened_time_class must be none when challenge_status is none",
            "challenge_opened_time_class must not be none when challenge exists",
        )?;
        Ok(Self(fields))
    }

    #[must_use]
    pub fn command_processed(&self, slot: AbstractCommandKind) -> bool {
        self.processed_command_mask & slot.bit() != 0
    }

    #[must_use]
    pub fn with_command_processed(mut self, slot: AbstractCommandKind) -> Self {
        self.0.processed_command_mask |= slot.bit();
        self
    }

    #[must_use]
    pub fn as_json(&self) -> Map {
        let atoms = |amount: &BigUint| Json::from(BigInt::from(amount.clone()));
        let time = |class: Option<TimeClass>| Json::from(class.map_or(NONE, TimeClass::as_str));
        let submission_status = self.submission_status.map_or(NONE, |it| it.as_str());
        let challenge_status = self.challenge_status.map_or(NONE, |it| it.as_str());
        Map::from_iter(
            [
                ("phase", self.phase.into()),
                ("escrow_atoms", atoms(&self.escrow_atoms)),
                ("submission_status", submission_status.into()),
                ("submission_time_class", time(self.submission_time_class)),
                ("bond_atoms", atoms(&self.bond_atoms)),
                ("challenge_status", challenge_status.into()),
                (
                    "challenge_opened_time_class",
                    time(self.challenge_opened_time_class),
                ),
                ("deposit_atoms", atoms(&self.deposit_atoms)),
                ("payable", self.payable.into()),
                ("settled", self.settled.into()),
                (
                    "processed_command_mask",
                    u64::from(self.processed_command_mask).into(),
                ),
            ]
            .map(|(name, value)| (name.to_owned(), value)),
        )
    }

    pub fn from_json(data: &Map) -> Result<Self> {
        require_exact_fields(data, &STATE_FIELDS, "state")?;
        let field = |name: &str| data.get(name).unwrap_or(&Json::Null);
        let time = |name| closed_or_none(field(name), "TimeClassOrNone", TimeClass::parse);

        let phase = closed(field("phase"), "AbstractPhase", BountyPhase::parse)?;
        let submission_status = closed_or_none(
            field("submission_status"),
            "AbstractSubmissionStatus",
            SubmissionStatus::parse,
        )?;
        let submission_time_class = time("submission_time_class")?;
        let challenge_status = closed_or_none(
            field("challenge_status"),
            "AbstractChallengeStatus",
            ChallengeStatus::parse,
        )?;
        let challenge_opened_time_class = time("challenge_opened_time_class")?;
        Self::new(StateFields {
            phase,
            submission_status,
            submission_time_class,
            challenge_status,
            challenge_opened_time_class,
            escrow_atoms: atoms(field("escrow_atoms"), "escrow_atoms")?,
            bond_atoms: atoms(field("bond_atoms"), "bond_atoms")?,
            deposit_atoms: atoms(field("deposit_atoms"), "deposit_atoms")?,
            payable: flag(field("payable"), "payable")?,
            settled: flag(field("settled"), "settled")?,
            processed_command_mask: mask(field("processed_command_mask"))?,
        })
    }
}

fn check_time(exists: bool, time: Option<TimeClass>, extra: &str, missing: &str) -> Result<()> {
    match (exists, time) {
        (false, Some(_)) => Err(Error::value(extra)),
        (true, None) => Err(Error::value(missing)),
        _ => Ok(()),
    }
}

fn require_exact_fields(data: &Map, expected: &[&str], field_path: &str) -> Result<()> {
    let unknown = unknown_fields(data, expected);
    if !unknown.is_empty() {
        return Err(Error::value(format!(
            "{field_path} contains unknown fields: {}",
            repr(&unknown.into())
        )));
    }
    let missing: Vec<&str> = (expected.iter().copied())
        .filter(|name| !data.contains_key(*name))
        .collect();
    if !missing.is_empty() {
        return Err(Error::value(format!(
            "{field_path} is missing required fields: {}",
            repr(&missing.into())
        )));
    }
    Ok(())
}

fn unknown_fields<'a>(data: &'a Map, expected: &[&str]) -> Vec<&'a str> {
    let names = data.keys().map(String::as_str);
    let mut unknown: Vec<&str> = names.filter(|name| !expected.contains(name)).collect();
    unknown.sort_unstable();
    unknown
}

/// The alternative that a text names. `kind` is the reference's name of the type.
pub(super) fn closed<T>(
    value: &Json,
    kind: &str,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<T> {
    let parsed = value.as_str().and_then(parse);
    parsed.ok_or_else(|| Error::value(format!("{} is not a valid {kind}", repr_frozen(value))))
}

fn closed_or_none<T>(
    value: &Json,
    kind: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>> {
    closed(value, kind, |text| match text {
        NONE => Some(None),
        text => parse(text).map(Some),
    })
}

fn atoms(value: &Json, name: &str) -> Result<BigUint> {
    let atoms = value
        .as_int()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be an integer")))?;
    atoms
        .to_biguint()
        .ok_or_else(|| Error::value(format!("{name} must be non-negative")))
}

fn flag(value: &Json, name: &str) -> Result<bool> {
    value
        .as_bool()
        .ok_or_else(|| Error::wrong_type(format!("{name} must be a bool")))
}

fn mask(value: &Json) -> Result<u8> {
    let mask = value
        .as_int()
        .ok_or_else(|| Error::wrong_type("processed_command_mask must be an integer"))?;
    u8::try_from(mask).map_err(|_| Error::value("processed_command_mask out of range"))
}

#[must_use]
pub fn abstract_state_hash(state: &SingleSlotAbstractState) -> String {
    canonical_hash(STATE_HASH_DOMAIN, &state.as_json().into())
        .expect("a state is flat, without floats")
}

/// Fail unless every amount is within the bound that a profile declares.
pub fn validate_state_bounds(
    state: &SingleSlotAbstractState,
    reward_atoms: &BigInt,
    bond_atoms: &BigInt,
    deposit_atoms: &BigInt,
) -> Result<()> {
    for (name, atoms, limit_name, limit) in [
        (
            "escrow_atoms",
            &state.escrow_atoms,
            "reward_atoms",
            reward_atoms,
        ),
        (
            "bond_atoms",
            &state.bond_atoms,
            "profile bond_atoms",
            bond_atoms,
        ),
        (
            "deposit_atoms",
            &state.deposit_atoms,
            "profile deposit_atoms",
            deposit_atoms,
        ),
    ] {
        if BigInt::from(atoms.clone()) > *limit {
            return Err(Error::value(format!(
                "{name} {atoms} exceeds {limit_name} {limit}"
            )));
        }
    }
    Ok(())
}

/// A draft without any activity.
#[must_use]
pub fn initial_abstract_state() -> SingleSlotAbstractState {
    SingleSlotAbstractState(StateFields {
        phase: BountyPhase::Draft,
        escrow_atoms: BigUint::ZERO,
        submission_status: None,
        submission_time_class: None,
        bond_atoms: BigUint::ZERO,
        challenge_status: None,
        challenge_opened_time_class: None,
        deposit_atoms: BigUint::ZERO,
        payable: false,
        settled: false,
        processed_command_mask: 0,
    })
}

/// A command without identities, references or a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleSlotAbstractCommand {
    OpenBounty,
    SubmitCandidate,
    VerifySubmission { accepted: bool },
    OpenChallenge,
    ResolveChallenge { upheld: bool },
    AdvanceBounty,
    SettleBounty,
    CancelBounty,
}

impl SingleSlotAbstractCommand {
    /// Every command, in the order of the slots.
    pub const ALL: [Self; 10] = [
        Self::OpenBounty,
        Self::SubmitCandidate,
        Self::VerifySubmission { accepted: true },
        Self::VerifySubmission { accepted: false },
        Self::OpenChallenge,
        Self::ResolveChallenge { upheld: true },
        Self::ResolveChallenge { upheld: false },
        Self::AdvanceBounty,
        Self::SettleBounty,
        Self::CancelBounty,
    ];

    #[must_use]
    pub const fn kind(self) -> AbstractCommandKind {
        match self {
            Self::OpenBounty => AbstractCommandKind::OpenBounty,
            Self::SubmitCandidate => AbstractCommandKind::SubmitCandidate,
            Self::VerifySubmission { .. } => AbstractCommandKind::VerifySubmission,
            Self::OpenChallenge => AbstractCommandKind::OpenChallenge,
            Self::ResolveChallenge { .. } => AbstractCommandKind::ResolveChallenge,
            Self::AdvanceBounty => AbstractCommandKind::AdvanceBounty,
            Self::SettleBounty => AbstractCommandKind::SettleBounty,
            Self::CancelBounty => AbstractCommandKind::CancelBounty,
        }
    }

    #[must_use]
    pub fn as_json(self) -> Map {
        let mut fields = Map::from([("kind".to_owned(), self.kind().into())]);
        match self {
            Self::VerifySubmission { accepted } => {
                fields.insert("accepted".to_owned(), accepted.into());
            }
            Self::ResolveChallenge { upheld } => {
                fields.insert("upheld".to_owned(), upheld.into());
            }
            _ => {}
        }
        fields
    }

    pub fn from_json(data: &Map) -> Result<Self> {
        use AbstractCommandKind as Kind;
        let kind = data
            .get("kind")
            .ok_or_else(|| Error::new("KeyError", "'kind'"))?;
        let kind = closed(kind, "AbstractCommandKind", Kind::parse)?;
        let unknown = unknown_fields(data, &["kind", "accepted", "upheld"]);
        if !unknown.is_empty() {
            return Err(Error::value(format!(
                "command contains unknown fields: {}",
                repr(&unknown.into())
            )));
        }
        for (name, owner) in [
            ("accepted", Kind::VerifySubmission),
            ("upheld", Kind::ResolveChallenge),
        ] {
            if kind != owner && data.contains_key(name) {
                return Err(Error::value(format!(
                    "{name} is not applicable to {}",
                    kind.as_str()
                )));
            }
        }
        Ok(match kind {
            Kind::OpenBounty => Self::OpenBounty,
            Kind::SubmitCandidate => Self::SubmitCandidate,
            Kind::VerifySubmission => Self::VerifySubmission {
                accepted: verdict(data, "accepted", kind)?,
            },
            Kind::OpenChallenge => Self::OpenChallenge,
            Kind::ResolveChallenge => Self::ResolveChallenge {
                upheld: verdict(data, "upheld", kind)?,
            },
            Kind::AdvanceBounty => Self::AdvanceBounty,
            Kind::SettleBounty => Self::SettleBounty,
            Kind::CancelBounty => Self::CancelBounty,
        })
    }
}

fn verdict(data: &Map, name: &str, kind: AbstractCommandKind) -> Result<bool> {
    match data.get(name) {
        Some(Json::Bool(verdict)) => Ok(*verdict),
        None | Some(Json::Null) => Err(Error::value(format!("{} requires {name}", kind.as_str()))),
        Some(_) => Err(Error::wrong_type(format!("{name} must be null or bool"))),
    }
}
