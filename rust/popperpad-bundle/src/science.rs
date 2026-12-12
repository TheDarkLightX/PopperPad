use crate::Reason;
use crate::{decode_hex, fields, is_ref};
use num_bigint::BigUint;
use popperpad_core::{canonical_json_bytes, sha256_bytes};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MANIFEST_FORMAT: &str = "popperpad/science-manifest/1";
const RANK: &str = "popperpad/natural-rank-replay/1";
const SQUARES: &str = "popperpad/two-squares-witness/1";
const LEAN: &str = "popperpad/lean-term-replay/1";
const RECIPE: &str = "popperpad/raw-recipe/1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval<T> {
    pub start: T,
    pub end: T,
}

/// Check an ordered exact cover, including the empty cover of an empty domain.
pub fn covers_ordered<T: Ord>(start: &T, end: &T, intervals: &[Interval<T>]) -> bool {
    let mut cursor = start;
    for interval in intervals {
        if &interval.start != cursor || interval.start >= interval.end {
            return false;
        }
        cursor = &interval.end;
    }
    cursor == end
}

fn natural(value: &Value) -> Option<BigUint> {
    let decimal = value.as_number()?.to_string();
    if decimal.bytes().all(|byte| byte.is_ascii_digit()) {
        BigUint::parse_bytes(decimal.as_bytes(), 10)
    } else {
        None
    }
}

fn hash(value: &Value) -> Option<String> {
    canonical_json_bytes(value)
        .ok()
        .map(|bytes| sha256_bytes(&bytes))
}

pub(crate) fn check(
    reference: &str,
    manifest: &Value,
    offers: Option<&[Value]>,
) -> Result<Option<Value>, Reason> {
    use Reason::{StatementMismatch, WrapperMismatch};
    if !fields(
        manifest,
        &["format", "scope", "author", "spec", "checker", "signature"],
    ) || manifest["format"] != MANIFEST_FORMAT
        || manifest["scope"].as_str().is_none_or(str::is_empty)
        || hash(manifest).as_deref() != Some(reference)
    {
        return Err(StatementMismatch);
    }
    let author = manifest["author"]
        .as_str()
        .and_then(decode_hex::<32>)
        .ok_or(StatementMismatch)?;
    let signature = manifest["signature"]
        .as_str()
        .and_then(decode_hex::<64>)
        .ok_or(StatementMismatch)?;
    let mut body = manifest.clone();
    body.as_object_mut()
        .ok_or(StatementMismatch)?
        .remove("signature");
    let message = canonical_json_bytes(&json!({"domain": MANIFEST_FORMAT, "body": body}))
        .map_err(|_| StatementMismatch)?;
    if !crate::verify(&author, &signature, &message) {
        return Err(StatementMismatch);
    }
    let spec = &manifest["spec"];
    if spec["question"]
        .as_str()
        .is_none_or(|question| question.trim().is_empty())
    {
        return Err(StatementMismatch);
    }
    let Some(kind) = spec["kind"].as_str() else {
        return Err(StatementMismatch);
    };
    let profile = match kind {
        "compute" | "counterexample" => RANK,
        "two-squares" => SQUARES,
        "lean-proof" | "lemma-graph" => LEAN,
        "raw-recipe" => RECIPE,
        _ => return Err(StatementMismatch),
    };
    if manifest["checker"] != profile {
        return Err(WrapperMismatch);
    }
    match kind {
        "compute" | "counterexample" => {
            let rank = Rank::parse(spec).ok_or(StatementMismatch)?;
            if let Some(offers) = offers {
                rank.combine(reference, offers).map(Some)
            } else {
                Ok(None)
            }
        }
        "two-squares" => two_squares(reference, spec, offers),
        "lean-proof" => {
            if !fields(spec, &["kind", "question", "statement"]) {
                return Err(StatementMismatch);
            }
            statement(&spec["statement"])?;
            Ok(None)
        }
        "lemma-graph" => {
            if !fields(spec, &["kind", "question", "lemmas"]) {
                return Err(StatementMismatch);
            }
            lemma_order(&spec["lemmas"])?;
            Ok(None)
        }
        _ => {
            if !fields(spec, &["kind", "question", "recipe"])
                || crate::string_ref(&spec["recipe"]).is_none()
            {
                return Err(StatementMismatch);
            }
            Ok(None)
        }
    }
}

