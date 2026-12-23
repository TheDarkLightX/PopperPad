use crate::{bytes, rejected, text, Answer};
use ed25519_dalek::{Signer, SigningKey};
use popperpad_core::codec::{canonical_json_bytes, sha256_bytes};
use popperpad_core::market::{self, *};
use popperpad_core::market_invariants::{market_state_violations, MarketStateViolation};
use popperpad_core::result::{Committed, Decision};
use popperpad_core::values::Amount;
use popperpad_core::verifier::{ed25519_verifier_ref, verify_ed25519_signature};
use popperpad_core::{object, Error, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    Ok(match (call, arguments) {
        ("precedence", []) => RejectionCode::ALL.to_vec().into(),
        ("terms", [terms]) => show_terms(read_terms(terms)?),
        ("policy", [policy]) => {
            let policy = read_policy(policy)?;
            vec![show_policy(&policy), market_policy_hash(&policy).into()].into()
        }
        ("state", [state]) => {
            let state = read_state(state)?;
            let violations: Vec<Json> = market_state_violations(&state)
                .iter()
                .map(show_violation)
                .collect();
            vec![Json::from(market_state_hash(&state)), violations.into()].into()
        }
        ("receipt", [receipt]) => {
            let receipt = read_receipt(receipt);
            let signed = verifier_statement_signing_bytes(&receipt.statement);
            vec![
                verifier_receipt_json(&receipt),
                verifier_receipt_ref(&receipt).into(),
                hex::encode(signed).into(),
                ed25519_verifier_ref(&receipt.public_key)?.into(),
            ]
            .into()
        }
        ("apply", [state, command, policy, receipts]) => {
            let evidence = MarketEvidence {
                verifier_receipts: items(receipts).iter().map(read_receipt).collect(),
            };
            let (state, policy) = (read_state(state)?, read_policy(policy)?);
            let decision = apply_market_command(&state, &read_command(command), &policy, &evidence);
            show_decision(&decision, market_state_json)
        }
        ("tour", [terms, policy, commands, moves]) => {
            let commands: Vec<_> = items(commands).iter().map(read_command).collect();
            tour(read_terms(terms)?, &read_policy(policy)?, &commands, moves)
        }
        ("verify_signature", [key, signature, message]) => {
            verify_ed25519_signature(&bytes(key), &bytes(signature), &bytes(message)).into()
        }
        _ => panic!("no such call: market.{call}"),
    })
}

/// Tries every command in every state of a tour. The reference's side explains the arguments and the answer.
fn tour(
    terms: BountyTerms,
    policy: &MarketPolicy,
    commands: &[MarketCommand],
    moves: &Json,
) -> Json {
    let mut states = vec![initial_bounty(terms)];
    let mut answers = Vec::new();
    for (at, onward) in items(moves).iter().enumerate() {
        let state = &states[at];
        let decisions: Vec<_> = commands
            .iter()
            .map(|command| attempt(state, command.clone(), policy))
            .collect();
        let outcomes: Vec<_> = decisions.iter().map(outcome).collect();
        let shown = decisions
            .iter()
            .map(|it| show_decision(it, market_state_json));
        let everything = Json::Array(shown.collect());
        let everything = canonical_json_bytes(&everything).expect("a decision has no floats");
        answers.push(Json::from(vec![
            market_state_hash(state).into(),
            Json::from(outcomes),
            sha256_bytes(&everything).into(),
        ]));
        for number in items(onward) {
            let number = number.as_u64().expect("the number of a command") as usize;
            let accepted = decisions[number].as_ref().expect("a move is accepted");
            states.push(accepted.next_state.clone());
        }
    }
    answers.into()
}

