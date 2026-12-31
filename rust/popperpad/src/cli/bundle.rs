//! Commands that move copies of a pad's contents, as folders or through other networks.

use super::{integer, path, plain, Shell};
use crate::adapters::bundle::export_bundle;
use crate::adapters::flow::{
    gather_from_pad, import_bundle, prepare_directory, related_refs, sign_bundle, verify_bundle,
    whole_pad,
};
use crate::adapters::ipfs::{self, StorageReceipt};
use crate::adapters::kubo::{KuboClient, DEFAULT_API};
use crate::adapters::{Status, VerificationCheck, VerificationReport};
use crate::files;
use crate::keys::SigningKey;
use crate::market_book::Market;
use crate::pad::Pad;
use clap::{Args, Subcommand};
use num_bigint::BigInt;
use popperpad_core::error::require;
use popperpad_core::imports::{
    bundle_signer_ref, PolicyFields, SignatureAlgorithm, TrustPolicy, TrustedSigner,
};
use popperpad_core::json::{dumps, loads_bytes, Layout};
use popperpad_core::refs::is_ref;
use popperpad_core::{object, Error, Json, Result};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Write objects, and what is needed to check them, to a directory
    Export {
        /// Object refs to export with everything they refer to
        refs: Vec<String>,
        /// Export the whole pad
        #[arg(long)]
        all: bool,
        /// Directory to create
        #[arg(long, value_parser = path())]
        out: PathBuf,
        /// Sign with this Ed25519 private key (PEM)
        #[arg(long, value_parser = path())]
        key: Option<PathBuf>,
        /// A name for the bundle
        #[arg(long, default_value = "popperpad-export")]
        id: String,
        /// Root of an earlier bundle this one follows
        #[arg(long)]
        previous: Vec<String>,
    },
    /// Check every hash in a bundle
    Verify {
        /// Bundle directory
        #[arg(value_parser = path())]
        dir: PathBuf,
    },
    /// Add a bundle's contents to this pad
    Import {
        /// Bundle directory
        #[arg(value_parser = path())]
        dir: PathBuf,
        #[command(flatten)]
        trust: Trust,
    },
}

#[derive(Debug, Args)]
pub struct Trust {
    /// The bundle root you expect, learned from someone you trust
    #[arg(long)]
    root: Option<String>,
    /// Public key of a signer you trust; repeatable. Every signature on the bundle must be from one of them
    #[arg(long, value_name = "HEX")]
    trust_key: Vec<String>,
}

impl Command {
    /// Whether the command makes the pad if there is none.
    pub const fn needs_pad(&self) -> bool {
        matches!(self, Self::Import { .. })
    }
}

/// Share bundles through other networks
#[derive(Debug, Subcommand)]
pub enum Adapter {
    /// Share bundles through an IPFS node
    #[command(subcommand)]
    Ipfs(Ipfs),
}

#[derive(Debug, Subcommand)]
pub enum Ipfs {
    /// Add and pin a bundle, and write a receipt that says where it is
    Publish {
        /// Bundle directory
        #[arg(value_parser = path())]
        dir: PathBuf,
        /// File to create
        #[arg(long, value_parser = path())]
        receipt: PathBuf,
        #[command(flatten)]
        node: Node,
    },
    /// Check that the node has a bundle pinned and returns it unchanged
    Verify {
        /// Receipt written by publish
        #[arg(value_parser = path())]
        receipt: PathBuf,
        #[command(flatten)]
        node: Node,
    },
    /// Fetch a bundle and add its contents to this pad
    Import {
        /// Receipt written by publish
        #[arg(value_parser = path())]
        receipt: PathBuf,
        #[command(flatten)]
        trust: Trust,
        #[command(flatten)]
        node: Node,
    },
}

#[derive(Debug, Args)]
pub struct Node {
    /// The node's RPC address
    #[arg(long, default_value = DEFAULT_API)]
    api: String,
    /// Seconds each request to the node may take
    #[arg(long, default_value = "600", value_parser = integer)]
    timeout: BigInt,
}

impl Node {
    fn client(&self) -> Result<KuboClient> {
        KuboClient::new(&self.api, &self.timeout)
    }
}

impl Adapter {
    /// Whether the command makes the pad if there is none.
    pub const fn needs_pad(&self) -> bool {
        matches!(self, Self::Ipfs(Ipfs::Import { .. }))
    }
}