/// Only a positive, ordered integer witness is a result. A search miss is unknown.
fn two_squares(
    reference: &str,
    spec: &Value,
    offers: Option<&[Value]>,
) -> Result<Option<Value>, Reason> {
    use Reason::{ResultMismatch, StatementMismatch, WrapperMismatch};
    const MAX_INTEGER: u64 = (1 << 53) - 1;
    let n = spec["n"]
        .as_u64()
        .filter(|n| (1..=MAX_INTEGER).contains(n))
        .ok_or(StatementMismatch)?;
    if !fields(spec, &["kind", "question", "runtime", "n"])
        || crate::string_ref(&spec["runtime"]).is_none()
    {
        return Err(StatementMismatch);
    }
    let Some(offers) = offers else {
        return Ok(None);
    };
    let [offer] = offers else {
        return Err(ResultMismatch);
    };
    if !fields(offer, &["manifest", "runtime", "output", "output_hash"])
        || offer["manifest"] != reference
    {
        return Err(StatementMismatch);
    }
    if offer["runtime"] != spec["runtime"] {
        return Err(WrapperMismatch);
    }
    let output = &offer["output"];
    if !fields(output, &["witness"])
        || offer["output_hash"] != hash(output).ok_or(ResultMismatch)?
    {
        return Err(ResultMismatch);
    }
    let [left, right] = output["witness"]
        .as_array()
        .ok_or(ResultMismatch)?
        .as_slice()
    else {
        return Err(ResultMismatch);
    };
    let component = |x: &Value| {
        x.as_u64()
            .filter(|v| *v <= 1 << 32)
            .map(u128::from)
            .ok_or(ResultMismatch)
    };
    let (a, b) = (component(left)?, component(right)?);
    if a > b || a * a + b * b != u128::from(n) {
        return Err(ResultMismatch);
    }
    Ok(Some(output.clone()))
}

pub(crate) fn identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub(crate) fn statement(value: &Value) -> Result<(), Reason> {
    use Reason::{ForbiddenAxiom, StatementMismatch, WrapperMismatch};
    if !fields(
        value,
        &[
            "source",
            "sha256",
            "toolchain",
            "lean_commit",
            "mathlib",
            "axioms",
        ],
    ) {
        return Err(StatementMismatch);
    }
    let source = value["source"].as_str().ok_or(StatementMismatch)?;
    // CPython splitlines accepts one terminal line separator, including CRLF.
    const LINE_BREAKS: [char; 10] = [
        '\r', '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    let line = source
        .strip_suffix("\r\n")
        .or_else(|| source.strip_suffix(LINE_BREAKS))
        .unwrap_or(source);
    if source.trim().is_empty()
        || line.contains(LINE_BREAKS)
        || ["--", "/-", ":=", "#", "`"]
            .iter()
            .any(|marker| source.contains(marker))
        || value["sha256"] != sha256_bytes(source.as_bytes())
    {
        return Err(StatementMismatch);
    }
    let git_sha = |value: &Value| value.as_str().and_then(decode_hex::<20>).is_some();
    let version = value["toolchain"].as_str().is_some_and(|version| {
        let parts: Vec<_> = version.split('.').collect();
        // Semantic version contains major, minor and patch components.
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    });
    if !version
        || !git_sha(&value["lean_commit"])
        || (!value["mathlib"].is_null() && !git_sha(&value["mathlib"]))
    {
        return Err(WrapperMismatch);
    }
    let axioms = value["axioms"].as_array().ok_or(ForbiddenAxiom)?;
    if !axioms.iter().all(|name| {
        name.as_str()
            .is_some_and(|name| name != "sorryAx" && name.split('.').all(identifier))
    }) || !axioms
        .windows(2)
        .all(|pair| pair[0].as_str() < pair[1].as_str())
    {
        return Err(ForbiddenAxiom);
    }
    Ok(())
}

pub(crate) fn lemma_order(value: &Value) -> Result<Vec<&str>, Reason> {
    use Reason::StatementMismatch;
    let graph = value
        .as_object()
        .filter(|graph| !graph.is_empty())
        .ok_or(StatementMismatch)?;
    let mut remaining = BTreeMap::new();
    let mut dependents = BTreeMap::<&str, Vec<&str>>::new();
    let mut ready = BTreeSet::new();
    for (name, lemma) in graph {
        if !identifier(name) || !fields(lemma, &["statement", "requires"]) {
            return Err(StatementMismatch);
        }
        statement(&lemma["statement"])?;
        let dependencies = lemma["requires"].as_array().ok_or(StatementMismatch)?;
        if !dependencies
            .windows(2)
            .all(|pair| pair[0].as_str() < pair[1].as_str())
        {
            return Err(StatementMismatch);
        }
        for dependency in dependencies {
            let dependency = dependency
                .as_str()
                .filter(|dep| graph.contains_key(*dep))
                .ok_or(StatementMismatch)?;
            dependents.entry(dependency).or_default().push(name);
        }
        if dependencies.is_empty() {
            ready.insert(name.as_str());
        }
        remaining.insert(name.as_str(), dependencies.len());
    }
    let mut visited = Vec::new();
    while let Some(name) = ready.pop_first() {
        visited.push(name);
        for dependent in dependents.get(name).into_iter().flatten() {
            let count = remaining.get_mut(dependent).ok_or(StatementMismatch)?;
            *count -= 1;
            if *count == 0 {
                ready.insert(dependent);
            }
        }
    }
    if visited.len() == graph.len() {
        Ok(visited)
    } else {
        Err(StatementMismatch)
    }
}

enum Predicate {
    Equals(BigUint),
    ModEquals {
        modulus: BigUint,
        remainder: BigUint,
    },
}

struct Rank<'a> {
    start: BigUint,
    end: BigUint,
    runtime: &'a str,
    predicate: Predicate,
}