/// The decision on a command, with a signed receipt if it is a verdict on something that the state holds.
fn attempt(
    state: &BountyState,
    mut command: MarketCommand,
    policy: &MarketPolicy,
) -> MarketDecision {
    let statement = match &command.action {
        MarketAction::VerifySubmission(action) => state
            .submission(&action.submission_id)
            .map(|it| submission_verifier_statement(state, action, policy, it))
            .map(VerifierStatement::Submission),
        MarketAction::ResolveChallenge(action) => state
            .challenge(&action.challenge_id)
            .map(|it| challenge_verifier_statement(state, action, policy, it))
            .map(VerifierStatement::Challenge),
        _ => None,
    };
    let verifier_receipts: Vec<_> = statement.into_iter().map(sign).collect();
    if let (
        [receipt],
        MarketAction::VerifySubmission(VerifySubmission {
            verifier_receipt_ref,
            ..
        })
        | MarketAction::ResolveChallenge(ResolveChallenge {
            verifier_receipt_ref,
            ..
        }),
    ) = (&verifier_receipts[..], &mut command.action)
    {
        *verifier_receipt_ref = market::verifier_receipt_ref(receipt);
    }
    apply_market_command(
        state,
        &command,
        policy,
        &MarketEvidence { verifier_receipts },
    )
}

fn sign(statement: VerifierStatement) -> VerifierReceipt {
    let key = SigningKey::from_bytes(&[1; 32]);
    let signature = key.sign(&verifier_statement_signing_bytes(&statement));
    VerifierReceipt {
        statement,
        public_key: key.verifying_key().to_bytes().to_vec(),
        signature: signature.to_bytes().to_vec(),
    }
}

fn outcome(decision: &MarketDecision) -> String {
    match decision {
        Ok(committed) => committed.receipt.event_kind.to_owned(),
        Err(reject) => format!("{} {}", reject.code, text(&reject.details["field"])),
    }
}

pub(super) fn show_decision<State>(
    decision: &Decision<State, MarketEffect, TransitionReceipt>,
    show_state: impl Fn(&State) -> Json,
) -> Json {
    match decision {
        Err(reject) => rejected(reject.clone()),
        Ok(Committed {
            next_state,
            effects,
            receipt,
            failure,
        }) => object! {
            "next_state" => show_state(next_state),
            "effects" => show_effects(effects),
            "receipt" => show_receipt(receipt),
            "failure" => failure.clone().map(rejected),
        },
    }
}

pub(super) fn show_effects(effects: &[MarketEffect]) -> Json {
    effects
        .iter()
        .map(MarketEffect::as_json)
        .collect::<Vec<_>>()
        .into()
}

fn show_receipt(receipt: &TransitionReceipt) -> Json {
    object! {
        "version" => receipt.version,
        "bounty_id" => &receipt.bounty_id,
        "command_id" => &receipt.command_id,
        "event_kind" => receipt.event_kind,
        "occurred_at" => receipt.occurred_at,
        "previous_phase" => receipt.previous_phase,
        "next_phase" => receipt.next_phase,
        "command_hash" => &receipt.command_hash,
        "state_hash" => &receipt.state_hash,
        "effect_plan_hash" => &receipt.effect_plan_hash,
    }
}

pub(super) fn show_terms(terms: BountyTerms) -> Json {
    get(&market_state_json(&initial_bounty(terms)), "terms").clone()
}

pub(super) fn show_policy(policy: &MarketPolicy) -> Json {
    object! {
        "minimum_bounty_atoms" => policy.minimum_bounty,
        "minimum_submission_bond_atoms" => policy.minimum_submission_bond,
        "minimum_challenge_deposit_atoms" => policy.minimum_challenge_deposit,
        "slashable_findings" => policy.slashable_findings.iter().collect::<Vec<_>>(),
        "treasury_ref" => &policy.treasury_ref,
        "challenge_resolution_seconds" => policy.challenge_resolution_seconds,
        "version" => &policy.version,
    }
}

fn show_violation(violation: &MarketStateViolation) -> Json {
    vec![violation.as_json(), violation.render().into()].into()
}

pub(super) fn read_state(data: &Json) -> Result<BountyState, Error> {
    Ok(BountyState {
        terms: read_terms(get(data, "terms"))?,
        phase: BountyPhase::parse(text(get(data, "phase"))).expect("a phase"),
        escrow_locked: amount(data, "escrow_locked_atoms"),
        submissions: items(get(data, "submissions"))
            .iter()
            .map(read_submission)
            .collect(),
        challenges: items(get(data, "challenges"))
            .iter()
            .map(read_challenge)
            .collect(),
        payable_submission_ids: strings(data, "payable_submission_ids"),
        settlement_ref: optional(data, "settlement_ref"),
        processed_command_ids: strings(data, "processed_command_ids"),
    })
}

