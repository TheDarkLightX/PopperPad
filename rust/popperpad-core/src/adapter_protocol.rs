//! Generic values for a data-only adapter between a finite model and a functional core.
//!
//! The binding graph has no cycle: a profile's hash is part of the source manifest, the hashes of both are part of
//! the binding, and requests and responses carry the binding's hash.
//!
//! The wider values come in two parts. A struct with public fields holds what a caller proposes, and the type that
//! wraps it can only be built when every check passes.

use crate::codec::{canonical_hash, CANONICAL_JSON_VERSION};
use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::object;
use crate::refs::{closed_text, is_ref};
use num_bigint::BigInt;
use num_traits::Signed;
use std::collections::BTreeSet;

pub const PROFILE_SCHEMA: &str = "popperpad/data-adapter-profile/v1";
pub const BINDING_SCHEMA: &str = "popperpad/data-adapter-binding/v1";
pub const REQUEST_SCHEMA: &str = "popperpad/data-adapter-request/v1";
pub const RESPONSE_SCHEMA: &str = "popperpad/data-adapter-response/v1";
pub const BOUNDARY_RESPONSE_SCHEMA: &str = "popperpad/data-adapter-boundary-response/v1";
pub const SOURCE_MANIFEST_SCHEMA: &str = "popperpad/data-adapter-source-manifest/v1";
pub const ADAPTER_PROTOCOL_VERSION: &str = "v1";

pub const PROFILE_HASH_DOMAIN: &str = "popperpad-data-adapter-profile/v1";
pub const BINDING_HASH_DOMAIN: &str = "popperpad-data-adapter-binding/v1";
pub const REQUEST_HASH_DOMAIN: &str = "popperpad-data-adapter-request/v1";
pub const RESPONSE_HASH_DOMAIN: &str = "popperpad-data-adapter-response/v1";
pub const BOUNDARY_RESPONSE_HASH_DOMAIN: &str = "popperpad-data-adapter-boundary-response/v1";
pub const SOURCE_MANIFEST_HASH_DOMAIN: &str = "popperpad-data-adapter-source-manifest/v1";

closed_text!(AdapterOperation { ValidateState = "validate_state", Step = "step" });
closed_text!(
    /// `InvalidInput` is a failure at the boundary, not a rejection by the market.
    AdapterDecisionKind {
        InvalidInput = "invalid_input",
        Reject = "reject",
        Accept = "accept",
        CommittedFailure = "committed_failure",
    }
);
closed_text!(InvalidInputCode {
    NonCanonicalJson = "non_canonical_json",
    InvalidUtf8 = "invalid_utf8",
    DuplicateJsonKey = "duplicate_json_key",
    FloatNotAllowed = "float_not_allowed",
    UnknownField = "unknown_field",
    SchemaMismatch = "schema_mismatch",
    ProfileMismatch = "profile_mismatch",
    BindingMismatch = "binding_mismatch",
    SourceManifestMismatch = "source_manifest_mismatch",
    ModelHashMismatch = "model_hash_mismatch",
    PreStateHashMismatch = "pre_state_hash_mismatch",
    InputTooLarge = "input_too_large",
    AbstractStateOutOfDomain = "abstract_state_out_of_domain",
    AbstractCommandOutOfDomain = "abstract_command_out_of_domain",
});

/// Fail with a `ValueError` unless the condition holds.
fn require(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Error::value(message))
    }
}

pub fn require_sha256_ref(value: &str, field_path: &str) -> Result<()> {
    if is_ref(value) {
        return Ok(());
    }
    Err(Error::value(format!(
        "{field_path} must be sha256:<64 lowercase hex>"
    )))
}

fn require_non_empty(value: &str, field_path: &str) -> Result<()> {
    if value.is_empty() {
        return Err(Error::value(format!(
            "{field_path} must be a non-empty string"
        )));
    }
    Ok(())
}

fn has_repeats(values: &[&str]) -> bool {
    values.iter().collect::<BTreeSet<_>>().len() < values.len()
}

/// Why an input is refused at the boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidInput {
    code: InvalidInputCode,
    field_path: String,
    detail: String,
}

impl InvalidInput {
    pub fn new(
        code: InvalidInputCode,
        field_path: impl Into<String>,
        detail: impl Into<String>,
    ) -> Result<Self> {
        let field_path = field_path.into();
        require_non_empty(&field_path, "InvalidInput.field_path")?;
        Ok(Self {
            code,
            field_path,
            detail: detail.into(),
        })
    }

