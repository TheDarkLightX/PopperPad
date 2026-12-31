use super::fields::Fields;
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::market::{
    ChallengeVerdict, ChallengeVerifierStatement, StatementScope, SubmissionVerdict,
    SubmissionVerifierStatement, VerifierReceipt, VerifierStatement,
};
use crate::refinement::finite_state::closed;

/// The receipt that a command carries. It has exactly the fields of its schema.
pub fn parse_verifier_receipt_value(data: &Map) -> Result<VerifierReceipt> {
    require_exact_fields(
        data,
        &[
            "schema",
            "algorithm",
            "public_key_hex",
            "signature_hex",
            "statement",
        ],
        "verifier_receipt",
    )?;
    let text = |name: &str| data.get(name).and_then(Json::as_str);
    if text("schema") != Some("popperpad/market-verifier-receipt/v1") {
        return Err(Error::value("verifier_receipt schema mismatch"));
    }
    if text("algorithm") != Some("ed25519") {
        return Err(Error::value("verifier_receipt algorithm mismatch"));
    }
    let public_key = decode_lower_hex(text("public_key_hex"), 32, "public_key_hex")?;
    let signature = decode_lower_hex(text("signature_hex"), 64, "signature_hex")?;
    let statement = data
        .get("statement")
        .and_then(Json::as_object)
        .ok_or_else(|| Error::value("verifier_receipt.statement must be an object"))?;
    Ok(VerifierReceipt {
        statement: parse_verifier_statement(statement)?,
        public_key,
        signature,
    })
}

fn parse_verifier_statement(data: &Map) -> Result<VerifierStatement> {
    const PATH: &str = "verifier_receipt.statement";
    let fields = Fields(data);
    match data.get("schema").and_then(Json::as_str) {
        Some("popperpad/market-verifier-statement/submission/v1") => {
            require_exact_fields(
                data,
                &[
                    "schema",
                    "pre_state_hash",
                    "policy_hash",
                    "bounty_id",
                    "claim_ref",
                    "context_ref",
                    "submission_id",
                    "recipe_ref",
                    "evidence_refs",
                    "artifact_refs",
                    "outcome",
                ],
                PATH,
            )?;
            Ok(VerifierStatement::Submission(SubmissionVerifierStatement {
                scope: parse_scope(fields)?,
                submission_id: fields.text("submission_id")?,
                recipe_ref: fields.reference("recipe_ref")?,
                evidence_refs: fields.references("evidence_refs")?,
                artifact_refs: fields.references("artifact_refs")?,
                outcome: closed(
                    &fields.text("outcome")?.into(),
                    "SubmissionVerdict",
                    SubmissionVerdict::parse,
                )?,
            }))
        }
        Some("popperpad/market-verifier-statement/challenge/v1") => {
            require_exact_fields(
                data,
                &[
                    "schema",
                    "pre_state_hash",
                    "policy_hash",
                    "bounty_id",
                    "claim_ref",
                    "context_ref",
                    "challenge_id",
                    "submission_id",
                    "finding_kind",
                    "evidence_refs",
                    "outcome",
                ],
                PATH,
            )?;
            Ok(VerifierStatement::Challenge(ChallengeVerifierStatement {
                scope: parse_scope(fields)?,
                challenge_id: fields.text("challenge_id")?,
                submission_id: fields.text("submission_id")?,
                finding_kind: fields.text("finding_kind")?,
                evidence_refs: fields.references("evidence_refs")?,
                outcome: closed(
                    &fields.text("outcome")?.into(),
                    "ChallengeVerdict",
                    ChallengeVerdict::parse,
                )?,
            }))
        }
        _ => Err(Error::value("unsupported verifier statement schema")),
    }
}

fn parse_scope(fields: Fields) -> Result<StatementScope> {
    Ok(StatementScope {
        pre_state_hash: fields.reference("pre_state_hash")?,
        policy_hash: fields.reference("policy_hash")?,
        bounty_id: fields.text("bounty_id")?,
        claim_ref: fields.reference("claim_ref")?,
        context_ref: fields.optional_reference("context_ref")?,
    })
}

fn require_exact_fields(data: &Map, expected: &[&str], field_path: &str) -> Result<()> {
    let same = data.len() == expected.len() && expected.iter().all(|name| data.contains_key(*name));
    if same {
        return Ok(());
    }
    Err(Error::value(format!(
        "{field_path} has missing or unknown fields"
    )))
}

fn decode_lower_hex(text: Option<&str>, size: usize, name: &str) -> Result<Vec<u8>> {
    let is_lower = |text: &&str| !text.bytes().any(|byte| byte.is_ascii_uppercase());
    text.filter(is_lower)
        .and_then(|text| hex::decode(text).ok())
        .filter(|bytes| bytes.len() == size)
        .ok_or_else(|| {
            Error::value(format!(
                "verifier_receipt.{name} must be {} lowercase hex characters",
                size * 2
            ))
        })
}
