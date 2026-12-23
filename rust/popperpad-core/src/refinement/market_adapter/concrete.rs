use super::market_profile::{too_late, SingleSlotMarketProfileData};
use crate::error::{Error, Result};
use crate::json::Json;
use crate::market::{
    challenge_verifier_statement, is_id, reject, submission_verifier_statement, BountyPhase,
    BountyState, CancelBounty, ChallengeState, ChallengeStatus, MarketAction, MarketCommand,
    OpenBounty, OpenChallenge, Payout, RejectionCode, ResolveChallenge, SettleBounty,
    SubmissionState, SubmissionStatus, SubmitCandidate, VerifierStatement, VerifySubmission,
};
use crate::market_invariants::{
    field_violations, MarketStateViolation, MarketStateViolationCode as Code,
};
use crate::pyrepr::{repr_frozen, repr_str};
use crate::refinement::finite_state::{
    AbstractCommandKind, SingleSlotAbstractCommand, SingleSlotAbstractState, StateFields, TimeClass,
};
use crate::result::Reject;
use crate::values::Amount;
use num_bigint::{BigInt, BigUint};
use num_traits::ToPrimitive;
use std::collections::BTreeSet;

/// The only finding that a challenge in this model is about.
const FINDING_KIND: &str = "invalid_signature";

impl SingleSlotMarketProfileData {
    fn time_class_to_epoch(&self, class: TimeClass) -> Result<&BigInt> {
        let time = self.time_representatives.get(class.as_str());
        time.and_then(Json::as_int)
            .ok_or_else(|| Error::value(format!("no time representative for {}", class.as_str())))
    }

    fn epoch_to_time_class(&self, epoch: u64) -> Result<TimeClass> {
        let epoch = BigInt::from(epoch);
        let named = TimeClass::ALL
            .iter()
            .find(|class| self.time_class_to_epoch(**class).ok() == Some(&epoch));
        named
            .copied()
            .ok_or_else(|| Error::value(format!("no time class matches epoch {epoch}")))
    }

    /// The abstract state of a bounty. It leaves out submissions and challenges that the profile does not name.
    pub fn project_state(&self, concrete: &BountyState) -> Result<SingleSlotAbstractState> {
        let submission = concrete.submission(&self.submission_id);
        let challenge = concrete.challenge(&self.challenge_id);
        let atoms = |locked: Option<Amount>| BigUint::from(locked.unwrap_or_default().atoms());
        SingleSlotAbstractState::new(StateFields {
            phase: concrete.phase,
            escrow_atoms: atoms(Some(concrete.escrow_locked)),
            submission_status: submission.map(|it| it.status),
            submission_time_class: submission
                .map(|it| self.epoch_to_time_class(it.submitted_at))
                .transpose()?,
            bond_atoms: atoms(submission.map(|it| it.bond_locked)),
            challenge_status: challenge.map(|it| it.status),
            challenge_opened_time_class: challenge
                .map(|it| self.epoch_to_time_class(it.opened_at))
                .transpose()?,
            deposit_atoms: atoms(challenge.map(|it| it.deposit_locked)),
            payable: !concrete.payable_submission_ids.is_empty(),
            settled: concrete.phase == BountyPhase::Settled,
            processed_command_mask: 0,
        })
        .map(|state| self.with_processed_commands(state, concrete))
    }

    fn with_processed_commands(
        &self,
        state: SingleSlotAbstractState,
        concrete: &BountyState,
    ) -> SingleSlotAbstractState {
        let is_processed = |slot: &&AbstractCommandKind| {
            let id = self.command_ids.get(slot.as_str()).and_then(Json::as_str);
            id.is_some_and(|id| concrete.processed_command_ids.contains(id))
        };
        (AbstractCommandKind::ALL.iter().filter(is_processed))
            .fold(state, |state, slot| state.with_command_processed(*slot))
    }

