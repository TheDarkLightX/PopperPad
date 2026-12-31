//! Commands that write to a pad and list what is in it.

use super::{integer, is_standard, path, plain, write, Shell};
use crate::files;
use crate::pad::Pad;
use clap::Subcommand;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use popperpad_core::gamification::{aggregate_score_events, ScoreFilter};
use popperpad_core::json::loads;
use popperpad_core::log::mapping;
use popperpad_core::schemas::SCHEMA_GAMIFICATION_SCORE_EVENT_V1;
use popperpad_core::{object, pytext, Json, Result};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Initialize a pad directory
    Init,
    /// Add a JSON object to CAS + log
    Add {
        /// Path to object JSON (or '-' for stdin)
        #[arg(long, value_parser = path())]
        json: PathBuf,
    },
    /// Add a blob (bytes) to CAS + log
    BlobPut {
        /// Path to bytes (or '-' for stdin)
        #[arg(long, value_parser = path())]
        path: PathBuf,
        #[arg(long, default_value = "application/octet-stream")]
        media_type: String,
    },
    /// Fetch a blob from CAS
    BlobGet {
        /// Blob ref (sha256:<64hex>)
        blob_ref: String,
        /// Output path (or '-' for stdout)
        #[arg(long, value_parser = path())]
        out: PathBuf,
    },
    /// Consistency checks (hash chain + object validation)
    Doctor {
        /// Exit 0 even if issues are found
        #[arg(long)]
        no_strict: bool,
    },
    /// Write a checkpoint object (log head + event count)
    Checkpoint,
    /// List objects by schema (best-effort, scans log)
    Query {
        /// Object schema to list (e.g. popperpad/hypothesis/v1)
        #[arg(long, default_value = "")]
        schema: String,
        #[arg(long, default_value = "50", value_parser = integer)]
        limit: BigInt,
    },
    /// Derive a leaderboard from score events
    GamificationLeaderboard {
        /// Optional point kind filter, e.g. xp
        #[arg(long)]
        point_kind: Option<String>,
        /// Optional domain ref filter
        #[arg(long)]
        domain: Option<String>,
        /// Optional event kind filter; repeatable
        #[arg(long)]
        event_kind: Vec<String>,
        #[arg(long, default_value = "20", value_parser = integer)]
        limit: BigInt,
    },
}

pub fn run(command: Command, pad: &mut Pad, shell: &mut Shell) -> Result<u8> {
    let shown = match command {
        Command::Init => object! {"ok" => true, "pad" => pad.root().to_string_lossy().as_ref()},
        Command::Add { json } => {
            let value = loads(&shell.read_text(&json)?)?;
            let added = pad.put_object(&value)?;
            object! {"ok" => true, "obj_ref" => added.reference, "record_hash" => added.record_hash}
        }
        Command::BlobPut { path, media_type } => {
            let data = shell.read(&path)?;
            let length = data.len();
            let added = pad.put_blob(data, &media_type)?;
            object! {
                "ok" => true,
                "blob_ref" => added.reference,
                "record_hash" => added.record_hash,
                "bytes" => length,
                "media_type" => media_type,
            }
        }
        Command::BlobGet { blob_ref, out } => {
            let data = pad.get_blob(&blob_ref)?;
            if is_standard(&out) {
                write(shell.output, &data)?;
                return Ok(0);
            }
            files::write(&plain(&out), &data)?;
            object! {
                "ok" => true,
                "blob_ref" => blob_ref,
                "bytes" => data.len(),
                "out" => files::resolve(&out)?.to_string_lossy().as_ref(),
            }
        }
        Command::Doctor { no_strict } => {
            let report = pad.doctor();
            let shown = object! {"ok" => report.ok(), "result" => report.as_json()};
            let code = u8::from(!report.ok() && !no_strict);
            return shell.print(&shown, code);
        }
        Command::Checkpoint => {
            let added = pad.checkpoint()?;
            object! {
                "ok" => true,
                "checkpoint_ref" => added.reference,
                "record_hash" => added.record_hash,
            }
        }
        Command::Query { schema, limit } => {
            object! {"ok" => true, "objects" => query(pad, pytext::strip(&schema), &limit)?}
        }
        Command::GamificationLeaderboard {
            point_kind,
            domain,
            event_kind,
            limit,
        } => {
            let events = pad.objects_by_schema(SCHEMA_GAMIFICATION_SCORE_EVENT_V1)?;
            let filter = ScoreFilter {
                point_kind,
                domain_ref: domain,
                event_kinds: (!event_kind.is_empty()).then(|| event_kind.into_iter().collect()),
            };
            let events = events.iter().filter_map(|(_, event)| event.as_object());
            let mut rows = aggregate_score_events(events, &filter, false)?;
            if limit.is_positive() {
                rows.truncate(limit.to_usize().unwrap_or(usize::MAX));
            }
            object! {"ok" => true, "leaderboard" => rows}
        }
    };
    shell.print(&shown, 0)
}

/// The objects that the log lists, up to `limit` unless it is zero.
fn query(pad: &Pad, schema: &str, limit: &BigInt) -> Result<Vec<Json>> {
    let mut found = Vec::new();
    for record in pad.log.read()?.records() {
        let record = record?;
        let record = mapping(&record)?;
        let text = |name| record.get(name).and_then(Json::as_str);
        let has_schema = schema.is_empty() || text("obj_schema") == Some(schema);
        if text("op") != Some("add_object") || !has_schema {
            continue;
        }
        let Some(reference) = text("obj_ref") else {
            continue;
        };
        let schema = record.get("obj_schema").cloned();
        found.push(query_item(pad, reference, schema.unwrap_or("".into())));
        if !limit.is_zero() && BigInt::from(found.len()) >= *limit {
            break;
        }
    }
    Ok(found)
}

/// An object's names, as far as it can be read.
fn query_item(pad: &Pad, reference: &str, schema: Json) -> Json {
    const NAMES: [&str; 6] = [
        "title",
        "hypothesis_id",
        "domain_id",
        "context_key",
        "recipe_id",
        "edge_type",
    ];
    let mut item = object! {"ref" => reference, "schema" => schema};
    if let (Ok(Json::Object(value)), Json::Object(item)) = (pad.get_object(reference), &mut item) {
        let named = |(name, _): &(String, _)| NAMES.contains(&name.as_str());
        item.extend(value.into_iter().filter(named));
    }
    item
}