pub fn run_adapter(command: Adapter, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let Adapter::Ipfs(command) = command;
    let done = match command {
        Ipfs::Publish { dir, receipt, node } => {
            publish(&plain(&dir), &plain(&receipt), &node, || pad.now())
        }
        Ipfs::Verify { receipt, node } => read_receipt(&receipt)
            .and_then(|receipt| ipfs::verify(node.client(), &receipt))
            .map(show_report),
        Ipfs::Import {
            receipt,
            trust,
            node,
        } => fetch(&receipt, &trust, &node, pad),
    };
    finish(done, shell)
}

fn publish(
    folder: &Path,
    receipt_path: &Path,
    node: &Node,
    now: impl FnOnce() -> String,
) -> Result<Json> {
    require(
        !files::exists(receipt_path)?,
        &format!("{} already exists", receipt_path.display()),
    )?;
    let prepared = prepare_directory(folder)?;
    // What is published cannot be taken back, so find out first whether the receipt can be written.
    files::create(receipt_path)?;
    let published = node
        .client()
        .and_then(|client| ipfs::publish(&client, &prepared, folder, now));
    let receipt = published.inspect_err(|_| _ = std::fs::remove_file(receipt_path))?;
    let written = dumps(&receipt.as_json(), Layout::Pretty)? + "\n";
    files::write(receipt_path, written.as_bytes()).map_err(|error| {
        let problem = "the bundle is published, but its receipt could not be written";
        Error::new("RuntimeError", format!("{problem} ({error}): {written}"))
    })?;
    Ok(object! {
        "ok" => true,
        "receipt" => files::resolve(receipt_path)?.to_string_lossy().as_ref(),
        "cid" => receipt.content_id,
        "bundle_root" => receipt.bundle_root,
    })
}

fn read_receipt(path: &Path) -> Result<StorageReceipt> {
    let raw = files::read(&plain(path))?;
    let receipt = loads_bytes(&raw).and_then(|value| StorageReceipt::from_json(&value));
    receipt.map_err(|error| {
        let path = path.display();
        Error::validation(format!("{path} is not a storage receipt: {error}"))
    })
}

fn fetch(receipt: &Path, trust: &Trust, node: &Node, pad: &mut Pad) -> Result<Json> {
    trust.policy()?;
    let receipt = read_receipt(receipt)?;
    let root = &receipt.bundle_root;
    require(
        trust.root.as_ref().is_none_or(|wanted| wanted == root),
        "the receipt is for another bundle than --root",
    )?;
    let policy = trust.policy_for(Some(root))?;
    let retrieved = ipfs::retrieve(&node.client()?, &receipt)?;
    import(&retrieved.path, pad, &policy)
}

pub fn run(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let done = match command {
        Command::Export {
            refs,
            all,
            out,
            key,
            id,
            previous,
        } => {
            let wanted = Export {
                refs,
                all,
                out: plain(&out),
                key,
                id,
                previous,
            };
            export(&wanted, pad)
        }
        Command::Verify { dir } => verify_bundle(&plain(&dir)).map(show_report),
        Command::Import { dir, trust } => trust
            .policy()
            .and_then(|policy| import(&plain(&dir), pad, &policy)),
    };
    finish(done, shell)
}

/// Print what was done, or why it was not.
fn finish(done: Result<Json>, shell: &mut Shell) -> Result<u8> {
    let shown = match done {
        Err(error)
            if error.is_value_error() || error.is_os_error() || error.class == "RuntimeError" =>
        {
            object! {"ok" => false, "error" => error.message}
        }
        done => done?,
    };
    let is_ok = shown.get("ok") == Some(&Json::Bool(true));
    shell.print(&shown, u8::from(!is_ok))
}

struct Export {
    refs: Vec<String>,
    all: bool,
    out: PathBuf,
    key: Option<PathBuf>,
    id: String,
    previous: Vec<String>,
}