    /// The bounty that an abstract state stands for. The inner error has the violations of a bounty with values that
    /// the market's types cannot hold.
    pub fn concretize_state(
        &self,
        state: &SingleSlotAbstractState,
    ) -> Result<Result<BountyState, Vec<MarketStateViolation>>> {
        let submission = self.concretize_submission(state)?;
        let challenge = self.concretize_challenge(state)?;
        let (submission, late_submission) = submission.unzip();
        let (challenge, late_challenge) = challenge.unzip();
        let escrow_locked = amount(&state.escrow_atoms)?;
        let processed: Vec<&Json> = AbstractCommandKind::ALL
            .iter()
            .filter(|slot| state.command_processed(**slot))
            .filter_map(|slot| self.command_ids.get(slot.as_str()))
            .collect();
        let terms = match &self.terms {
            Ok(terms) => terms.clone(),
            Err(violations) => return Ok(Err(violations.clone())),
        };
        let concrete = BountyState {
            terms,
            phase: state.phase,
            escrow_locked,
            submissions: submission.into_iter().collect(),
            challenges: challenge.into_iter().collect(),
            payable_submission_ids: Vec::from_iter(
                state.payable.then(|| self.submission_id.clone()),
            ),
            settlement_ref: state.settled.then(|| self.settlement_ref.clone()),
            // An id that is no text is as malformed as an empty one.
            processed_command_ids: (processed.iter())
                .map(|id| id.as_str().unwrap_or_default().to_owned())
                .collect::<BTreeSet<_>>(),
        };
        let (late_submission, late_challenge) =
            (late_submission.flatten(), late_challenge.flatten());
        let has_text_ids = processed.iter().all(|id| id.as_str().is_some());
        if late_submission.is_none() && late_challenge.is_none() && has_text_ids {
            return Ok(Ok(concrete));
        }
        // In each of the two lists the violation of the time is the last that a profile can cause.
        let [mut submissions, mut challenges, others] = field_violations(&concrete);
        submissions.extend(late_submission);
        challenges.extend(late_challenge);
        let reported = [submissions, challenges]
            .into_iter()
            .find(|violations| !violations.is_empty());
        Ok(Err(reported.unwrap_or(others)))
    }

    fn concretize_submission(
        &self,
        state: &SingleSlotAbstractState,
    ) -> Result<Option<(SubmissionState, Option<MarketStateViolation>)>> {
        let (Some(status), Some(class)) = (state.submission_status, state.submission_time_class)
        else {
            return Ok(None);
        };
        let submitted_at = self.time_class_to_epoch(class)?;
        let submission = SubmissionState {
            submission_id: self.submission_id.clone(),
            submitter_ref: self.submitter_ref.clone(),
            recipe_ref: self.recipe_ref.clone(),
            verifier_ref: self.verifier_ref.clone(),
            evidence_refs: self.evidence_refs.clone(),
            artifact_refs: self.artifact_refs.clone(),
            submitted_at: submitted_at.to_u64().unwrap_or_default(),
            status,
            bond_locked: amount(&state.bond_atoms)?,
            verifier_receipt_ref: (status != SubmissionStatus::Pending)
                .then(|| self.verifier_receipt_ref.clone()),
        };
        let late = too_late(
            submitted_at,
            Code::SubmissionSubmittedAt,
            "$.submissions[0].submitted_at",
        );
        Ok(Some((submission, late)))
    }

    fn concretize_challenge(
        &self,
        state: &SingleSlotAbstractState,
    ) -> Result<Option<(ChallengeState, Option<MarketStateViolation>)>> {
        let (Some(status), Some(class)) =
            (state.challenge_status, state.challenge_opened_time_class)
        else {
            return Ok(None);
        };
        let opened_at = self.time_class_to_epoch(class)?;
        let challenge = ChallengeState {
            challenge_id: self.challenge_id.clone(),
            submission_id: self.submission_id.clone(),
            challenger_ref: self.challenger_ref.clone(),
            finding_kind: FINDING_KIND.to_owned(),
            evidence_refs: self.challenge_evidence_refs.clone(),
            opened_at: opened_at.to_u64().unwrap_or_default(),
            status,
            deposit_locked: amount(&state.deposit_atoms)?,
            verifier_receipt_ref: (status != ChallengeStatus::Open)
                .then(|| self.challenge_receipt_ref.clone()),
        };
        let late = too_late(
            opened_at,
            Code::ChallengeOpenedAt,
            "$.challenges[0].opened_at",
        );
        Ok(Some((challenge, late)))
    }

    /// The market command that an abstract command stands for at a time. The inner error is the market's refusal of a
    /// command id or a time that its types cannot hold.
    pub fn concretize_command(
        &self,
        command: SingleSlotAbstractCommand,
        now_epoch_s: &BigInt,
        verifier_receipt_ref: Option<String>,
    ) -> Result<Result<MarketCommand, Reject>> {
        let command_id = self.command_id(command.kind())?;
        let action = self.concretize_action(command, verifier_receipt_ref)?;
        let invalid = |field, value| Ok(Err(reject(RejectionCode::InvalidCommand, field, value)));
        match (command_id, now_epoch_s.to_u64()) {
            (Json::Str(id), Some(now_epoch_s)) => Ok(Ok(MarketCommand {
                command_id: id.clone(),
                now_epoch_s,
                action,
            })),
            (Json::Str(id), None) if is_id(id) => invalid("now_epoch_s", now_epoch_s.to_string()),
            (Json::Str(id), None) => invalid("command_id", id.clone()),
            (id, _) => invalid("command_id", repr_frozen(id)),
        }
    }