impl<'a> Rank<'a> {
    fn parse(spec: &'a Value) -> Option<Self> {
        if !fields(
            spec,
            &[
                "kind",
                "question",
                "domain",
                "combine",
                "predicate",
                "runtime",
            ],
        ) || spec["combine"] != "ordered-cover"
        {
            return None;
        }
        let [start, end] = spec["domain"].as_array()?.as_slice() else {
            return None;
        };
        let start = natural(start)?;
        let end = natural(end)?;
        let runtime = spec["runtime"]
            .as_str()
            .filter(|reference| is_ref(reference))?;
        if start > end {
            return None;
        }
        let predicate = &spec["predicate"];
        let predicate = match predicate["op"].as_str()? {
            "equals" if fields(predicate, &["op", "target"]) => {
                Predicate::Equals(natural(&predicate["target"])?)
            }
            "mod-equals" if fields(predicate, &["op", "modulus", "remainder"]) => {
                let modulus = natural(&predicate["modulus"])?;
                let remainder = natural(&predicate["remainder"])?;
                if remainder >= modulus {
                    return None;
                }
                Predicate::ModEquals { modulus, remainder }
            }
            _ => return None,
        };
        Some(Self {
            start,
            end,
            runtime,
            predicate,
        })
    }

    fn combine(&self, reference: &str, offers: &[Value]) -> Result<Value, Reason> {
        use Reason::{IncompleteCoverage, ResultMismatch, StatementMismatch, WrapperMismatch};
        // Record each precedence layer across all offers before using the lower layers.
        if offers.iter().any(|offer| {
            !fields(
                offer,
                &[
                    "manifest",
                    "start",
                    "stop",
                    "checked_stop",
                    "runtime",
                    "output",
                    "output_hash",
                ],
            ) || offer["manifest"] != reference
        }) {
            return Err(StatementMismatch);
        }
        if offers.iter().any(|offer| offer["runtime"] != self.runtime) {
            return Err(WrapperMismatch);
        }
        let mut intervals = Vec::with_capacity(offers.len());
        let mut first: Option<(BigUint, &Value)> = None;
        for offer in offers {
            let start = natural(&offer["start"]).ok_or(ResultMismatch)?;
            let stop = natural(&offer["stop"]).ok_or(ResultMismatch)?;
            let end = natural(&offer["checked_stop"]).ok_or(ResultMismatch)?;
            if start < self.start || start >= end || end > stop || stop > self.end {
                return Err(ResultMismatch);
            }
            let output = &offer["output"];
            if !fields(output, &["witness"])
                || hash(output).as_deref() != offer["output_hash"].as_str()
            {
                return Err(ResultMismatch);
            }
            let witness = &output["witness"];
            let actual = if witness.is_null() {
                None
            } else {
                Some(natural(witness).ok_or(ResultMismatch)?)
            };
            let expected = match &self.predicate {
                Predicate::Equals(target) => {
                    (start <= *target && *target < end).then(|| target.clone())
                }
                Predicate::ModEquals { modulus, remainder } => {
                    let offset = (modulus + remainder - (&start % modulus)) % modulus;
                    let candidate = &start + offset;
                    (candidate < end).then_some(candidate)
                }
            };
            if expected != actual {
                return Err(ResultMismatch);
            }
            if let Some(rank) = actual {
                if first.as_ref().is_none_or(|(known, _)| rank < *known) {
                    first = Some((rank, witness));
                }
            }
            intervals.push(Interval { start, end });
        }
        intervals.sort_unstable_by(|a, b| a.start.cmp(&b.start));
        if !covers_ordered(&self.start, &self.end, &intervals) {
            return Err(IncompleteCoverage);
        }
        Ok(json!({"witness": first.map(|(_, witness)| witness)}))
    }
}
