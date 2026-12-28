//! Bundles on an IPFS node.
//!
//! A bundle is there under a content id, which a receipt keeps. What a node returns is untrusted: a check always works
//! out the bundle's root from the bytes that came back.

use super::bundle::{load_bundle_dir, require_only_bundle_files, LoadedBundle};
use super::kubo::KuboClient;
use super::{VerificationCheck, VerificationReport};
use crate::files::{self, TemporaryFolder};
use popperpad_core::error::require;
use popperpad_core::refs::is_ref;
use popperpad_core::values::freeze_json;
use popperpad_core::{object, Error, Json, Result};
use std::path::{Path, PathBuf};

const RECEIPT_SCHEMA: &str = "popperpad/adapter/storage-receipt/v1";
const FIELDS: [&str; 7] = [
    "adapter",
    "network",
    "bundle_root",
    "content_id",
    "created_at",
    "publisher_ref",
    "signature",
];

/// Where a bundle is.
#[derive(Debug, Clone, PartialEq)]
pub struct StorageReceipt {
    adapter: String,
    network: String,
    pub bundle_root: String,
    pub content_id: String,
    retrieval: Json,
    created_at: String,
    publisher_ref: String,
    signature: String,
}

impl StorageReceipt {
    #[must_use]
    pub fn as_json(&self) -> Json {
        object! {
            "schema" => RECEIPT_SCHEMA,
            "adapter" => &self.adapter,
            "network" => &self.network,
            "bundle_root" => &self.bundle_root,
            "content_id" => &self.content_id,
            "retrieval" => self.retrieval.clone(),
            "created_at" => &self.created_at,
            "publisher_ref" => &self.publisher_ref,
            "signature" => &self.signature,
        }
    }

    pub fn from_json(value: &Json) -> Result<Self> {
        let fields = value.as_object();
        let fields =
            fields.ok_or_else(|| Error::validation("a storage receipt must be an object"))?;
        let others = ["schema", "retrieval"];
        let mut names = FIELDS.iter().chain(&others);
        require(
            fields.len() == FIELDS.len() + others.len()
                && names.all(|name| fields.contains_key(*name)),
            "storage receipt has unknown or missing fields",
        )?;
        require(
            fields["schema"].as_str() == Some(RECEIPT_SCHEMA),
            &format!("storage receipt schema must be {RECEIPT_SCHEMA}"),
        )?;
        let texts: Option<Vec<&str>> = FIELDS.iter().map(|name| fields[*name].as_str()).collect();
        let texts =
            texts.ok_or_else(|| Error::validation("storage receipt fields must be strings"))?;
        let [adapter, network, bundle_root, content_id, created_at, publisher_ref, signature] =
            <[&str; 7]>::try_from(texts)
                .expect("one for each field")
                .map(str::to_owned);
        require(
            is_ref(&bundle_root),
            "storage receipt bundle_root must be sha256:<64hex>",
        )?;
        let retrieval = freeze_json(&fields["retrieval"])?;
        if retrieval.as_object().is_none() {
            return Err(Error::wrong_type("expected object-shaped immutable value"));
        }
        Ok(Self {
            adapter,
            network,
            bundle_root,
            content_id,
            retrieval,
            created_at,
            publisher_ref,
            signature,
        })
    }
}

/// Add a bundle to the node and pin it.
pub fn publish(
    client: &KuboClient,
    prepared: &LoadedBundle,
    folder: &Path,
    now: impl FnOnce() -> String,
) -> Result<StorageReceipt> {
    let cid = client.add_dir(folder)?;
    client.pin(&cid).map_err(|error| {
        let problem = format!("the bundle is on the node as {cid}, but pinning it failed: {error}");
        Error::new("RuntimeError", problem)
    })?;
    Ok(StorageReceipt {
        adapter: "ipfs-cid-v1".to_owned(),
        network: "ipfs".to_owned(),
        bundle_root: prepared.manifest.root()?,
        retrieval: object! {"kind" => "cid", "value" => &cid},
        content_id: cid,
        created_at: now(),
        publisher_ref: String::new(),
        signature: String::new(),
    })
}

/// A bundle that came from the node. Its folder goes away when this is dropped.
pub struct Retrieved {
    _folder: TemporaryFolder,
    pub path: PathBuf,
}

pub fn retrieve(client: &KuboClient, receipt: &StorageReceipt) -> Result<Retrieved> {
    let folder = files::temporary_folder("popperpad_ipfs_")?;
    client.get(&receipt.content_id, folder.path())?;
    let mut found = files::below(folder.path())?;
    found.retain(|path| path.parent() == Some(folder.path()) && path.is_dir());
    match <[PathBuf; 1]>::try_from(found) {
        Ok([path]) => Ok(Retrieved {
            _folder: folder,
            path,
        }),
        Err(_) => Err(Error::validation(
            "expected exactly one retrieved bundle directory",
        )),
    }
}

/// Whether the node has the bundle pinned and returns it unchanged.
pub fn verify(client: Result<KuboClient>, receipt: &StorageReceipt) -> Result<VerificationReport> {
    let mut checks = Vec::new();
    look(client, receipt, &mut checks).or_else(|(name, error): (_, Error)| {
        checks.push(VerificationCheck::failed(name, error.message));
        Ok::<(), Error>(())
    })?;
    Ok(VerificationReport {
        bundle_root: receipt.bundle_root.clone(),
        checks,
    })
}

/// Add each check that was made. The error is the name of the one that could not be, and why.
fn look(
    client: Result<KuboClient>,
    receipt: &StorageReceipt,
    checks: &mut Vec<VerificationCheck>,
) -> std::result::Result<(), (&'static str, Error)> {
    let in_check = |name| move |error| (name, error);
    let client = client.map_err(in_check("client"))?;
    let is_pinned = client.is_pinned(&receipt.content_id);
    let is_pinned = is_pinned.map_err(in_check("pinned"))?;
    checks.push(VerificationCheck::whether("pinned", is_pinned));
    let fetched = retrieve(&client, receipt).map_err(in_check("retrieval"))?;
    let root = load_bundle_dir(&fetched.path).and_then(|loaded| {
        require_only_bundle_files(&fetched.path, &loaded.manifest)?;
        loaded.manifest.root()
    });
    let root = root.map_err(in_check("bundle_load"))?;
    let is_same = root == receipt.bundle_root;
    checks.push(VerificationCheck::whether("bundle_root_matches", is_same));
    checks.push(VerificationCheck::passed("object_hashes"));
    Ok(())
}