    #[must_use]
    pub const fn code(&self) -> InvalidInputCode {
        self.code
    }

    /// The `reason_details` of the response that refuses the input.
    #[must_use]
    pub fn details(&self) -> Map {
        Map::from([
            ("code".to_owned(), self.code.into()),
            ("detail".to_owned(), (&self.detail).into()),
            ("field_path".to_owned(), (&self.field_path).into()),
        ])
    }
}

/// The checks that a `reason_details` describes the refusal of its response.
fn check_invalid_input_details(
    details: &Map,
    code: InvalidInputCode,
    owner: &str,
    mismatch: &str,
) -> Result<()> {
    let text = |name| details.get(name).and_then(Json::as_str);
    require(text("code") == Some(code.as_str()), mismatch)?;
    require_non_empty(
        text("field_path").unwrap_or_default(),
        &format!("{owner}.reason_details.field_path"),
    )?;
    if text("detail").is_none() {
        return Err(Error::wrong_type(format!(
            "{owner}.reason_details.detail must be a string"
        )));
    }
    Ok(())
}

/// The digest of one semantic source file, under a normalized relative path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFileBinding {
    path: String,
    sha256: String,
}

impl SourceFileBinding {
    pub fn new(path: impl Into<String>, sha256: impl Into<String>) -> Result<Self> {
        let (path, sha256) = (path.into(), sha256.into());
        check_source_path(&path, "SourceFileBinding.path")?;
        require_sha256_ref(&sha256, "SourceFileBinding.sha256")?;
        Ok(Self { path, sha256 })
    }

    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    #[must_use]
    pub fn sha256(&self) -> &str {
        &self.sha256
    }
}

fn check_source_path(path: &str, field_path: &str) -> Result<()> {
    require_non_empty(path, field_path)?;
    let has_segment = |name| path.split('/').any(|segment| segment == name);
    let problem = if path.starts_with('/') {
        "must be relative, not absolute"
    } else if has_segment("..") {
        "must not contain traversal"
    } else if has_segment(".") {
        "must not contain a dot segment"
    } else if path.contains('\\') {
        "must not contain backslashes"
    } else if path.contains("//") {
        "must not contain double slashes"
    } else {
        return Ok(());
    };
    Err(Error::value(format!("{field_path} {problem}: {path}")))
}

/// What a [`SourceManifest`] is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceManifestFields {
    pub schema: String,
    pub repository: String,
    pub commit: String,
    pub files: Vec<SourceFileBinding>,
    pub profile_hash: String,
    pub codec_version: String,
}

/// The semantic source files that a profile stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceManifest(SourceManifestFields);

