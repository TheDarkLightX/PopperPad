//! What people look like on screen: a made-up bird name and a mark, both computed from the key, so that every computer
//! shows the same stranger the same way. A name that somebody chose for themselves replaces the made-up one.

use popperpad_commons::name::Key;
use popperpad_commons::{object, Json};
use popperpad_net::{identity, Store};

const MANNERS: [&str; 32] = [
    "Amber",
    "Brisk",
    "Calm",
    "Careful",
    "Clever",
    "Cosy",
    "Curious",
    "Dappled",
    "Early",
    "Eager",
    "Gentle",
    "Golden",
    "Hasty",
    "Humble",
    "Jolly",
    "Keen",
    "Kindly",
    "Late",
    "Lively",
    "Lucky",
    "Merry",
    "Misty",
    "Nimble",
    "Patient",
    "Plucky",
    "Quiet",
    "Rosy",
    "Silver",
    "Steady",
    "Sunny",
    "Wandering",
    "Witty",
];
/// Each bird belongs to one of the eight outlines that the page can draw.
const BIRDS: [(&str, u8); 32] = [
    ("Heron", 0),
    ("Teal", 1),
    ("Grebe", 2),
    ("Kingfisher", 3),
    ("Owl", 4),
    ("Curlew", 5),
    ("Tern", 6),
    ("Wren", 7),
    ("Egret", 0),
    ("Mallard", 1),
    ("Coot", 2),
    ("Bee-eater", 3),
    ("Kestrel", 4),
    ("Snipe", 5),
    ("Gull", 6),
    ("Robin", 7),
    ("Stork", 0),
    ("Goose", 1),
    ("Diver", 2),
    ("Dipper", 3),
    ("Falcon", 4),
    ("Godwit", 5),
    ("Swift", 6),
    ("Finch", 7),
    ("Crane", 0),
    ("Eider", 1),
    ("Moorhen", 2),
    ("Roller", 3),
    ("Buzzard", 4),
    ("Avocet", 5),
    ("Swallow", 6),
    ("Dunnock", 7),
];

#[must_use]
pub fn made_up_name(key: &Key) -> String {
    let [manner, bird, ..] = key.0;
    format!(
        "{} {}",
        MANNERS[usize::from(manner) % 32],
        BIRDS[usize::from(bird) % 32].0
    )
}

#[must_use]
pub fn name(store: &Store, key: &Key) -> String {
    chosen_name(store, key).unwrap_or_else(|| made_up_name(key))
}

fn chosen_name(store: &Store, key: &Key) -> Option<String> {
    let profile = store.profile(key).ok().flatten()?;
    let (name, _) = identity::read_profile(&profile.body).ok()?;
    Some(name).filter(|name| !name.trim().is_empty())
}

#[must_use]
pub fn mark(key: &Key) -> Json {
    let [_, bird, high, low, ..] = key.0;
    let hue = (u32::from(high) << 8 | u32::from(low)) % 360;
    object! {"hue" => hue, "shape" => u32::from(BIRDS[usize::from(bird) % 32].1)}
}
