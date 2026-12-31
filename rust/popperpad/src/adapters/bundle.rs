//! A bundle: a folder with objects, blobs and a manifest that names them all.

use crate::files;
use popperpad_core::canonical::canonical_json_bytes;
use popperpad_core::codec::{canonical_hash, sha256_bytes};
use popperpad_core::error::require;
use popperpad_core::imports::{BundleSignature, SignatureAlgorithm};
use popperpad_core::json::loads_unique;
use popperpad_core::refs::{as_ref, hex_pair, is_ref};
use popperpad_core::schemas::SCHEMA_BUNDLE_MANIFEST_V1;
use popperpad_core::values::freeze_json_at;
use popperpad_core::{object, Error, Json, Map, Result};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

// The reference has the same limits. A bundle that one of the two writes must be small enough for the other.
/// Besides its payloads, all of a bundle's manifest is in memory at once.
pub const MAX_MANIFEST_BYTES: u64 = 1_048_576;
/// The largest object or blob, and all of them together. They are in memory at once too.
const MAX_PAYLOAD_BYTES: u64 = 67_108_864;
pub const MAX_TOTAL_PAYLOAD_BYTES: u64 = 268_435_456;
/// How many refs a list may have. The limit for the bytes of a manifest is reached sooner.
const MAX_BUNDLE_REFS: usize = 100_000;
const CONTENT_DOMAIN: &str = "bundle-content/v1";
const MANIFEST_DOMAIN: &str = "bundle-manifest/v1";
const UNSIGNED_MANIFEST_DOMAIN: &str = "bundle-manifest-unsigned/v1";
const MANIFEST_FIELDS: [&str; 12] = [
    "schema",
    "bundle_id",
    "created_at",
    "producer",
    "root_hash",
    "object_refs",
    "blob_refs",
    "entry_refs",
    "previous_bundle_refs",
    "signatures",
    "storage_hints",
    "anchor_hints",
];

fn refused(problem: impl Into<String>) -> Error {
    Error::validation(problem)
}

fn is_sorted_unique(refs: &[String]) -> bool {
    refs.windows(2).all(|pair| pair[0] < pair[1])
}

fn has_shared(some: &[String], others: &[String]) -> bool {
    some.iter().any(|one| others.binary_search(one).is_ok())
}

// --- the manifest ---

/// What is in a bundle. All refs are sorted, and none is there twice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Content {
    pub object_refs: Vec<String>,
    pub blob_refs: Vec<String>,
    /// The objects for which somebody would read the bundle.
    pub entry_refs: Vec<String>,
    pub previous_bundle_refs: Vec<String>,
}

impl Content {
    fn lists(&self) -> [(&'static str, &Vec<String>); 4] {
        [
            ("object_refs", &self.object_refs),
            ("blob_refs", &self.blob_refs),
            ("entry_refs", &self.entry_refs),
            ("previous_bundle_refs", &self.previous_bundle_refs),
        ]
    }

    /// What follows from the other refs and the names of the bundle's files.
    fn as_json(&self) -> Map {
        let lists = self.lists().into_iter();
        lists
            .map(|(name, refs)| (name.to_owned(), refs.clone().into()))
            .collect()
    }

    pub fn root(&self) -> Result<String> {
        canonical_hash(CONTENT_DOMAIN, &Json::Object(self.as_json()))
    }

    /// The file `indexes/refs.json`.
    fn index(&self) -> Result<Vec<u8>> {
        canonical_json_bytes(&object! {
            "object_refs" => self.object_refs.clone(),
            "blob_refs" => self.blob_refs.clone(),
        })
    }

    fn check_overlaps(&self, subject: &str) -> Result<()> {
        let is_object = |entry: &String| self.object_refs.binary_search(entry).is_ok();
        require(
            self.entry_refs.iter().all(is_object),
            &format!("{subject}entry_refs must be a subset of object_refs"),
        )?;
        require(
            !has_shared(&self.blob_refs, &self.object_refs),
            &format!("{subject}object_refs and blob_refs must be disjoint"),
        )
    }
}

/// A signature as a manifest holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub key_id: String,
    pub signature: [u8; 64],
}