impl SourceManifest {
    pub fn new(fields: SourceManifestFields) -> Result<Self> {
        require(
            fields.schema == SOURCE_MANIFEST_SCHEMA,
            "SourceManifest.schema mismatch",
        )?;
        require_non_empty(&fields.repository, "SourceManifest.repository")?;
        require(
            is_git_commit(&fields.commit),
            "SourceManifest.commit must be a 40-char lowercase hex git commit",
        )?;
        require(
            !fields.files.is_empty(),
            "SourceManifest.files must be a non-empty tuple",
        )?;
        let paths: Vec<&str> = fields.files.iter().map(SourceFileBinding::path).collect();
        require(
            !has_repeats(&paths),
            "SourceManifest.files must have unique paths",
        )?;
        require(
            paths.is_sorted(),
            "SourceManifest.files must be sorted by path",
        )?;
        require_sha256_ref(&fields.profile_hash, "SourceManifest.profile_hash")?;
        require(
            fields.codec_version == CANONICAL_JSON_VERSION,
            "SourceManifest.codec_version mismatch",
        )?;
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &SourceManifestFields {
        &self.0
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        let files: Vec<Json> = (self.0.files.iter())
            .map(|file| object! {"path" => &file.path, "sha256" => &file.sha256})
            .collect();
        object! {
            "schema" => &self.0.schema,
            "repository" => &self.0.repository,
            "commit" => &self.0.commit,
            "files" => files,
            "profile_hash" => &self.0.profile_hash,
            "codec_version" => &self.0.codec_version,
        }
    }

    pub fn hash(&self) -> Result<String> {
        canonical_hash(SOURCE_MANIFEST_HASH_DOMAIN, &self.as_json())
    }
}

fn is_git_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What a [`DataAdapterProfile`] is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileFields {
    pub schema: String,
    pub profile_id: String,
    pub profile_version: String,
    pub protocol_version: String,
    pub abstraction_id: String,
    pub codec_version: String,
    /// Data that only the adapter for this profile understands.
    pub semantic_profile: Map,
    pub explicit_nonclaims: Vec<String>,
}

/// The semantics of an adapter as data. It does not name its source manifest, which would close a cycle of hashes.
#[derive(Debug, Clone, PartialEq)]
pub struct DataAdapterProfile(ProfileFields);

impl DataAdapterProfile {
    pub fn new(fields: ProfileFields) -> Result<Self> {
        require(
            fields.schema == PROFILE_SCHEMA,
            "DataAdapterProfile.schema mismatch",
        )?;
        require_non_empty(&fields.profile_id, "DataAdapterProfile.profile_id")?;
        require_non_empty(
            &fields.profile_version,
            "DataAdapterProfile.profile_version",
        )?;
        require_non_empty(
            &fields.protocol_version,
            "DataAdapterProfile.protocol_version",
        )?;
        require_non_empty(&fields.abstraction_id, "DataAdapterProfile.abstraction_id")?;
        require(
            fields.protocol_version == ADAPTER_PROTOCOL_VERSION,
            "DataAdapterProfile.protocol_version mismatch",
        )?;
        require(
            fields.codec_version == CANONICAL_JSON_VERSION,
            "DataAdapterProfile.codec_version mismatch",
        )?;
        let nonclaims: Vec<&str> = (fields.explicit_nonclaims.iter())
            .map(String::as_str)
            .collect();
        if nonclaims.contains(&"") {
            return Err(Error::wrong_type(
                "DataAdapterProfile.explicit_nonclaims must contain non-empty strings",
            ));
        }
        require(
            nonclaims.is_sorted(),
            "DataAdapterProfile.explicit_nonclaims must be sorted",
        )?;
        require(
            !has_repeats(&nonclaims),
            "DataAdapterProfile.explicit_nonclaims must have no duplicates",
        )?;
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &ProfileFields {
        &self.0
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "schema" => &self.0.schema,
            "profile_id" => &self.0.profile_id,
            "profile_version" => &self.0.profile_version,
            "protocol_version" => &self.0.protocol_version,
            "abstraction_id" => &self.0.abstraction_id,
            "codec_version" => &self.0.codec_version,
            "semantic_profile" => self.0.semantic_profile.clone(),
            "explicit_nonclaims" => self.0.explicit_nonclaims.clone(),
        }
    }

    pub fn hash(&self) -> Result<String> {
        canonical_hash(PROFILE_HASH_DOMAIN, &self.as_json())
    }
}

/// What an [`AdapterBinding`] is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingFields {
    pub schema: String,
    pub profile_hash: String,
    pub source_manifest_hash: String,
    pub model_ir_hash: Option<String>,
    pub protocol_version: String,
    pub adapter_implementation_id: String,
}

/// Binds a profile to its sources, its model and its implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterBinding(BindingFields);

impl AdapterBinding {
    pub fn new(fields: BindingFields) -> Result<Self> {
        require(
            fields.schema == BINDING_SCHEMA,
            "AdapterBinding.schema mismatch",
        )?;
        require_sha256_ref(&fields.profile_hash, "AdapterBinding.profile_hash")?;
        require_sha256_ref(
            &fields.source_manifest_hash,
            "AdapterBinding.source_manifest_hash",
        )?;
        if let Some(hash) = &fields.model_ir_hash {
            require_sha256_ref(hash, "AdapterBinding.model_ir_hash")?;
        }
        require_non_empty(&fields.protocol_version, "AdapterBinding.protocol_version")?;
        require(
            fields.protocol_version == ADAPTER_PROTOCOL_VERSION,
            "AdapterBinding.protocol_version mismatch",
        )?;
        require_non_empty(
            &fields.adapter_implementation_id,
            "AdapterBinding.adapter_implementation_id",
        )?;
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &BindingFields {
        &self.0
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "schema" => &self.0.schema,
            "profile_hash" => &self.0.profile_hash,
            "source_manifest_hash" => &self.0.source_manifest_hash,
            "model_ir_hash" => self.0.model_ir_hash.as_ref(),
            "protocol_version" => &self.0.protocol_version,
            "adapter_implementation_id" => &self.0.adapter_implementation_id,
        }
    }