fn read_terms(data: &Json) -> Result<BountyTerms, Error> {
    BountyTerms::new(TermsFields {
        bounty_id: string(data, "bounty_id"),
        sponsor_ref: string(data, "sponsor_ref"),
        claim_ref: string(data, "claim_ref"),
        context_ref: optional(data, "context_ref"),
        reward: amount(data, "reward_atoms"),
        minimum_submission_bond: amount(data, "minimum_submission_bond_atoms"),
        deadline_epoch_s: time(data, "deadline_epoch_s"),
        challenge_window_seconds: time(data, "challenge_window_seconds"),
        accepted_recipe_refs: strings(data, "accepted_recipe_refs"),
        accepted_verifier_refs: strings(data, "accepted_verifier_refs"),
    })
}

/// A field that is missing keeps its default.
fn read_policy(data: &Json) -> Result<MarketPolicy, Error> {
    let mut fields = PolicyFields::with_findings(strings(data, "slashable_findings"));
    fields.minimum_bounty = amount(data, "minimum_bounty_atoms");
    fields.minimum_submission_bond = amount(data, "minimum_submission_bond_atoms");
    fields.minimum_challenge_deposit = amount(data, "minimum_challenge_deposit_atoms");
    if data.get("treasury_ref").is_some() {
        fields.treasury_ref = string(data, "treasury_ref");
    }
    if data.get("challenge_resolution_seconds").is_some() {
        fields.challenge_resolution_seconds = time(data, "challenge_resolution_seconds");
    }
    if data.get("version").is_some() {
        fields.version = string(data, "version");
    }
    MarketPolicy::new(fields)
}

fn read_submission(data: &Json) -> SubmissionState {
    SubmissionState {
        submission_id: string(data, "submission_id"),
        submitter_ref: string(data, "submitter_ref"),
        recipe_ref: string(data, "recipe_ref"),
        verifier_ref: string(data, "verifier_ref"),
        evidence_refs: strings(data, "evidence_refs"),
        artifact_refs: strings(data, "artifact_refs"),
        submitted_at: time(data, "submitted_at"),
        status: SubmissionStatus::parse(text(get(data, "status"))).expect("a status"),
        bond_locked: amount(data, "bond_locked_atoms"),
        verifier_receipt_ref: optional(data, "verifier_receipt_ref"),
    }
}

fn read_challenge(data: &Json) -> ChallengeState {
    ChallengeState {
        challenge_id: string(data, "challenge_id"),
        submission_id: string(data, "submission_id"),
        challenger_ref: string(data, "challenger_ref"),
        finding_kind: string(data, "finding_kind"),
        evidence_refs: strings(data, "evidence_refs"),
        opened_at: time(data, "opened_at"),
        status: ChallengeStatus::parse(text(get(data, "status"))).expect("a status"),
        deposit_locked: amount(data, "deposit_locked_atoms"),
        verifier_receipt_ref: optional(data, "verifier_receipt_ref"),
    }
}