impl Signature {
    fn from_json(value: &Json, path: &str) -> Result<Self> {
        let Json::Object(fields) = value else {
            return Err(refused(format!(
                "signature at {path} must be an owned object"
            )));
        };
        let names = ["algorithm", "key_id", "signature_hex"];
        let is_whole =
            fields.len() == names.len() && names.iter().all(|name| fields.contains_key(*name));
        require(
            is_whole,
            &format!("signature at {path} has unknown or missing fields"),
        )?;
        let text = |name: &str| fields[name].as_str();
        require(
            text("algorithm") == Some(SignatureAlgorithm::Ed25519.as_str()),
            &format!("unsupported signature algorithm at {path}"),
        )?;
        let key_id = text("key_id").filter(|key_id| is_ref(key_id));
        let key_id =
            key_id.ok_or_else(|| refused(format!("signature key_id at {path} is invalid")))?;
        let digits = text("signature_hex").filter(|digits| digits.chars().count() == 128);
        let digits = digits
            .ok_or_else(|| refused(format!("signature_hex at {path} must encode 64 bytes")))?;
        require(
            digits.to_lowercase() == digits,
            &format!("signature_hex at {path} must be lowercase"),
        )?;
        let signature = read_hex(digits).map_or_else(
            || Err(refused(format!("signature_hex at {path} is invalid"))),
            |signature| {
                let length = refused(format!("signature_hex at {path} must encode 64 bytes"));
                signature.try_into().map_err(|_| length)
            },
        )?;
        Ok(Self {
            key_id: key_id.to_owned(),
            signature,
        })
    }

    fn as_json(&self) -> Json {
        object! {
            "algorithm" => SignatureAlgorithm::Ed25519,
            "key_id" => &self.key_id,
            "signature_hex" => hex::encode(self.signature),
        }
    }
}