    pub fn hash(&self) -> Result<String> {
        canonical_hash(BINDING_HASH_DOMAIN, &self.as_json())
    }
}

/// The time a request is about, as data. The reference sets no upper limit here, so the seconds have none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionContext {
    time_class: String,
    now_epoch_s: BigInt,
}

impl ExecutionContext {
    pub fn new(time_class: impl Into<String>, now_epoch_s: BigInt) -> Result<Self> {
        let time_class = time_class.into();
        require_non_empty(&time_class, "ExecutionContext.time_class")?;
        require(
            !now_epoch_s.is_negative(),
            "ExecutionContext.now_epoch_s must be non-negative",
        )?;
        Ok(Self {
            time_class,
            now_epoch_s,
        })
    }

    #[must_use]
    pub fn time_class(&self) -> &str {
        &self.time_class
    }

    #[must_use]
    pub const fn now_epoch_s(&self) -> &BigInt {
        &self.now_epoch_s
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {"time_class" => &self.time_class, "now_epoch_s" => self.now_epoch_s.clone()}
    }
}

/// What an [`AdapterRequest`] is made of.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestFields {
    pub schema: String,
    pub protocol_version: String,
    pub request_id: String,
    pub case_id: String,
    pub binding_hash: String,
    pub operation: AdapterOperation,
    pub state: Map,
    pub command: Option<Map>,
    pub execution_context: ExecutionContext,
    pub expected_pre_state_hash: String,
}

/// One question to an adapter: an abstract state, and the command to apply to it unless it is only validated.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterRequest(RequestFields);

impl AdapterRequest {
    pub fn new(fields: RequestFields) -> Result<Self> {
        require(
            fields.schema == REQUEST_SCHEMA,
            "AdapterRequest.schema mismatch",
        )?;
        require(
            fields.protocol_version == ADAPTER_PROTOCOL_VERSION,
            "AdapterRequest.protocol_version mismatch",
        )?;
        require_non_empty(&fields.request_id, "AdapterRequest.request_id")?;
        require_non_empty(&fields.case_id, "AdapterRequest.case_id")?;
        require_sha256_ref(&fields.binding_hash, "AdapterRequest.binding_hash")?;
        match (fields.operation, &fields.command) {
            (AdapterOperation::Step, None) => {
                return Err(Error::value("STEP operation requires a non-null command"));
            }
            (AdapterOperation::ValidateState, Some(_)) => {
                return Err(Error::value(
                    "VALIDATE_STATE operation requires a null command",
                ));
            }
            _ => {}
        }
        require_sha256_ref(
            &fields.expected_pre_state_hash,
            "AdapterRequest.expected_pre_state_hash",
        )?;
        Ok(Self(fields))
    }

    #[must_use]
    pub const fn fields(&self) -> &RequestFields {
        &self.0
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "schema" => &self.0.schema,
            "protocol_version" => &self.0.protocol_version,
            "request_id" => &self.0.request_id,
            "case_id" => &self.0.case_id,
            "binding_hash" => &self.0.binding_hash,
            "operation" => self.0.operation,
            "state" => self.0.state.clone(),
            "command" => self.0.command.clone(),
            "execution_context" => self.0.execution_context.as_json(),
            "expected_pre_state_hash" => &self.0.expected_pre_state_hash,
        }
    }

    /// Fails only for a float inside the state or the command, which no request that was read has.
    pub fn hash(&self) -> Result<String> {
        canonical_hash(REQUEST_HASH_DOMAIN, &self.as_json())
    }
}

/// What an adapter decided, and the states, effects and receipt that go with it.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterDecision {
    pub kind: AdapterDecisionKind,
    pub reason_code: Option<String>,
    pub reason_details: Map,
    pub pre_state: Map,
    pub pre_state_hash: String,
    pub post_state: Option<Map>,
    pub post_state_hash: Option<String>,
    pub effects: Vec<Map>,
    pub effect_plan_hash: Option<String>,
    pub receipt: Option<Map>,
    pub state_violations: Vec<Map>,
    pub projection_warnings: Vec<String>,
}

