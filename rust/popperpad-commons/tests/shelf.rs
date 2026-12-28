//! Files kept for others: one exact answer to every question, and an honest number for how much a question finds.

use popperpad_commons::page::MAX_PAGE;
use popperpad_commons::seed::Bytes;
use popperpad_commons::shelf::{
    answer, leaf_count, once_in, pick, pieces, verify, Builder, Keep, Tree, COUNT, DAY, LEAF,
    MAX_PIECES, MAX_SIZE, MAX_TIMES, PIECE,
};
use popperpad_commons::{object, Json, Ref, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const QUESTION: Bytes = [0x5c; 32];

/// Bytes that look random and are the same in every run.
fn data(size: usize, seed: u64) -> Vec<u8> {
    let block = |n: u64| Sha256::digest([seed.to_be_bytes(), n.to_be_bytes()].concat());
    let mut out: Vec<u8> = (0..size.div_ceil(32) as u64).flat_map(block).collect();
    out.truncate(size);
    out
}

fn keep(file: &[u8]) -> Keep {
    Keep {
        root: Tree::of(file).unwrap().root(),
        size: file.len() as u64,
        every: DAY,
        times: 30,
        blobs: pieces(file).map(|(name, _)| name).collect(),
    }
}

/// What a keeper publishes who has exactly these bytes, whether or not they are the right ones.
fn said(file: &[u8], question: &Bytes, window: u64) -> Vec<u8> {
    let tree = Tree::of(file).unwrap();
    show(&tree, file, question, window)
}

fn show(tree: &Tree, file: &[u8], question: &Bytes, window: u64) -> Vec<u8> {
    let leaf = |i: u64| -> Result<Vec<u8>> {
        let from = i as usize * LEAF;
        Ok(file[from..file.len().min(from + LEAF)].to_vec())
    };
    answer(tree, question, window, leaf).unwrap()
}

/// The definition, written the long way round: split at the largest power of two below the number of leaves.
fn slow_root(file: &[u8]) -> Bytes {
    fn top(leaves: &[&[u8]]) -> Vec<u8> {
        if let [leaf] = leaves {
            return Sha256::digest([b"popperpad/commons/shelf/leaf/1\n", *leaf].concat()).to_vec();
        }
        let half = leaves.len().next_power_of_two() / 2;
        let (left, right) = (top(&leaves[..half]), top(&leaves[half..]));
        let inner = [b"popperpad/commons/shelf/inner/1\n", &left[..], &right[..]].concat();
        Sha256::digest(inner).to_vec()
    }
    let leaves: Vec<&[u8]> = file.chunks(LEAF).collect();
    let size = (file.len() as u64).to_be_bytes();
    let whole = [
        b"popperpad/commons/shelf/root/1\n",
        &size[..],
        &top(&leaves),
    ];
    Sha256::digest(whole.concat()).into()
}

#[test]
fn the_root_matches_its_definition_for_every_shape_of_tree() {
    for leaves in 1..40 {
        for spare in [1, LEAF - 1, LEAF] {
            let file = data((leaves - 1) * LEAF + spare, leaves as u64);
            assert_eq!(Tree::of(&file).unwrap().root(), slow_root(&file));
        }
    }
}

#[test]
fn a_tree_grows_from_pieces_of_any_size_that_ends_between_leaves() {
    let file = data(10 * LEAF + 5, 3);
    let whole = Tree::of(&file).unwrap();
    for step in 1..=11 {
        let mut slow = Builder::new(file.len() as u64).unwrap();
        for part in file.chunks(step * LEAF) {
            slow.add(part).unwrap();
        }
        assert_eq!(slow.done().unwrap(), whole);
    }
    let start = || Builder::new(file.len() as u64).unwrap();
    assert!(start().add(&file[..LEAF + 1]).is_err());
    assert!(start().add(&[]).is_err());
    assert!(start().add(&[&file[..], b"x"].concat()).is_err());
    assert!(start().done().is_err());
    let mut half = start();
    half.add(&file[..LEAF]).unwrap();
    assert!(half.done().is_err());
    assert!(Builder::new(0).is_err() && Builder::new(MAX_SIZE + 1).is_err());
    assert!(Tree::of(&[]).is_err());
}

#[test]
fn length_padding_and_inner_nodes_cannot_be_confused() {
    let file = data(3 * LEAF, 1);
    let two = &file[..2 * LEAF];
    let mut others: Vec<Vec<u8>> = vec![
        file.clone(),
        file[..3 * LEAF - 1].to_vec(),
        [&file[..], &[0]].concat(),
        [&file[..], &[0; LEAF]].concat(),
        two.to_vec(),
        // A tree that repeats its last leaf to become even has the same root for both of these.
        [&file[..], &file[2 * LEAF..]].concat(),
    ];
    // The hashes under the top, offered as a file of their own.
    let leaf =
        |data: &[u8]| Sha256::digest([b"popperpad/commons/shelf/leaf/1\n", data].concat()).to_vec();
    others.push([leaf(&file[..LEAF]), leaf(&file[LEAF..2 * LEAF])].concat());
    let roots: BTreeSet<Bytes> = others
        .iter()
        .map(|file| Tree::of(file).unwrap().root())
        .collect();
    assert_eq!(roots.len(), 7);
}

#[test]
fn an_honest_keeper_always_passes() {
    let sizes = [
        1,
        LEAF,
        LEAF + 1,
        19 * LEAF,
        20 * LEAF,
        21 * LEAF + 7,
        333 * LEAF - 1,
    ];
    for size in sizes {
        let file = data(size, 1);
        let (kept, tree) = (keep(&file), Tree::of(&file).unwrap());
        for window in 0..3 {
            let raw = show(&tree, &file, &QUESTION, window);
            let shown = leaf_count(size as u64).min(COUNT as u64);
            assert_eq!(verify(&kept, &QUESTION, window, &raw), Ok(shown));
        }
    }
}

#[test]
fn an_answer_fits_only_its_own_question() {
    let (file, other) = (data(400 * LEAF, 1), data(400 * LEAF, 2));
    let good = said(&file, &QUESTION, 0);
    assert!(verify(&keep(&file), &QUESTION, 0, &good).is_ok());
    for wrong in [
        said(&file, &QUESTION, 1),
        said(&file, &[0x5d; 32], 0),
        said(&other, &QUESTION, 0),
    ] {
        assert!(verify(&keep(&file), &QUESTION, 0, &wrong).is_err());
    }
    assert!(verify(&keep(&other), &QUESTION, 0, &good).is_err());
}

#[test]
fn a_changed_leaf_shows_exactly_when_it_is_asked_for() {
    let file = data(100 * LEAF, 1);
    let (kept, tree) = (keep(&file), Tree::of(&file).unwrap());
    let asked = pick(&QUESTION, &kept.root, 0, 100);
    for lost in 0..100_u64 {
        let mut broken = file.clone();
        broken[lost as usize * LEAF + 17] ^= 1;
        // The hashes are small, so a cheat who lost a part of the file would have kept them.
        let raw = show(&tree, &broken, &QUESTION, 0);
        let held = verify(&kept, &QUESTION, 0, &raw).is_ok();
        assert_eq!(held, !asked.contains(&lost));
    }
}

#[test]
fn no_other_bytes_are_an_answer() {
    // Few enough leaves that every bit that carries a hash, and some of each leaf, can be flipped.
    let file = data(50 * LEAF + 1, 1);
    let (kept, good) = (keep(&file), said(&file, &QUESTION, 0));
    let picks = pick(&QUESTION, &kept.root, 0, 51);
    let shown: usize = picks
        .iter()
        .map(|i| file.len().min((*i as usize + 1) * LEAF) - *i as usize * LEAF)
        .sum();
    assert_eq!(verify(&kept, &QUESTION, 0, &good), Ok(20));
    let places = (0..shown).step_by(1_009).chain(shown..good.len());
    for at in places {
        let mut bad = good.clone();
        bad[at] ^= 1 << (at % 8);
        assert!(verify(&kept, &QUESTION, 0, &bad).is_err(), "{at}");
    }
    let mut swapped = good.clone();
    swapped[..2 * LEAF].rotate_left(LEAF);
    let more = [&good[..], &[0]].concat();
    for bad in [
        &[][..],
        &good[1..],
        &good[..good.len() - 1],
        &good[..good.len() - 32],
        &more,
        &swapped,
        &vec![0; good.len()],
        &vec![0; MAX_PAGE],
    ] {
        assert!(verify(&kept, &QUESTION, 0, bad).is_err());
    }
}

#[test]
fn the_largest_file_has_an_answer_of_the_size_the_docs_promise() {
    assert_eq!(MAX_SIZE, (MAX_PIECES * PIECE) as u64);
    let file = vec![7; MAX_SIZE as usize];
    let (kept, tree) = (keep(&file), Tree::of(&file).unwrap());
    let raw = show(&tree, &file, &QUESTION, 5);
    assert!(raw.len() > COUNT * LEAF && raw.len() < 92_000);
    assert_eq!(verify(&kept, &QUESTION, 5, &raw), Ok(20));
}

#[test]
fn picks_are_fresh_for_every_question_and_cover_the_whole_file() {
    let (root, mut seen) = ([0xab; 32], BTreeSet::new());
    for window in 0..400 {
        let picks = pick(&QUESTION, &root, window, 1_000);
        assert_eq!(picks.len(), COUNT);
        assert!(picks.windows(2).all(|pair| pair[0] < pair[1]) && picks[COUNT - 1] < 1_000);
        seen.extend(picks);
    }
    assert!(seen.len() > 990);
    assert_ne!(
        pick(&QUESTION, &root, 0, 1_000),
        pick(&[1; 32], &root, 0, 1_000)
    );
    assert_eq!(pick(&QUESTION, &root, 0, 7), (0..7).collect::<Vec<_>>());
}

#[test]
fn the_settings_are_read_strictly() {
    let file = data(LEAF + 7, 1);
    let good = keep(&file);
    assert_eq!(Keep::read(&good.json()), Ok(good.clone()));
    let one: Vec<Json> = good.blobs.iter().map(|name| Json::from(*name)).collect();
    let wrong: [(&str, Vec<Json>); 6] = [
        (
            "root",
            vec![
                "AB".repeat(32).into(),
                format!("sha256:{}", "ab".repeat(32)).into(),
                Json::Null,
                5.into(),
            ],
        ),
        (
            "size",
            vec![
                0.into(),
                (MAX_SIZE + 1).into(),
                true.into(),
                "5".into(),
                (-1).into(),
            ],
        ),
        ("leaf", vec![4_095.into(), 8_192.into(), Json::Null]),
        (
            "every",
            vec![0.into(), 1_000_000_000_u64.into(), true.into()],
        ),
        ("times", vec![0.into(), (MAX_TIMES + 1).into()]),
        (
            "blobs",
            vec![
                Json::Null,
                Json::Array(vec![]),
                Json::Array([&one[..], &one[..]].concat()),
                Json::Array(vec!["sha256:12".into()]),
            ],
        ),
    ];
    for (name, values) in wrong {
        for value in values {
            let Json::Object(mut params) = good.json() else {
                unreachable!("settings have names")
            };
            params.insert(name.to_owned(), value.clone());
            assert!(Keep::read(&params.into()).is_err(), "{name} {value:?}");
        }
    }
    assert!(Keep::read(&object! {}).is_err() && Keep::read(&Json::Null).is_err());
}

#[test]
fn a_large_file_travels_as_named_pieces() {
    let file = data(2 * PIECE + 9, 1);
    let kept = keep(&file);
    let parts: Vec<(Ref, &[u8])> = pieces(&file).collect();
    assert_eq!(parts.len(), 3);
    assert!(Keep::read(&kept.json()).is_ok());
    // The keeper has only the order and fetches the bytes by their names.
    let mut tree = Builder::new(kept.size).unwrap();
    for name in &kept.blobs {
        let (_, bytes) = parts.iter().find(|(other, _)| other == name).unwrap();
        assert_eq!(Ref::of(bytes), *name);
        tree.add(bytes).unwrap();
    }
    assert_eq!(tree.done().unwrap().root(), kept.root);
    // The largest order still fits into one line with a long text beside it.
    let largest = Keep {
        size: MAX_SIZE,
        blobs: vec![kept.blobs[0]; MAX_PIECES],
        ..kept
    };
    assert!(Keep::read(&largest.json()).is_ok());
    let line = popperpad_commons::value::encode(&largest.json()).unwrap();
    assert!(line.len() < popperpad_commons::entry::MAX_BYTES / 2);
}

#[test]
fn windows_start_at_due_and_do_not_overlap() {
    let kept = Keep {
        every: 10,
        times: 3,
        ..keep(b"x")
    };
    for at in 90..140 {
        let spans = (0..3).map(|window| kept.span(100, window).unwrap());
        let inside: Vec<u64> = (0..)
            .zip(spans.clone())
            .filter(|(_, (from, to))| (*from..*to).contains(&at))
            .map(|(window, _)| window)
            .collect();
        assert_eq!(kept.window_at(100, at), inside.first().copied());
        assert!(inside.len() <= 1);
        let over = spans.filter(|(_, to)| *to <= at).count() as u64;
        assert_eq!(kept.ended(100, at), over);
    }
    assert!(kept.span(100, 3).is_err());
}

#[test]
fn how_much_damage_a_question_finds_exactly() {
    // The largest file of one order, 1% of it gone, thirty daily questions: missed about once in 400 times.
    let leaves = leaf_count(MAX_SIZE);
    let odds = once_in(leaves, leaves.div_ceil(100), 30).unwrap().unwrap();
    assert!((390..450).contains(&odds), "{odds}");
    // A single question misses it four times in five, so one good answer proves little.
    assert_eq!(once_in(leaves, leaves.div_ceil(100), 1), Ok(Some(1)));
    assert_eq!(once_in(5, 1, 1), Ok(None));
    assert_eq!(once_in(5, 1, 0), Ok(Some(1)));
    assert_eq!(once_in(100, 0, 9), Ok(Some(1)));
    // Certain in the end, without an overflow on the way.
    assert_eq!(once_in(leaves, leaves / 2, MAX_TIMES), Ok(Some(u64::MAX)));
    assert!(once_in(0, 0, 1).is_err() && once_in(5, 6, 1).is_err());
    assert!(once_in(leaves + 1, 0, 1).is_err() && once_in(5, 0, MAX_TIMES + 1).is_err());
}

#[test]
fn the_odds_agree_with_counting() {
    for (leaves, damaged) in [(100, 3), (200, 10), (1_000, 100)] {
        let missed = (0..2_000_u64)
            .filter(|n| {
                let mut question = [0; 32];
                question[..8].copy_from_slice(&n.to_be_bytes());
                pick(&question, &[0xcd; 32], 0, leaves)[0] >= damaged
            })
            .count() as u64;
        // C(leaves - damaged, 20) / C(leaves, 20), times the number of tries. The shift keeps the rounding small.
        let exact = (0..COUNT as u64).fold(2_000_u128 << 40, |left, i| {
            left * u128::from(leaves - damaged - i) / u128::from(leaves - i)
        });
        let exact = (exact >> 40) as u64;
        // Five standard deviations of 2,000 fair draws are at most 112.
        assert!(missed.abs_diff(exact) < 112, "{missed} {exact}");
    }
}