/// Python's `bytes.fromhex(text)`, which leaves out spaces between the bytes.
fn read_hex(text: &str) -> Option<Vec<u8>> {
    let spaces = |one: char| matches!(one, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c');
    let bytes = text.split(spaces).filter(|part| !part.is_empty());
    let bytes: Option<Vec<Vec<u8>>> = bytes.map(|part| hex::decode(part).ok()).collect();
    bytes.map(|parts| parts.concat())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Manifest {
    pub bundle_id: String,
    pub created_at: String,
    producer: Json,
    root_hash: String,
    pub content: Content,
    /// Sorted by their keys, one for each.
    signatures: Vec<Signature>,
    storage_hints: Vec<Json>,
    anchor_hints: Vec<Json>,
}

impl Manifest {
    /// The manifest of a new bundle without a signature.
    pub fn new(bundle_id: &str, content: Content, created_at: &str) -> Result<Self> {
        require(
            !bundle_id.is_empty(),
            "bundle_id must be a non-empty string",
        )?;
        for (_, refs) in content.lists() {
            if let Some(wrong) = refs.iter().find(|one| !is_ref(one)) {
                let wrong = popperpad_core::pyrepr::repr_str(wrong);
                let problem = format!("invalid ref (expected sha256:<64hex>): {wrong}");
                return Err(refused(problem));
            }
            require(is_sorted_unique(refs), "refs must be sorted and unique")?;
        }
        content.check_overlaps("")?;
        for (name, refs) in content.lists() {
            check_length(name, refs.len())?;
        }
        Ok(Self {
            bundle_id: bundle_id.to_owned(),
            created_at: created_at.to_owned(),
            producer: object! {"name" => "PopperPad", "version" => "0.1.0"},
            root_hash: content.root()?,
            content,
            signatures: Vec::new(),
            storage_hints: Vec::new(),
            anchor_hints: Vec::new(),
        })
    }

    /// Read a manifest that anybody can have written.
    fn from_json(fields: &Map) -> Result<Self> {
        let is_whole = fields.len() == MANIFEST_FIELDS.len()
            && MANIFEST_FIELDS
                .iter()
                .all(|name| fields.contains_key(*name));
        require(is_whole, "manifest has unknown or missing fields")?;
        let text = |name: &str| fields[name].as_str().unwrap_or_default().to_owned();
        require(
            text("schema") == SCHEMA_BUNDLE_MANIFEST_V1,
            &format!("manifest schema must be {SCHEMA_BUNDLE_MANIFEST_V1}"),
        )?;
        require(
            fields["producer"].as_object().is_some(),
            "manifest producer must be an object",
        )?;
        let [bundle_id, created_at, root_hash] = ["bundle_id", "created_at", "root_hash"].map(text);
        require(
            !bundle_id.is_empty(),
            "manifest bundle_id must be non-empty",
        )?;
        require(
            !created_at.is_empty(),
            "manifest created_at must be non-empty",
        )?;
        require(is_ref(&root_hash), "manifest root_hash is invalid")?;
        let producer = freeze_json_at(&fields["producer"], "$.producer")?;
        let content = Content {
            object_refs: read_refs(fields, "object_refs")?,
            blob_refs: read_refs(fields, "blob_refs")?,
            entry_refs: read_refs(fields, "entry_refs")?,
            previous_bundle_refs: read_refs(fields, "previous_bundle_refs")?,
        };
        content.check_overlaps("manifest ")?;
        let signatures = read_list(fields, "signatures")?.iter().enumerate();
        let signatures: Vec<Signature> = signatures
            .map(|(at, value)| Signature::from_json(value, &format!("$.signatures[{at}]")))
            .collect::<Result<_>>()?;
        require(
            signatures
                .windows(2)
                .all(|pair| pair[0].key_id < pair[1].key_id),
            "manifest signatures must use sorted and unique key_ids",
        )?;
        Ok(Self {
            storage_hints: read_hints(fields, "storage_hints")?,
            anchor_hints: read_hints(fields, "anchor_hints")?,
            bundle_id,
            created_at,
            producer,
            root_hash,
            content,
            signatures,
        })
    }

    fn as_json(&self) -> Map {
        let signatures = self.signatures.iter().map(Signature::as_json);
        let mut fields = self.content.as_json();
        fields.extend([
            ("schema".to_owned(), SCHEMA_BUNDLE_MANIFEST_V1.into()),
            ("bundle_id".to_owned(), Json::from(&self.bundle_id)),
            ("created_at".to_owned(), Json::from(&self.created_at)),
            ("producer".to_owned(), self.producer.clone()),
            ("root_hash".to_owned(), Json::from(&self.root_hash)),
            (
                "signatures".to_owned(),
                signatures.collect::<Vec<_>>().into(),
            ),
            (
                "storage_hints".to_owned(),
                self.storage_hints.clone().into(),
            ),
            ("anchor_hints".to_owned(), self.anchor_hints.clone().into()),
        ]);
        fields
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        canonical_json_bytes(&Json::Object(self.as_json()))
    }

    /// The hash of the whole manifest, which stands for the bundle.
    pub fn root(&self) -> Result<String> {
        canonical_hash(MANIFEST_DOMAIN, &Json::Object(self.as_json()))
    }

    /// The hash of the manifest without its signatures, which is what they sign.
    pub fn unsigned_root(&self) -> Result<String> {
        let mut unsigned = self.as_json();
        unsigned.insert("signatures".to_owned(), Json::Array(Vec::new()));
        canonical_hash(UNSIGNED_MANIFEST_DOMAIN, &Json::Object(unsigned))
    }

    /// What the manifest says that the hash of its content is.
    #[must_use]
    pub fn root_hash(&self) -> &str {
        &self.root_hash
    }

    pub fn add_signature(&mut self, signature: Signature) {
        self.signatures.push(signature);
        self.signatures
            .sort_by(|one, other| one.key_id.cmp(&other.key_id));
    }

    pub fn signatures(&self) -> Result<Vec<BundleSignature>> {
        let signatures = self.signatures.iter();
        signatures
            .map(|one| {
                BundleSignature::new(
                    one.key_id.clone(),
                    SignatureAlgorithm::Ed25519,
                    &one.signature,
                )
            })
            .collect()
    }
}

fn check_length(name: &str, length: usize) -> Result<()> {
    require(
        length <= MAX_BUNDLE_REFS,
        &format!("manifest {name} exceeds the ref limit"),
    )
}

fn read_list<'a>(fields: &'a Map, name: &str) -> Result<&'a [Json]> {
    let list = fields[name].as_array();
    list.ok_or_else(|| refused(format!("manifest {name} must be an array")))
}