impl AdapterDecision {
    fn check_shape(&self) -> Result<()> {
        match self.kind {
            AdapterDecisionKind::InvalidInput => self.check_invalid_input(),
            AdapterDecisionKind::Reject => self.check_reject(),
            AdapterDecisionKind::Accept => {
                require(
                    self.reason_code.is_none(),
                    "ACCEPT must have null reason_code",
                )?;
                self.check_committed("ACCEPT")
            }
            AdapterDecisionKind::CommittedFailure => {
                require(
                    self.has_reason_code(),
                    "COMMITTED_FAILURE requires a non-empty reason_code",
                )?;
                self.check_committed("COMMITTED_FAILURE")
            }
        }
    }

    fn has_reason_code(&self) -> bool {
        self.reason_code
            .as_deref()
            .is_some_and(|code| !code.is_empty())
    }

    fn check_invalid_input(&self) -> Result<()> {
        require(
            self.post_state.is_none(),
            "INVALID_INPUT must have null post_state",
        )?;
        require(
            self.post_state_hash.is_none(),
            "INVALID_INPUT must have null post_state_hash",
        )?;
        self.check_no_effects("INVALID_INPUT")?;
        require(
            self.has_reason_code(),
            "INVALID_INPUT requires a non-empty reason_code",
        )?;
        let code = (self.reason_code.as_deref())
            .and_then(InvalidInputCode::parse)
            .ok_or_else(|| {
                Error::value("INVALID_INPUT reason_code must be a closed InvalidInputCode")
            })?;
        check_invalid_input_details(
            &self.reason_details,
            code,
            "AdapterResponse",
            "INVALID_INPUT reason_details.code must match reason_code",
        )
    }

    fn check_reject(&self) -> Result<()> {
        require(
            self.has_reason_code(),
            "REJECT requires a non-empty reason_code",
        )?;
        let post_state = self.post_state.as_ref().ok_or_else(|| {
            Error::value("REJECT requires non-null post_state equal to pre_state")
        })?;
        require(
            same_object(post_state, &self.pre_state),
            "REJECT post_state must equal pre_state",
        )?;
        let post_state_hash = self.post_state_hash.as_ref().ok_or_else(|| {
            Error::value("REJECT requires non-null post_state_hash equal to pre_state_hash")
        })?;
        require(
            *post_state_hash == self.pre_state_hash,
            "REJECT post_state_hash must equal pre_state_hash",
        )?;
        self.check_no_effects("REJECT")
    }

    fn check_no_effects(&self, kind: &str) -> Result<()> {
        require(
            self.effects.is_empty(),
            &format!("{kind} must have empty effects"),
        )?;
        require(
            self.effect_plan_hash.is_none(),
            &format!("{kind} must have null effect_plan_hash"),
        )?;
        require(
            self.receipt.is_none(),
            &format!("{kind} must have null receipt"),
        )
    }

    fn check_committed(&self, kind: &str) -> Result<()> {
        for (present, name) in [
            (self.post_state.is_some(), "post_state"),
            (self.post_state_hash.is_some(), "post_state_hash"),
            (self.effect_plan_hash.is_some(), "effect_plan_hash"),
            (self.receipt.is_some(), "receipt"),
        ] {
            require(present, &format!("{kind} requires non-null {name}"))?;
        }
        Ok(())
    }
}

/// Python's `==`, for which `true` and `1` are the same state.
fn same_object(left: &Map, right: &Map) -> bool {
    left.len() == right.len()
        && (left.iter()).all(|(key, value)| right.get(key).is_some_and(|other| value.py_eq(other)))
}

/// Everything a response commits to.
#[derive(Debug, Clone, PartialEq)]
pub struct ResponseBody {
    pub schema: String,
    pub protocol_version: String,
    pub request_id: String,
    pub case_id: String,
    pub binding_hash: String,
    pub request_hash: String,
    pub decision: AdapterDecision,
}

