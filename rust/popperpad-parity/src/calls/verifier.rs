use crate::arguments::{map, optional_text, texts};
use crate::{bytes, rejected, text, Answer};
use popperpad_core::verifier::{ed25519_verifier_ref, verify_ed25519_signature};
use popperpad_core::verifier_receipts::{
    admit_authenticated_verifier_receipt, parse_verifier_receipt_object, verifier_key_ref,
    verifier_receipt_object, verifier_statement_json, verifier_statement_signing_bytes,
    AcceptedReceipts, AuthenticatedVerifierReceiptV1, BindingFields, ReceiptSignatureAlgorithm,
    StatementFields, TrustedVerifierV1, TruthReceiptBinding, VerifierReceiptV1, VerifierResult,
    VerifierStatementV1,
};
use popperpad_core::{object, Error, Json};

const ED25519: ReceiptSignatureAlgorithm = ReceiptSignatureAlgorithm::Ed25519;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    let first = &arguments[0];
    Ok(match call {
        "ed25519_verifier_ref" => ed25519_verifier_ref(&bytes(first))?.into(),
        "verify_ed25519_signature" => {
            let [key, signature, message] = [0, 1, 2].map(|index| bytes(&arguments[index]));
            verify_ed25519_signature(&key, &signature, &message).into()
        }
        "verifier_key_ref" => verifier_key_ref(ED25519, &bytes(first))?.into(),
        "trusted_verifier" => {
            let key = bytes(&arguments[1]);
            shown_verifier(&TrustedVerifierV1::new(
                text(first).to_owned(),
                ED25519,
                &key,
            )?)
        }
        "statement" => {
            let statement = statement(first)?;
            let signed = hex::encode(verifier_statement_signing_bytes(&statement));
            vec![
                shown_statement(&statement),
                verifier_statement_json(&statement),
                signed.into(),
            ]
            .into()
        }
        "binding" => {
            let binding = TruthReceiptBinding::new(binding(first))?;
            shown_binding(binding.fields())
        }
        "verifier_receipt_object" => verifier_receipt_object(&receipt(first)?),
        "parse_verifier_receipt_object" => parse_verifier_receipt_object(first)
            .map_or_else(rejected, |receipt| shown_receipt(&receipt)),
        "admit_authenticated_verifier_receipt" => admit(arguments)?,
        _ => panic!("no such call: verifier.{call}"),
    })
}

fn admit(arguments: &[Json]) -> Answer {
    let root = text(&arguments[1]).to_owned();
    let authenticated = AuthenticatedVerifierReceiptV1::new(receipt(&arguments[0])?, root)?;
    let binding = TruthReceiptBinding::new(binding(&arguments[2]))?;
    let names = map(&arguments[3]);
    let accepted = AcceptedReceipts {
        verifier_ids: &texts::<Vec<_>>(&names["trusted_verifier_ids"]),
        verifier_versions: &texts::<Vec<_>>(&names["accepted_versions"]),
        policy_hashes: &texts::<Vec<_>>(&names["accepted_policy_hashes"]),
        toolchain_hashes: &texts::<Vec<_>>(&names["accepted_toolchain_hashes"]),
    };
    let decision = admit_authenticated_verifier_receipt(&authenticated, &binding, &accepted);
    Ok(decision.map_or_else(rejected, |admitted| {
        object! {
            "next_state" => shown_statement(&admitted.next_state),
            "effects" => Vec::<Json>::new(),
            "receipt" => object! {
                "receipt" => shown_receipt(admitted.receipt.receipt()),
                "receipt_root" => admitted.receipt.receipt_root(),
            },
        }
    }))
}

fn binding(value: &Json) -> BindingFields {
    let fields = map(value);
    let owned = |name: &str| text(&fields[name]).to_owned();
    BindingFields {
        claim_ref: owned("claim_ref"),
        context_ref: optional_text(&fields["context_ref"]).map(str::to_owned),
        recipe_ref: owned("recipe_ref"),
        evidence_ref: owned("evidence_ref"),
        edge_ref: owned("edge_ref"),
        input_roots: texts(&fields["input_roots"]),
        result: VerifierResult::parse(text(&fields["result"])).expect("a result"),
        output_roots: texts(&fields["output_roots"]),
    }
}

fn statement(value: &Json) -> Result<VerifierStatementV1, Error> {
    let fields = map(value);
    let owned = |name: &str| text(&fields[name]).to_owned();
    VerifierStatementV1::new(StatementFields {
        binding: binding(value),
        verifier_id: owned("verifier_id"),
        verifier_version: owned("verifier_version"),
        policy_hash: owned("policy_hash"),
        toolchain_hash: owned("toolchain_hash"),
    })
}

fn receipt(value: &Json) -> Result<VerifierReceiptV1, Error> {
    let fields = map(value);
    VerifierReceiptV1::new(
        statement(&fields["statement"])?,
        text(&fields["signer_key_id"]).to_owned(),
        ED25519,
        &bytes(&fields["signature"]),
    )
}

pub fn shown_verifier(verifier: &TrustedVerifierV1) -> Json {
    object! {
        "key_id" => verifier.key_id(),
        "algorithm" => verifier.algorithm(),
        "public_key" => hex::encode(verifier.public_key()),
    }
}

fn shown_binding(binding: &BindingFields) -> Json {
    object! {
        "claim_ref" => &binding.claim_ref,
        "context_ref" => binding.context_ref.as_ref(),
        "recipe_ref" => &binding.recipe_ref,
        "evidence_ref" => &binding.evidence_ref,
        "edge_ref" => &binding.edge_ref,
        "input_roots" => binding.input_roots.clone(),
        "result" => binding.result,
        "output_roots" => binding.output_roots.clone(),
    }
}

fn shown_statement(statement: &VerifierStatementV1) -> Json {
    let statement = statement.fields();
    let mut shown = shown_binding(&statement.binding);
    if let Json::Object(fields) = &mut shown {
        for (name, value) in [
            ("verifier_id", &statement.verifier_id),
            ("verifier_version", &statement.verifier_version),
            ("policy_hash", &statement.policy_hash),
            ("toolchain_hash", &statement.toolchain_hash),
        ] {
            fields.insert(name.to_owned(), value.into());
        }
    }
    shown
}

fn shown_receipt(receipt: &VerifierReceiptV1) -> Json {
    object! {
        "statement" => shown_statement(receipt.statement()),
        "signer_key_id" => receipt.signer_key_id(),
        "algorithm" => receipt.algorithm(),
        "signature" => hex::encode(receipt.signature()),
    }
}