fn read_refs(fields: &Map, name: &str) -> Result<Vec<String>> {
    let list = read_list(fields, name)?;
    check_length(name, list.len())?;
    let refs: Option<Vec<String>> = list
        .iter()
        .map(|value| as_ref(value).map(str::to_owned))
        .collect();
    let refs = refs.ok_or_else(|| refused(format!("manifest {name} contains an invalid ref")))?;
    require(
        is_sorted_unique(&refs),
        &format!("manifest {name} must be sorted and unique"),
    )?;
    Ok(refs)
}

fn read_hints(fields: &Map, name: &str) -> Result<Vec<Json>> {
    let hints = read_list(fields, name)?.iter().enumerate();
    hints
        .map(|(at, hint)| {
            let path = format!("$.{name}[{at}]");
            let hint = freeze_json_at(hint, &path)?;
            let problem = format!("metadata at {path} must be an object");
            require(hint.as_object().is_some(), &problem)?;
            Ok(hint)
        })
        .collect()
}

// --- the folder ---

/// The bytes of a bundle's objects or blobs, by their refs.
pub type Payloads = BTreeMap<String, Vec<u8>>;

/// Where a payload is in a bundle.
fn payload_path(folder: &str, reference: &str, suffix: &str) -> String {
    let (start, rest) = hex_pair(reference).expect("a manifest holds only refs");
    format!("{folder}/sha256/{start}/sha256-{start}{rest}{suffix}")
}