    fn command_id(&self, slot: AbstractCommandKind) -> Result<&Json> {
        self.command_ids
            .get(slot.as_str())
            .ok_or_else(|| Error::new("KeyError", repr_str(slot.as_str())))
    }

    fn concretize_action(
        &self,
        command: SingleSlotAbstractCommand,
        verifier_receipt_ref: Option<String>,
    ) -> Result<MarketAction> {
        use SingleSlotAbstractCommand as Command;
        Ok(match command {
            Command::OpenBounty => MarketAction::OpenBounty(OpenBounty {
                sponsor_ref: self.sponsor_ref.clone(),
                funded: Amount::from_int(&self.reward_atoms)?,
            }),
            Command::SubmitCandidate => MarketAction::SubmitCandidate(SubmitCandidate {
                submission_id: self.submission_id.clone(),
                submitter_ref: self.submitter_ref.clone(),
                recipe_ref: self.recipe_ref.clone(),
                verifier_ref: self.verifier_ref.clone(),
                evidence_refs: self.evidence_refs.clone(),
                artifact_refs: self.artifact_refs.clone(),
                bond: Amount::from_int(&self.bond_atoms)?,
            }),
            Command::VerifySubmission { accepted } => {
                MarketAction::VerifySubmission(VerifySubmission {
                    submission_id: self.submission_id.clone(),
                    verifier_ref: self.verifier_ref.clone(),
                    verifier_receipt_ref: verifier_receipt_ref
                        .unwrap_or_else(|| self.verifier_receipt_ref.clone()),
                    accepted,
                })
            }
            Command::OpenChallenge => MarketAction::OpenChallenge(OpenChallenge {
                challenge_id: self.challenge_id.clone(),
                submission_id: self.submission_id.clone(),
                challenger_ref: self.challenger_ref.clone(),
                finding_kind: FINDING_KIND.to_owned(),
                evidence_refs: self.challenge_evidence_refs.clone(),
                deposit: Amount::from_int(&self.deposit_atoms)?,
            }),
            Command::ResolveChallenge { upheld } => {
                MarketAction::ResolveChallenge(ResolveChallenge {
                    challenge_id: self.challenge_id.clone(),
                    verifier_ref: self.verifier_ref.clone(),
                    verifier_receipt_ref: verifier_receipt_ref
                        .unwrap_or_else(|| self.challenge_receipt_ref.clone()),
                    upheld,
                })
            }
            Command::AdvanceBounty => MarketAction::AdvanceBounty,
            Command::SettleBounty => MarketAction::SettleBounty(SettleBounty {
                settlement_ref: self.settlement_ref.clone(),
                payouts: vec![Payout {
                    recipient_ref: self.submitter_ref.clone(),
                    submission_id: self.submission_id.clone(),
                    amount: Amount::from_int(&self.reward_atoms)?,
                }],
            }),
            Command::CancelBounty => MarketAction::CancelBounty(CancelBounty {
                sponsor_ref: self.sponsor_ref.clone(),
            }),
        })
    }

    /// What a verifier has to sign for a verdict, or `None` if the command needs no signature or its subject does not
    /// exist. Fails for a state or a policy that the market's types cannot hold, where the reference has a statement.
    pub fn verifier_statement_for_abstract_command(
        &self,
        state: &SingleSlotAbstractState,
        command: SingleSlotAbstractCommand,
    ) -> Result<Option<VerifierStatement>> {
        let concrete = self.concretize_state(state)?;
        self.command_id(command.kind())?;
        let action = self.concretize_action(command, None)?;
        if !matches!(
            (&action, state.submission_status, state.challenge_status),
            (MarketAction::VerifySubmission(_), Some(_), _)
                | (MarketAction::ResolveChallenge(_), _, Some(_))
        ) {
            return Ok(None);
        }
        let concrete = concrete.map_err(|violations| Error::value(violations[0].render()))?;
        let policy = (self.policy.as_ref()).map_err(|reject| Error::value(reject.to_string()))?;
        Ok(match &action {
            MarketAction::VerifySubmission(command) => concrete
                .submission(&command.submission_id)
                .map(|it| submission_verifier_statement(&concrete, command, policy, it))
                .map(VerifierStatement::Submission),
            MarketAction::ResolveChallenge(command) => concrete
                .challenge(&command.challenge_id)
                .map(|it| challenge_verifier_statement(&concrete, command, policy, it))
                .map(VerifierStatement::Challenge),
            _ => None,
        })
    }
}

fn amount(atoms: &BigUint) -> Result<Amount> {
    Amount::from_int(&BigInt::from(atoms.clone()))
}