fn export(wanted: &Export, pad: &mut Pad) -> Result<Json> {
    let Export { refs, all, out, .. } = wanted;
    require(
        refs.is_empty() == *all,
        "name the objects to export, or use --all",
    )?;
    require(
        !files::exists(out)?,
        &format!("{} already exists", out.display()),
    )?;
    require(
        files::exists(pad.log.path())?,
        &format!("there is no pad at {}", pad.root().display()),
    )?;
    let chosen = if *all {
        whole_pad(pad)?
    } else {
        related_refs(pad, refs)?
    };
    let mut bundle = gather_from_pad(pad, &chosen, refs, &wanted.id, &wanted.previous)?;
    if let Some(key) = &wanted.key {
        sign_bundle(&mut bundle.manifest, &SigningKey::load(&plain(key))?)?;
    }
    let parent = files::parent(out);
    files::make_folders(&parent)?;
    // The folder gets its name once it is complete, so one that has the name is.
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    let folder = files::folder_in(&parent, &format!(".{name}."))?;
    let built = folder.path().join("bundle");
    export_bundle(&bundle.manifest, &built, &bundle.objects, &bundle.blobs)?;
    let checked = verify_bundle(&built)?;
    let problems = checked.checks.iter();
    let problems = problems.filter(|check| check.status == Status::Fail);
    let problems: Vec<&str> = problems.map(|check| check.detail.as_str()).collect();
    require(checked.ok(), &problems.join("; "))?;
    files::rename(&built, out)?;
    Ok(object! {
        "ok" => true,
        "bundle_root" => bundle.manifest.root()?,
        "dir" => files::resolve(out)?.to_string_lossy().as_ref(),
        "objects" => chosen.object_refs.len(),
        "blobs" => chosen.blob_refs.len(),
        "signed" => wanted.key.is_some(),
        "events_left_out" => Vec::from_iter(chosen.events_left_out),
        "evidence_left_out" => Vec::from_iter(chosen.evidence_left_out),
    })
}

impl Trust {
    /// Something from outside the bundle has to vouch for it: its root, or a key that signed it.
    fn policy(&self) -> Result<TrustPolicy> {
        self.policy_for(None)
    }

    /// The same for a bundle whose root is known from elsewhere.
    fn policy_for(&self, known_root: Option<&str>) -> Result<TrustPolicy> {
        require(
            self.root.is_some() || !self.trust_key.is_empty(),
            "say what you trust: --root, --trust-key, or both",
        )?;
        require(
            self.root.as_deref().is_none_or(is_ref),
            "--root must be sha256:<64 lowercase hex digits>",
        )?;
        let keys: BTreeSet<&String> = self.trust_key.iter().collect();
        let mut signers = Vec::new();
        for key in keys {
            let is_lower = !key.contains(|one: char| one.is_ascii_uppercase());
            let public_key = hex::decode(key)
                .ok()
                .filter(|key| is_lower && key.len() == 32);
            let public_key = public_key
                .ok_or_else(|| Error::validation("--trust-key must be 64 lowercase hex digits"))?;
            let key_id = bundle_signer_ref(SignatureAlgorithm::Ed25519, &public_key)?;
            let signer = TrustedSigner::new(key_id, SignatureAlgorithm::Ed25519, &public_key)?;
            signers.push(signer);
        }
        signers.sort_by(|one, other| one.key_id().cmp(other.key_id()));
        let root = known_root.map(str::to_owned).or_else(|| self.root.clone());
        TrustPolicy::new(PolicyFields {
            require_signatures: !signers.is_empty(),
            require_bundle_root_match: root.is_some(),
            expected_bundle_root: root,
            trusted_signers: signers,
            ..PolicyFields::default()
        })
    }
}

fn import(folder: &Path, pad: &mut Pad, policy: &TrustPolicy) -> Result<Json> {
    let imported = import_bundle(folder, pad, policy)?;
    let uncounted = Market::new(pad).recorded().and_then(|market| {
        let mut uncounted = Vec::new();
        for reference in &imported.object_refs {
            if !market.counts(reference)? {
                uncounted.push(reference.clone());
            }
        }
        Ok(uncounted)
    });
    let uncounted = match uncounted {
        // The import is done, so an older fault in the pad must not hide that.
        Err(error) if error.class == "ValidationError" => vec![error.message],
        uncounted => uncounted?,
    };
    let status = if imported.is_imported {
        "imported"
    } else {
        "rejected"
    };
    Ok(object! {
        "ok" => imported.is_imported,
        "status" => status,
        "bundle_root" => imported.bundle_root,
        "objects" => imported.object_refs.len(),
        "blobs" => imported.blob_refs.len(),
        "events_that_do_not_count" => uncounted,
        "checks" => show_checks(imported.checks),
    })
}

fn show_report(report: VerificationReport) -> Json {
    object! {
        "ok" => report.ok(),
        "bundle_root" => &report.bundle_root,
        "checks" => show_checks(report.checks),
    }
}

fn show_checks(checks: Vec<VerificationCheck>) -> Json {
    checks.into()
}