/// Write the bundle into a folder.
pub fn export_bundle(
    manifest: &Manifest,
    out: &Path,
    objects: &Payloads,
    blobs: &Payloads,
) -> Result<()> {
    files::make_folders(out)?;
    let write = |name: &str, data: &[u8]| {
        let path = out.join(name);
        files::make_folders(path.parent().unwrap_or(out))?;
        files::write(&path, data)
    };
    let content = &manifest.content;
    for (folder, kind, refs, payloads, suffix) in [
        ("objects", "object", &content.object_refs, objects, ".json"),
        ("blobs", "blob", &content.blob_refs, blobs, ""),
    ] {
        for reference in refs {
            let missing = || refused(format!("missing {kind} bytes for {reference}"));
            let payload = payloads.get(reference).ok_or_else(missing)?;
            require(
                sha256_bytes(payload) == *reference,
                &format!("{kind} bytes do not hash to {reference}"),
            )?;
            write(&payload_path(folder, reference, suffix), payload)?;
        }
    }
    write("indexes/refs.json", &content.index()?)?;
    write("manifest.json", &manifest.bytes()?)
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedBundle {
    pub manifest: Manifest,
    pub objects: Payloads,
    pub blobs: Payloads,
}

/// Python's `Path(path).resolve(strict=True)`: every part of the path must be there.
fn resolve_strict(path: &Path) -> Result<PathBuf> {
    let path = files::resolve(path)?;
    let ways: Vec<&Path> = path.ancestors().collect();
    for way in ways.into_iter().rev() {
        fs::symlink_metadata(way).map_err(|error| files::os_error(&error, way))?;
    }
    Ok(path)
}

/// One file of a bundle, which must be a plain one inside of the folder and not be larger than allowed.
fn read_bundle_file(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut path = root.to_owned();
    for part in name.split('/') {
        path.push(part);
        require(
            !path.is_symlink(),
            &format!("bundle path must not contain symlinks: {name}"),
        )?;
    }
    require(
        path.is_file(),
        &format!("bundle file is missing or not regular: {name}"),
    )?;
    let failed = |error| files::os_error(&error, &path);
    let too_large = format!("bundle file exceeds byte limit: {name}");
    let size = fs::metadata(&path).map_err(failed)?.len();
    require(size <= limit, &too_large)?;
    let resolved = files::resolve(&path)?;
    require(
        resolved.starts_with(root),
        &format!("bundle path escapes root: {name}"),
    )?;
    let mut data = Vec::new();
    let file = File::open(&path).map_err(failed)?;
    let read = file.take(limit + 1).read_to_end(&mut data);
    read.map_err(|error| files::os_error_without_path(&error))?;
    require(data.len() as u64 <= limit, &too_large)?;
    Ok(data)
}

fn decode_manifest(raw: &[u8]) -> Result<Map> {
    require(!raw.is_empty(), "manifest.json is empty")?;
    let twice = |key: &str| refused(format!("duplicate manifest key: {key}"));
    let parsed = loads_unique(raw, twice).map_err(|error| match error.class {
        "UnicodeDecodeError" | "JSONDecodeError" => {
            refused(format!("manifest.json is not valid JSON: {error}"))
        }
        _ => error,
    })?;
    let canonical = canonical_json_bytes(&parsed);
    let Json::Object(fields) = parsed else {
        return Err(refused("manifest.json must contain an object"));
    };
    require(canonical? == raw, "manifest.json must use canonical bytes")?;
    Ok(fields)
}

/// Read a bundle that anybody can have made. All of it is checked before anything is returned.
pub fn load_bundle_dir(folder: &Path) -> Result<LoadedBundle> {
    let root = resolve_strict(folder)?;
    require(root.is_dir(), "bundle path must be a directory")?;
    let raw = read_bundle_file(&root, "manifest.json", MAX_MANIFEST_BYTES)?;
    let manifest = Manifest::from_json(&decode_manifest(&raw)?)?;
    let mut room = MAX_TOTAL_PAYLOAD_BYTES;
    let mut load = |folder: &str, refs: &[String], suffix: &str| -> Result<Payloads> {
        let mut payloads = Payloads::new();
        for reference in refs {
            let name = payload_path(folder, reference, suffix);
            let data = read_bundle_file(&root, &name, MAX_PAYLOAD_BYTES.min(room))?;
            require(
                sha256_bytes(&data) == *reference,
                &format!("payload hash mismatch for {reference}"),
            )?;
            room -= data.len() as u64;
            payloads.insert(reference.clone(), data);
        }
        Ok(payloads)
    };
    let objects = load("objects", &manifest.content.object_refs, ".json")?;
    let blobs = load("blobs", &manifest.content.blob_refs, "")?;
    require(
        manifest.content.root()? == manifest.root_hash,
        "manifest root_hash does not match content",
    )?;
    Ok(LoadedBundle {
        manifest,
        objects,
        blobs,
    })
}

/// Refuse a folder that holds anything which an export of this bundle would not have written.
pub fn require_only_bundle_files(folder: &Path, manifest: &Manifest) -> Result<()> {
    let root = resolve_strict(folder)?;
    let content = &manifest.content;
    let objects = content.object_refs.iter();
    let blobs = content.blob_refs.iter();
    let mut expected: Vec<String> = objects
        .map(|reference| payload_path("objects", reference, ".json"))
        .chain(blobs.map(|reference| payload_path("blobs", reference, "")))
        .collect();
    let index = "indexes/refs.json";
    expected.extend(["manifest.json", index].map(str::to_owned));
    expected.sort_unstable();
    for path in files::below(&root)? {
        let name = path.strip_prefix(&root).unwrap_or(&path);
        let name = name.to_string_lossy();
        let is_expected = || {
            expected
                .binary_search_by(|one| one.as_str().cmp(&name))
                .is_ok()
        };
        require(
            !path.is_symlink() && (path.is_dir() || is_expected()),
            &format!("not part of the bundle: {name}"),
        )?;
    }
    if files::exists(&root.join(index))? {
        let data = read_bundle_file(&root, index, MAX_MANIFEST_BYTES)?;
        require(
            data == content.index()?,
            "indexes/refs.json does not match the manifest",
        )?;
    }
    Ok(())
}
