//! A leaderboard derived from append-only score events.

use crate::error::{Error, Result};
use crate::json::{Json, Map};
use crate::object;
use crate::schemas::SCHEMA_GAMIFICATION_SCORE_EVENT_V1;
use crate::validate::validate_score_event;
use num_bigint::BigInt;
use std::collections::{BTreeMap, BTreeSet};

/// Which score events count. An absent filter lets every event through.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoreFilter {
    pub point_kind: Option<String>,
    pub domain_ref: Option<String>,
    pub event_kinds: Option<BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderboardRow {
    pub agent_ref: String,
    pub point_kind: String,
    pub domain_ref: Option<String>,
    pub points: BigInt,
    pub event_count: usize,
}

impl From<LeaderboardRow> for Json {
    fn from(row: LeaderboardRow) -> Self {
        object! {
            "agent_ref" => row.agent_ref,
            "point_kind" => row.point_kind,
            "domain_ref" => row.domain_ref,
            "points" => row.points,
            "event_count" => row.event_count,
        }
    }
}

/// Adds up the events for each agent, kind of points and domain, most points first.
///
/// An invalid event is an error when `strict`. Otherwise invalid and other objects are skipped, so that a public
/// index can keep rendering while it reports them elsewhere.
pub fn aggregate_score_events<'a>(
    events: impl IntoIterator<Item = &'a Map>,
    filter: &ScoreFilter,
    strict: bool,
) -> Result<Vec<LeaderboardRow>> {
    let mut totals: BTreeMap<_, (BigInt, usize)> = BTreeMap::new();
    for event in events {
        match check_event(event) {
            Ok(()) => {}
            Err(error) if strict => return Err(error),
            Err(_) => continue,
        }
        let Some(score) = Score::read(event).filter(|score| filter.admits(score)) else {
            continue;
        };
        let key = (score.agent_ref, score.point_kind, score.domain_ref);
        let (points, count) = totals.entry(key).or_default();
        *points += score.point_delta;
        *count += 1;
    }
    let mut rows: Vec<LeaderboardRow> = totals
        .into_iter()
        .map(
            |((agent_ref, point_kind, domain_ref), total)| LeaderboardRow {
                agent_ref: agent_ref.to_owned(),
                point_kind: point_kind.to_owned(),
                domain_ref: domain_ref.map(str::to_owned),
                points: total.0,
                event_count: total.1,
            },
        )
        .collect();
    // Rows of equal points stay in the order of agent, kind and domain.
    rows.sort_by(|left, right| right.points.cmp(&left.points));
    Ok(rows)
}

fn check_event(event: &Map) -> Result<()> {
    if event.get("schema").and_then(Json::as_str) != Some(SCHEMA_GAMIFICATION_SCORE_EVENT_V1) {
        return Err(Error::value("expected score event"));
    }
    validate_score_event(event)
}

/// What a valid score event says about points.
struct Score<'a> {
    agent_ref: &'a str,
    event_kind: &'a str,
    point_kind: &'a str,
    domain_ref: Option<&'a str>,
    point_delta: &'a BigInt,
}

impl<'a> Score<'a> {
    fn read(event: &'a Map) -> Option<Self> {
        let text = |name| event.get(name).and_then(Json::as_str);
        Some(Self {
            agent_ref: text("agent_ref")?,
            event_kind: text("event_kind")?,
            point_kind: text("point_kind")?,
            domain_ref: text("domain_ref"),
            point_delta: event.get("point_delta")?.as_int()?,
        })
    }
}

impl ScoreFilter {
    fn admits(&self, score: &Score<'_>) -> bool {
        let point_kind = self.point_kind.as_deref();
        let domain_ref = self.domain_ref.as_deref();
        point_kind.is_none_or(|kind| kind == score.point_kind)
            && domain_ref.is_none_or(|domain| Some(domain) == score.domain_ref)
            && self
                .event_kinds
                .as_ref()
                .is_none_or(|kinds| kinds.contains(score.event_kind))
    }
}