impl ResponseBody {
    fn check(&self, response_commitment: &str) -> Result<()> {
        require(
            self.schema == RESPONSE_SCHEMA,
            "AdapterResponse.schema mismatch",
        )?;
        require(
            self.protocol_version == ADAPTER_PROTOCOL_VERSION,
            "AdapterResponse.protocol_version mismatch",
        )?;
        require_non_empty(&self.request_id, "AdapterResponse.request_id")?;
        require_non_empty(&self.case_id, "AdapterResponse.case_id")?;
        self.decision.check_shape()?;
        for (hash, name) in [
            (Some(self.binding_hash.as_str()), "binding_hash"),
            (Some(self.request_hash.as_str()), "request_hash"),
            (
                Some(self.decision.pre_state_hash.as_str()),
                "pre_state_hash",
            ),
            (Some(response_commitment), "response_commitment"),
            (self.decision.post_state_hash.as_deref(), "post_state_hash"),
            (
                self.decision.effect_plan_hash.as_deref(),
                "effect_plan_hash",
            ),
        ] {
            if let Some(hash) = hash {
                require_sha256_ref(hash, &format!("AdapterResponse.{name}"))?;
            }
        }
        Ok(())
    }

    fn as_json(&self) -> Json {
        let decision = &self.decision;
        object! {
            "schema" => &self.schema,
            "protocol_version" => &self.protocol_version,
            "request_id" => &self.request_id,
            "case_id" => &self.case_id,
            "binding_hash" => &self.binding_hash,
            "request_hash" => &self.request_hash,
            "decision_kind" => decision.kind,
            "reason_code" => decision.reason_code.as_ref(),
            "reason_details" => decision.reason_details.clone(),
            "pre_state" => decision.pre_state.clone(),
            "pre_state_hash" => &decision.pre_state_hash,
            "post_state" => decision.post_state.clone(),
            "post_state_hash" => decision.post_state_hash.as_ref(),
            "effects" => decision.effects.clone(),
            "effect_plan_hash" => decision.effect_plan_hash.as_ref(),
            "receipt" => decision.receipt.clone(),
            "state_violations" => decision.state_violations.clone(),
            "projection_warnings" => decision.projection_warnings.clone(),
        }
    }

    fn commitment(&self) -> Result<String> {
        canonical_hash(RESPONSE_HASH_DOMAIN, &self.as_json())
    }
}

fn with_commitment(mut body: Json, response_commitment: &str) -> Json {
    if let Json::Object(fields) = &mut body {
        fields.insert("response_commitment".to_owned(), response_commitment.into());
    }
    body
}

/// An adapter's answer to a request. Its commitment is checked, so no field can change on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterResponse {
    body: ResponseBody,
    response_commitment: String,
}

impl AdapterResponse {
    pub fn new(body: ResponseBody, response_commitment: impl Into<String>) -> Result<Self> {
        let response_commitment = response_commitment.into();
        body.check(&response_commitment)?;
        require(
            response_commitment == body.commitment()?,
            "response_commitment does not match recomputed hash; \
             use build_response to construct AdapterResponse",
        )?;
        Ok(Self {
            body,
            response_commitment,
        })
    }

    #[must_use]
    pub const fn body(&self) -> &ResponseBody {
        &self.body
    }

    #[must_use]
    pub fn response_commitment(&self) -> &str {
        &self.response_commitment
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        with_commitment(self.body.as_json(), &self.response_commitment)
    }
}

/// The response to a request. It repeats the identity and the binding hash that the request came with.
pub fn build_response(
    request: &AdapterRequest,
    decision: AdapterDecision,
) -> Result<AdapterResponse> {
    let fields = request.fields();
    let body = ResponseBody {
        schema: RESPONSE_SCHEMA.to_owned(),
        protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
        request_id: fields.request_id.clone(),
        case_id: fields.case_id.clone(),
        binding_hash: fields.binding_hash.clone(),
        request_hash: request.hash()?,
        decision,
    };
    let response_commitment = body.commitment()?;
    body.check(&response_commitment)?;
    Ok(AdapterResponse {
        body,
        response_commitment,
    })
}

/// The response to a request that the adapter refuses at its boundary.
pub fn build_invalid_input_response(
    request: &AdapterRequest,
    invalid: &InvalidInput,
    pre_state: Map,
    pre_state_hash: String,
) -> Result<AdapterResponse> {
    build_response(
        request,
        AdapterDecision {
            kind: AdapterDecisionKind::InvalidInput,
            reason_code: Some(invalid.code().as_str().to_owned()),
            reason_details: invalid.details(),
            pre_state,
            pre_state_hash,
            post_state: None,
            post_state_hash: None,
            effects: Vec::new(),
            effect_plan_hash: None,
            receipt: None,
            state_violations: Vec::new(),
            projection_warnings: Vec::new(),
        },
    )
}

