use crate::arguments::{flag, list, map, optional_text, texts};
use crate::Answer;
use popperpad_core::gamification::{aggregate_score_events, ScoreFilter};
use popperpad_core::Json;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    assert_eq!(call, "aggregate", "no such call: gamification.{call}");
    let filter = ScoreFilter {
        point_kind: optional_text(&arguments[1]).map(str::to_owned),
        domain_ref: optional_text(&arguments[2]).map(str::to_owned),
        event_kinds: Some(&arguments[3])
            .filter(|kinds| !kinds.is_null())
            .map(texts),
    };
    let events = list(&arguments[0]).iter().map(map);
    Ok(aggregate_score_events(events, &filter, flag(&arguments[4]))?.into())
}
