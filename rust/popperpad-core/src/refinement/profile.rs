//! The built-in profile of a market with one submission and one challenge, its source manifest and its binding.
//!
//! No hash is a constant here: each is computed from the data. Reading files belongs to a shell, so the manifest and
//! the contents of the files that it names are arguments.

use crate::adapter_protocol::{
    AdapterBinding, BindingFields, DataAdapterProfile, ProfileFields, SourceFileBinding,
    SourceManifest, SourceManifestFields, ADAPTER_PROTOCOL_VERSION, BINDING_SCHEMA, PROFILE_SCHEMA,
};
use crate::codec::{sha256_bytes, CANONICAL_JSON_VERSION};
use crate::error::{Error, Result};
use crate::json::{decode_utf8, loads, Json};
use crate::log::lines;
use crate::pyrepr::repr_str;
use crate::values::freeze_json;
use std::collections::BTreeMap;

/// The data of the profile, from the file that the reference reads.
pub const PROFILE_JSON: &[u8] =
    include_bytes!("../../../../src/popperpad/refinement/profiles/market_single_slot_v1.json");
/// The manifest of the reference's source files. It says nothing about the files of this crate.
pub const SOURCE_MANIFEST_JSON: &[u8] = include_bytes!(
    "../../../../src/popperpad/refinement/profiles/market_single_slot_v1.sources.json"
);
const PROFILE_ID: &str = "popperpad.falsification-market.single-slot.v1";

/// The profile with this data. [`PROFILE_JSON`] is the data of the built-in one.
pub fn load_profile(data: &[u8]) -> Result<DataAdapterProfile> {
    let Json::Object(semantic_profile) = freeze_json(&read_json(data)?)? else {
        return Err(Error::new("AssertionError", ""));
    };
    DataAdapterProfile::new(ProfileFields {
        schema: PROFILE_SCHEMA.to_owned(),
        profile_id: PROFILE_ID.to_owned(),
        profile_version: "1".to_owned(),
        protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
        abstraction_id: PROFILE_ID.to_owned(),
        codec_version: CANONICAL_JSON_VERSION.to_owned(),
        semantic_profile,
        explicit_nonclaims: [
            "arbitrary_market_cardinality",
            "bounded_test_verifier_key_not_for_deployment",
            "chain_or_token_refinement",
            "production_datastore_linearizability",
            "unbounded_liveness_or_fairness",
            "verifier_semantic_correctness",
        ]
        .map(str::to_owned)
        .to_vec(),
    })
}

/// Reads a text file as Python does, which changes its line ends before it parses the text.
fn read_json(data: &[u8]) -> Result<Json> {
    loads(&lines(decode_utf8(data)?).collect::<String>())
}

/// What a shell found under the paths of a manifest.
pub type SourceFiles = BTreeMap<String, Vec<u8>>;

/// The manifest with this data, if it is for the profile and matches the contents of its files.
pub fn load_source_manifest(
    data: &[u8],
    profile: &DataAdapterProfile,
    sources: &SourceFiles,
) -> Result<SourceManifest> {
    let raw = read_json(data)?;
    let files = python_iter(item(&raw, "files")?)?;
    let files = files.iter().map(|file| {
        let (path, sha256) = (text(file, "path")?, text(file, "sha256")?);
        SourceFileBinding::new(path, sha256)
    });
    let files = files.collect::<Result<_>>()?;
    let manifest = SourceManifest::new(SourceManifestFields {
        files,
        schema: text(&raw, "schema")?,
        repository: text(&raw, "repository")?,
        commit: text(&raw, "commit")?,
        profile_hash: text(&raw, "profile_hash")?,
        codec_version: text(&raw, "codec_version")?,
    })?;
    check_manifest(&manifest, profile, sources)?;
    Ok(manifest)
}

fn check_manifest(
    manifest: &SourceManifest,
    profile: &DataAdapterProfile,
    sources: &SourceFiles,
) -> Result<()> {
    let (named, actual) = (&manifest.fields().profile_hash, profile.hash()?);
    if *named != actual {
        return Err(Error::value(format!(
            "source manifest profile_hash {named} does not match loaded profile hash {actual}"
        )));
    }
    verify_source_manifest_files(manifest, sources)
}

/// Fail unless every file of the manifest is there and has its digest.
pub fn verify_source_manifest_files(
    manifest: &SourceManifest,
    sources: &SourceFiles,
) -> Result<()> {
    for file in &manifest.fields().files {
        let (path, expected) = (file.path(), file.sha256());
        let contents = sources
            .get(path)
            .ok_or_else(|| Error::value(format!("manifest source file is missing: {path}")))?;
        let actual = sha256_bytes(contents);
        if actual != expected {
            return Err(Error::value(format!(
                "source digest mismatch for {path}: expected {expected}, got {actual}"
            )));
        }
    }
    Ok(())
}

/// The binding of a profile to its manifest. It names the reference's adapter as the implementation.
pub fn load_binding(
    profile: &DataAdapterProfile,
    manifest: &SourceManifest,
    sources: &SourceFiles,
) -> Result<AdapterBinding> {
    check_manifest(manifest, profile, sources)?;
    AdapterBinding::new(BindingFields {
        schema: BINDING_SCHEMA.to_owned(),
        profile_hash: profile.hash()?,
        source_manifest_hash: manifest.hash()?,
        model_ir_hash: None,
        protocol_version: ADAPTER_PROTOCOL_VERSION.to_owned(),
        adapter_implementation_id: "popperpad.refinement.market_adapter".to_owned(),
    })
}

/// Python's `value[key]`.
fn item<'a>(value: &'a Json, key: &str) -> Result<&'a Json> {
    match value {
        Json::Object(map) => map
            .get(key)
            .ok_or_else(|| Error::new("KeyError", repr_str(key))),
        Json::Array(_) => Err(Error::wrong_type(
            "list indices must be integers or slices, not str",
        )),
        Json::Str(_) => Err(Error::wrong_type(
            "string indices must be integers, not 'str'",
        )),
        other => Err(Error::wrong_type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// The text of a field. No field may be empty, so an empty text stands for a value that is none.
fn text(value: &Json, key: &str) -> Result<String> {
    Ok(item(value, key)?.as_str().unwrap_or_default().to_owned())
}

/// The values that Python's `for` takes from a value.
fn python_iter(value: &Json) -> Result<Vec<Json>> {
    match value {
        Json::Array(items) => Ok(items.clone()),
        Json::Object(map) => Ok(map.keys().map(Json::from).collect()),
        Json::Str(text) => Ok(text.chars().map(|one| one.to_string().into()).collect()),
        other => Err(Error::wrong_type(format!(
            "'{}' object is not iterable",
            other.type_name()
        ))),
    }
}