/// What a [`BoundaryFailureResponse`] commits to.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundaryFailureBody {
    pub schema: String,
    pub protocol_version: String,
    pub binding_hash: String,
    pub input_bytes_hash: String,
    pub decision_kind: AdapterDecisionKind,
    pub reason_code: String,
    pub reason_details: Map,
}

impl BoundaryFailureBody {
    fn check(&self, response_commitment: &str) -> Result<()> {
        require(
            self.schema == BOUNDARY_RESPONSE_SCHEMA,
            "BoundaryFailureResponse.schema mismatch",
        )?;
        require(
            self.protocol_version == ADAPTER_PROTOCOL_VERSION,
            "BoundaryFailureResponse.protocol_version mismatch",
        )?;
        require_sha256_ref(&self.binding_hash, "BoundaryFailureResponse.binding_hash")?;
        require_sha256_ref(
            &self.input_bytes_hash,
            "BoundaryFailureResponse.input_bytes_hash",
        )?;
        require_sha256_ref(
            response_commitment,
            "BoundaryFailureResponse.response_commitment",
        )?;
        require(
            self.decision_kind == AdapterDecisionKind::InvalidInput,
            "BoundaryFailureResponse.decision_kind must be INVALID_INPUT",
        )?;
        let code = InvalidInputCode::parse(&self.reason_code).ok_or_else(|| {
            Error::value("BoundaryFailureResponse.reason_code must be a closed InvalidInputCode")
        })?;
        let details = &self.reason_details;
        require(
            details.len() == 3
                && ["code", "field_path", "detail"]
                    .iter()
                    .all(|name| details.contains_key(*name)),
            "BoundaryFailureResponse.reason_details fields mismatch",
        )?;
        check_invalid_input_details(
            details,
            code,
            "BoundaryFailureResponse",
            "BoundaryFailureResponse.reason_details.code must match reason_code",
        )
    }

    fn as_json(&self) -> Json {
        object! {
            "schema" => &self.schema,
            "protocol_version" => &self.protocol_version,
            "binding_hash" => &self.binding_hash,
            "input_bytes_hash" => &self.input_bytes_hash,
            "decision_kind" => self.decision_kind,
            "reason_code" => &self.reason_code,
            "reason_details" => self.reason_details.clone(),
        }
    }

    fn commitment(&self) -> Result<String> {
        canonical_hash(BOUNDARY_RESPONSE_HASH_DOMAIN, &self.as_json())
    }
}

/// The answer to bytes that are no request. It names no request, because there was none.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundaryFailureResponse {
    body: BoundaryFailureBody,
    response_commitment: String,
}

impl BoundaryFailureResponse {
    pub fn new(body: BoundaryFailureBody, response_commitment: impl Into<String>) -> Result<Self> {
        let response_commitment = response_commitment.into();
        body.check(&response_commitment)?;
        require(
            response_commitment == body.commitment()?,
            "boundary response_commitment does not match recomputed hash; \
             use build_boundary_failure_response",
        )?;
        Ok(Self {
            body,
            response_commitment,
        })
    }

    #[must_use]
    pub const fn body(&self) -> &BoundaryFailureBody {
        &self.body
    }

    #[must_use]
    pub fn response_commitment(&self) -> &str {
        &self.response_commitment
    }

    #[must_use]
    pub fn as_json(&self) -> Json {
        with_commitment(self.body.as_json(), &self.response_commitment)
    }
}

pub fn build_boundary_failure_response(
    binding_hash: impl Into<String>,
    input_bytes_hash: impl Into<String>,
    invalid: &InvalidInput,
) -> Result<BoundaryFailureResponse> {
    let body = BoundaryFailureBody {
        schema: BOUNDARY_RESPONSE_SCHEMA.to_owned(),
        protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
        binding_hash: binding_hash.into(),
        input_bytes_hash: input_bytes_hash.into(),
        decision_kind: AdapterDecisionKind::InvalidInput,
        reason_code: invalid.code().as_str().to_owned(),
        reason_details: invalid.details(),
    };
    let response_commitment = body.commitment()?;
    body.check(&response_commitment)?;
    Ok(BoundaryFailureResponse {
        body,
        response_commitment,
    })
}