fn read_command(data: &Json) -> MarketCommand {
    let action = match text(get(data, "kind")) {
        "open_bounty" => MarketAction::OpenBounty(OpenBounty {
            sponsor_ref: string(data, "sponsor_ref"),
            funded: amount(data, "funded_atoms"),
        }),
        "submit_candidate" => MarketAction::SubmitCandidate(SubmitCandidate {
            submission_id: string(data, "submission_id"),
            submitter_ref: string(data, "submitter_ref"),
            recipe_ref: string(data, "recipe_ref"),
            verifier_ref: string(data, "verifier_ref"),
            evidence_refs: strings(data, "evidence_refs"),
            artifact_refs: strings(data, "artifact_refs"),
            bond: amount(data, "bond_atoms"),
        }),
        "verify_submission" => MarketAction::VerifySubmission(VerifySubmission {
            submission_id: string(data, "submission_id"),
            verifier_ref: string(data, "verifier_ref"),
            verifier_receipt_ref: string(data, "verifier_receipt_ref"),
            accepted: flag(data, "accepted"),
        }),
        "open_challenge" => MarketAction::OpenChallenge(OpenChallenge {
            challenge_id: string(data, "challenge_id"),
            submission_id: string(data, "submission_id"),
            challenger_ref: string(data, "challenger_ref"),
            finding_kind: string(data, "finding_kind"),
            evidence_refs: strings(data, "evidence_refs"),
            deposit: amount(data, "deposit_atoms"),
        }),
        "resolve_challenge" => MarketAction::ResolveChallenge(ResolveChallenge {
            challenge_id: string(data, "challenge_id"),
            verifier_ref: string(data, "verifier_ref"),
            verifier_receipt_ref: string(data, "verifier_receipt_ref"),
            upheld: flag(data, "upheld"),
        }),
        "advance_bounty" => MarketAction::AdvanceBounty,
        "settle_bounty" => MarketAction::SettleBounty(SettleBounty {
            settlement_ref: string(data, "settlement_ref"),
            payouts: items(get(data, "payouts"))
                .iter()
                .map(|payout| Payout {
                    recipient_ref: string(payout, "recipient_ref"),
                    submission_id: string(payout, "submission_id"),
                    amount: amount(payout, "amount_atoms"),
                })
                .collect(),
        }),
        "cancel_bounty" => MarketAction::CancelBounty(CancelBounty {
            sponsor_ref: string(data, "sponsor_ref"),
        }),
        kind => panic!("no such command: {kind}"),
    };
    MarketCommand {
        command_id: string(data, "command_id"),
        now_epoch_s: time(data, "now_epoch_s"),
        action,
    }
}

fn read_receipt(data: &Json) -> VerifierReceipt {
    let statement = get(data, "statement");
    let scope = StatementScope {
        pre_state_hash: string(statement, "pre_state_hash"),
        policy_hash: string(statement, "policy_hash"),
        bounty_id: string(statement, "bounty_id"),
        claim_ref: string(statement, "claim_ref"),
        context_ref: optional(statement, "context_ref"),
    };
    let submission_id = string(statement, "submission_id");
    let evidence_refs = strings(statement, "evidence_refs");
    let outcome = text(get(statement, "outcome"));
    let statement = if statement.get("challenge_id").is_some() {
        VerifierStatement::Challenge(ChallengeVerifierStatement {
            scope,
            challenge_id: string(statement, "challenge_id"),
            submission_id,
            finding_kind: string(statement, "finding_kind"),
            evidence_refs,
            outcome: ChallengeVerdict::parse(outcome).expect("a verdict"),
        })
    } else {
        VerifierStatement::Submission(SubmissionVerifierStatement {
            scope,
            submission_id,
            recipe_ref: string(statement, "recipe_ref"),
            evidence_refs,
            artifact_refs: strings(statement, "artifact_refs"),
            outcome: SubmissionVerdict::parse(outcome).expect("a verdict"),
        })
    };
    VerifierReceipt {
        statement,
        public_key: bytes(get(data, "public_key_hex")),
        signature: bytes(get(data, "signature_hex")),
    }
}

fn get<'a>(data: &'a Json, name: &str) -> &'a Json {
    data.get(name).unwrap_or_else(|| panic!("no field {name}"))
}

fn items(data: &Json) -> &[Json] {
    data.as_array().expect("a list")
}

fn string(data: &Json, name: &str) -> String {
    text(get(data, name)).to_owned()
}

fn optional(data: &Json, name: &str) -> Option<String> {
    let value = get(data, name);
    (!value.is_null()).then(|| text(value).to_owned())
}

fn strings<T: FromIterator<String>>(data: &Json, name: &str) -> T {
    let texts = items(get(data, name)).iter();
    texts.map(|item| text(item).to_owned()).collect()
}

fn flag(data: &Json, name: &str) -> bool {
    get(data, name).as_bool().expect("a boolean")
}

fn time(data: &Json, name: &str) -> u64 {
    get(data, name).as_u64().expect("a time")
}

fn amount(data: &Json, name: &str) -> Amount {
    Amount::from_json(get(data, name)).expect("an amount")
}
