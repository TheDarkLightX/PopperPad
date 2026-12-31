//! The files that are compiled into the core are the ones that the Python reference reads.

use popperpad_core::refinement::profile::{PROFILE_JSON, SOURCE_MANIFEST_JSON};

#[test]
fn the_built_in_files_are_those_of_the_reference() {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../src/popperpad/refinement/profiles"
    );
    for (name, built_in) in [
        ("market_single_slot_v1.json", PROFILE_JSON),
        ("market_single_slot_v1.sources.json", SOURCE_MANIFEST_JSON),
    ] {
        let file = std::fs::read(format!("{folder}/{name}")).expect("a file of the reference");
        assert!(file == built_in, "{name} differs");
    }
}
