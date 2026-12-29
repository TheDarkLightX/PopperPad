use super::*;
use popperpad_commons::bind::{self, Cover};
use popperpad_commons::entry::told_two_stories;
use popperpad_commons::value::MAX_INT;
use popperpad_core::object;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use tempfile::TempDir;

/// A person who writes lines without a store.
struct Writer {
    me: Me,
    last: Option<Entry>,
}

impl Writer {
    fn new(seed: u32) -> Self {
        let mut secret = [0; 16];
        secret[..4].copy_from_slice(&seed.to_be_bytes());
        Self {
            me: Me::for_tests(secret),
            last: None,
        }
    }

    fn key(&self) -> Key {
        self.me.id
    }

    fn say(&mut self, kind: &str, body: Json, at: u64) -> Vec<u8> {
        let draft = Draft {
            keys: self.me.keys,
            seq: self.last.as_ref().map_or(0, |last| last.seq + 1),
            prev: self.last.as_ref().map(|last| last.id),
            at,
            kind,
            body,
        };
        let new = entry::write(draft, |message| self.me.sign(message)).expect("a valid line");
        self.last = Some(new.clone());
        new.raw
    }

    fn notes(&mut self, count: usize, at: u64) -> Vec<Vec<u8>> {
        (0..count)
            .map(|i| self.say("note", object! {"n" => i}, at))
            .collect()
    }

    /// The same key with the same past on another computer.
    fn twin(&self) -> Self {
        Self {
            me: self.me.clone(),
            last: self.last.clone(),
        }
    }
}

fn home() -> (TempDir, Store) {
    home_with(Limits::default())
}

fn home_with(limits: Limits) -> (TempDir, Store) {
    let folder = tempfile::tempdir().expect("a folder");
    let store = open_home_with(&folder.path().join("home"), limits).expect("a new store");
    (folder, store)
}

fn take(store: &Store, raws: &[Vec<u8>]) -> Taken {
    let raws = raws.iter().map(Vec::as_slice);
    store.take(raws, 100).expect("a working store")
}

fn count(store: &Store, table: &str) -> u64 {
    let sql = format!("SELECT count(*) FROM {table}");
    store
        .read(|db| Ok(db.query_row(&sql, [], |row| row.get(0))?))
        .expect("a table")
}

/// What the sums say has to be what is there.
pub fn audit(store: &Store) {
    let (off, lanes): (u64, u64) = store
        .read(|db| {
            let mut wrong = 0;
            let mut find = db.prepare("SELECT id, bytes, apart, seq, ref FROM feeds")?;
            let mut feeds = find.query([])?;
            while let Some(row) = feeds.next()? {
                let (id, bytes, apart): (i64, u64, u64) = (row.get(0)?, row.get(1)?, row.get(2)?);
                let mut sums = [0, 0];
                let mut lines = db.prepare("SELECT raw, main IS NULL FROM entries WHERE feed = ?")?;
                let mut lines = lines.query([id])?;
                while let Some(line) = lines.next()? {
                    let new = entry::trusted(&line.get::<_, Vec<u8>>(0)?)?;
                    let beside: bool = line.get(1)?;
                    sums[usize::from(beside)] += cost(&new, names(&new.body).len());
                }
                let sql = "SELECT ifnull(sum(size), 0) FROM blobs WHERE feed = ?";
                let blobs: u64 = db.query_row(sql, [id], |row| row.get(0))?;
                wrong += u64::from(bytes != sums[0] + sums[1] + blobs || apart != sums[1]);
                let sql = "SELECT max(seq) FROM entries WHERE feed = ? AND main = 1";
                let last: u64 = db.query_row(sql, [id], |row| row.get(0))?;
                wrong += u64::from(last != row.get::<_, u64>(3)?);
            }
            let sql = "SELECT count(*) FROM lanes WHERE bytes <> \
                       (SELECT ifnull(sum(bytes), 0) FROM feeds WHERE feeds.lane = lanes.lane)";
            let held = "SELECT count(*) FROM names WHERE held <> EXISTS(SELECT 1 FROM blobs WHERE blobs.ref = names.ref)";
            wrong += db.query_row(held, [], |row| row.get::<_, u64>(0))?;
            Ok((wrong, db.query_row(sql, [], |row| row.get(0))?))
        })
        .expect("a working store");
    assert_eq!((off, lanes), (0, 0), "sums that do not match");
}

#[test]
fn a_home_is_made_once_and_is_its_owners_alone() {
    let folder = tempfile::tempdir().expect("a folder");
    let home = folder.path().join("home");
    let store = open_home(&home).expect("a new store");
    let me = store.me().id;
    assert_eq!(
        store.unsure(),
        Ok(None),
        "a new key has written nothing elsewhere"
    );
    store
        .append("note", object! {"n" => 1}, 5, &[], &[])
        .expect("the first line");
    for file in fs::read_dir(&home).expect("a folder") {
        let file = file.expect("a file");
        let mode = file.metadata().expect("its rights").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{:?}", file.file_name());
    }
    let mode = fs::metadata(&home).expect("a folder").permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    drop(store);

    let again = open_home(&home).expect("the same store");
    assert_eq!((again.me().id, again.unsure()), (me, Ok(None)));
    assert_eq!(
        again.head(&me).expect("a feed").map(|head| head.seq),
        Some(0)
    );
    drop(again);
    fs::remove_file(home.join("me.json")).expect("a lost key");
    let error = open_home(&home).err().expect("no key");
    assert!(error.message.contains("twelve words"), "{error}");
}

#[test]
fn lines_of_our_own_follow_each_other() {
    let (_folder, store) = home();
    let me = store.me().id;
    let first = store
        .append("note", object! {"n" => 1}, 1_000, &[], &[])
        .expect("a line");
    // The clock was set back a little. The dates of a feed never do.
    let second = store
        .append("note", object! {"n" => 2}, 900, &[], &[])
        .expect("a line");
    assert_eq!(
        (second.seq, second.prev, second.at),
        (1, Some(first.id), 1_000)
    );
    let error = store
        .append("note", object! {"n" => 3}, 600, &[], &[])
        .expect_err("a wrong clock");
    assert!(error.message.contains("clock"), "{error}");
    assert_eq!(
        store.feed(&me, 0, 10),
        Ok(vec![first.clone(), second.clone()])
    );
    assert_eq!(store.entry(&first.id), Ok(Some(first)));
    let (last, lines) = store.since(0, 1).expect("lines");
    assert_eq!(lines.len(), 1);
    assert_eq!(store.since(last, 9).expect("lines").1, [second]);
    audit(&store);
}

#[test]
fn a_line_lands_with_its_files_and_secrets_or_not_at_all() {
    let (_folder, store) = home();
    let page = b"a page".to_vec();
    let body = object! {"page" => Ref::of(&page)};
    let error = store
        .append("settle", body.clone(), 5, &[], &[])
        .expect_err("no page");
    assert!(error.message.contains("bytes it names"), "{error}");
    assert_eq!((count(&store, "entries"), count(&store, "feeds")), (0, 0));

    let salt = |value: &[u8]| [("salt", "one", value.to_vec())];
    store
        .append(
            "settle",
            body.clone(),
            5,
            std::slice::from_ref(&page),
            &salt(b"s"),
        )
        .expect("all of it");
    assert_eq!(store.private("salt", "one"), Ok(Some(b"s".to_vec())));
    assert_eq!(
        store.blob(&Ref::of(&page)).expect("a store").as_deref(),
        Some(&page[..])
    );
    store
        .append("settle", body, 5, &[], &[])
        .expect("the page is here already");

    // A second value for the same secret would make the first commitment impossible to open.
    store
        .append(
            "note",
            object! {"n" => 1},
            5,
            &[b"new".to_vec()],
            &salt(b"other"),
        )
        .expect_err("a second value");
    assert_eq!(store.has_blob(&Ref::of(b"new")), Ok(false));
    assert_eq!(
        store
            .head(&store.me().id)
            .expect("a feed")
            .map(|head| head.seq),
        Some(1)
    );
    for wrong in [vec![], vec![0; MAX_BLOB + 1]] {
        store
            .append("note", object! {"n" => 1}, 5, &[wrong], &[])
            .expect_err("a wrong size");
    }
    audit(&store);
}

#[test]
fn secrets_and_settings_stay_what_they_are() {
    let (_folder, store) = home();
    store.keep_private("chain", "b", b"2").expect("kept");
    store.keep_private("chain", "a", b"1").expect("kept");
    store
        .keep_private("chain", "a", b"1")
        .expect("the same again");
    store
        .keep_private("chain", "a", b"3")
        .expect_err("another value");
    let all = vec![
        ("a".to_owned(), b"1".to_vec()),
        ("b".to_owned(), b"2".to_vec()),
    ];
    assert_eq!(store.privates("chain"), Ok(all));
    assert_eq!(
        (
            store.drop_private("chain", "a"),
            store.drop_private("chain", "a")
        ),
        (Ok(true), Ok(false))
    );

    // Settings of the program cannot reach those of the store.
    store.set_setting("unsure", Some("copied")).expect("kept");
    assert_eq!(store.unsure(), Ok(None));
    assert_eq!(store.setting("me"), Ok(None));
    store.set_setting("unsure", None).expect("removed");
    assert_eq!(store.setting("unsure"), Ok(None));
}

#[test]
fn a_restored_or_copied_store_does_not_write_before_it_knows_more() {
    let folder = tempfile::tempdir().expect("a folder");
    let home = folder.path().join("home");
    let store = open_home(&home).expect("a new store");
    let (old, words) = (store.me().id, store.me().words().join(" "));
    store
        .append("note", object! {"n" => 1}, 5, &[], &[])
        .expect("a line");
    drop(store);

    let copy = folder.path().join("copy");
    identity::private_folder(&copy).expect("a folder");
    for name in ["me.json", FILE] {
        fs::copy(home.join(name), copy.join(name)).expect("a copy");
    }
    let store = open_home(&copy).expect("a copied store");
    assert_eq!(store.unsure(), Ok(Some(Unsure::Copied)));
    let error = store
        .append("note", object! {"n" => 2}, 6, &[], &[])
        .expect_err("not yet");
    assert_eq!(error.class, NOT_SURE);
    store.confirm().expect("the owner knows");
    store
        .append("note", object! {"n" => 2}, 6, &[], &[])
        .expect("now it may");

    let store = open_home(&folder.path().join("new")).expect("another computer");
    let second = store.me().id;
    identity::prepare(store.folder(), "abandon abandon").expect_err("not twelve words");
    identity::prepare(store.folder(), &words).expect("the words of the first");
    assert_eq!(
        store.me().id,
        second,
        "nothing changes while the store is open"
    );
    drop(store);
    let store = open_home(&folder.path().join("new")).expect("the first key");
    assert_eq!(
        (store.me().id, store.unsure()),
        (old, Ok(Some(Unsure::Restored)))
    );
    assert_eq!(
        store.known(None),
        Ok(vec![second]),
        "the key that was here stays a friend"
    );
    let names: Vec<_> = fs::read_dir(store.folder())
        .expect("a folder")
        .map(|file| {
            file.expect("a file")
                .file_name()
                .into_string()
                .expect("a name")
        })
        .collect();
    assert!(names.contains(&format!("me-{second}.json")));
    assert!(
        !names.iter().any(|name| name.starts_with("next")),
        "{names:?}"
    );
}

// --- other people's lines ----------------------------------------------------------------------------------------------

#[test]
fn lines_of_others_come_in_checked_and_in_order() {
    let (_folder, store) = home();
    let mut ann = Writer::new(1);
    let raws = ann.notes(300, 7);
    let taken = take(&store, &raws[..100]);
    assert_eq!((taken.added.len(), taken.copies), (100, 0));
    let taken = take(&store, &raws[50..120]);
    assert_eq!((taken.added.len(), taken.copies), (20, 50));

    // Out of order: the later ones wait in memory.
    let taken = take(&store, &raws[200..]);
    assert_eq!((taken.added.len(), taken.waiting), (0, 100));
    assert_eq!(count(&store, "entries"), 120);
    let taken = take(&store, &raws[120..200]);
    assert_eq!(taken.added.len(), 180);
    let seqs = taken.added.iter().map(|line| line.seq);
    assert!(seqs.eq(120..300), "in the order of their numbers");
    assert_eq!(store.raws(&ann.key(), 0, usize::MAX), Ok(raws));
    audit(&store);
}

#[test]
fn nothing_damaged_gets_in() {
    let (_folder, store) = home();
    let (mut ann, mut bob) = (Writer::new(1), Writer::new(2));
    let good = ann.say(
        "note",
        object! {"text" => "one, two \",\"feed\":\" three é"},
        7,
    );
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1;
        let taken = take(&store, &[bad]);
        assert_eq!((taken.added.len(), taken.refused), (0, 1), "byte {i}");
    }
    // Her line under his name.
    let text = String::from_utf8(good.clone()).expect("a line is text");
    let stolen = text.replace(&ann.key().to_string(), &bob.key().to_string());
    let huge = vec![b'x'; entry::MAX_BYTES + 1];
    let cut = good[..good.len() - 1].to_vec();
    let taken = take(
        &store,
        &[
            stolen.into_bytes(),
            huge,
            cut,
            vec![],
            b"\n".to_vec(),
            vec![0xff; 400],
        ],
    );
    assert_eq!((taken.added.len(), taken.refused), (0, 6));
    assert_eq!(count(&store, "feeds"), 0);
    assert_eq!(
        take(&store, &[good, bob.say("note", object! {}, 7)])
            .added
            .len(),
        2
    );
}

#[test]
fn time_never_runs_backwards_in_a_feed() {
    let (_folder, store) = home();
    let mut ann = Writer::new(1);
    let mut raws = ann.notes(2, 50);
    raws.push(ann.say("note", object! {}, 49));
    let taken = take(&store, &raws);
    assert_eq!(
        (taken.added.len(), taken.backdated, taken.refused),
        (2, 1, 0)
    );
    assert!(store
        .head(&ann.key())
        .expect("a feed")
        .is_some_and(|head| head.split.is_none()));
}

#[test]
fn a_line_that_waited_is_not_the_fault_of_whoever_comes_next() {
    let (_folder, store) = home();
    let mut ann = Writer::new(1);
    let first = ann.say("note", object! {}, 50);
    let late = ann.say("note", object! {}, 49);
    assert_eq!(take(&store, &[late]).waiting, 1);
    let taken = take(&store, &[first]);
    assert_eq!(
        (taken.added.len(), taken.backdated, taken.refused),
        (1, 1, 0)
    );
}

#[test]
fn the_name_at_the_end_of_a_line_is_read_without_parsing_it() {
    let mut ann = Writer::new(1);
    let _ = ann.notes(9, 7);
    for body in [
        object! {},
        object! {"feed" => "f".repeat(64), "seq" => 5, "sig" => "x"},
        object! {"text" => "é".repeat(400)},
        object! {"text" => format!(",\"feed\":\"{}\",\"seq\":3,", "0".repeat(64))},
    ] {
        let raw = ann.say("longestkindofall", body, 7);
        let seq = ann.last.as_ref().expect("a line").seq;
        assert_eq!(whose(&raw), Some((ann.key(), seq)));
    }
    // No line has a longer end than this one.
    let draft = Draft {
        keys: ann.me.keys,
        seq: MAX_INT,
        prev: Some(Ref([0; 32])),
        at: 7,
        kind: "longestkindofall",
        body: object! {"text" => "x".repeat(400)},
    };
    let last = entry::write(draft, |_| [0; 64]).expect("a line");
    assert_eq!(whose(&last.raw), Some((ann.key(), MAX_INT)));
    for wrong in [
        &b""[..],
        b",\"feed\":\"",
        b",\"feed\":\"\xc3\xa9\",\"seq\":1,",
    ] {
        assert_eq!(whose(wrong), None);
    }
}

// --- keys that tell two stories ------------------------------------------------------------------------------------------

/// A shared past of `common` lines and two different futures.
fn fork(common: usize, first: usize, second: usize) -> (Key, Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut one = Writer::new(1);
    let past = one.notes(common, 7);
    let mut other = one.twin();
    let mut a = past.clone();
    a.extend((0..first).map(|i| one.say("left", object! {"n" => i}, 8)));
    let mut b = past;
    b.extend((0..second).map(|i| other.say("right", object! {"n" => i}, 8)));
    (one.key(), a, b)
}

fn mark(store: &Store, key: Key) -> Row {
    store.rows_of(&[key]).expect("a store")[0]
}

#[test]
fn both_stories_are_kept_and_prove_it() {
    let (_folder, store) = home();
    let (key, a, b) = fork(5, 4, 3);
    take(&store, &a);
    let taken = take(&store, &b);
    assert_eq!((taken.added.len(), taken.copies), (3, 5));
    assert_eq!(taken.split, BTreeSet::from([key]));
    let head = store.head(&key).expect("a store").expect("a feed");
    assert_eq!(
        (head.seq, head.split),
        (8, Some(5)),
        "the first chain stays the first"
    );
    let [x, y] = store.proof(&key).expect("a store").expect("a proof");
    assert!(told_two_stories(&x, &y));
    assert_eq!(store.forked(), Ok(vec![key]));
    assert_eq!(store.feed(&key, 0, 99).expect("a store").len(), 12);
    assert!(take(&store, &a).split.is_empty(), "nobody is caught twice");
    audit(&store);
}

#[test]
fn whoever_has_all_lines_of_a_split_feed_gives_them_the_same_name() {
    let (key, a, b) = fork(5, 4, 3);
    let mut marks = Vec::new();
    let mut everything = a.clone();
    everything.extend(b.clone());
    let mut backwards = everything.clone();
    backwards.reverse();
    let orders = [
        vec![a.clone(), b.clone()],
        vec![b.clone(), a.clone()],
        vec![everything],
        vec![backwards],
    ];
    for order in &orders {
        let (_folder, store) = home();
        for batch in order {
            take(&store, batch);
        }
        audit(&store);
        marks.push((mark(&store, key).mark, mark(&store, key).split));
    }
    assert!(marks.iter().all(|other| *other == marks[0]), "{marks:?}");
    let (_folder, store) = home();
    take(&store, &a);
    take(&store, &b[..6]);
    assert_ne!(
        mark(&store, key).mark,
        marks[0].0,
        "one line less has another name"
    );
}

#[test]
fn a_story_that_parts_far_back_is_followed_to_its_root() {
    let (_folder, store) = home();
    let (key, a, b) = fork(5, 10, 10);
    take(&store, &a);
    // Only the last line of the other story, which follows a line that is not here.
    let taken = take(&store, &b[14..]);
    assert_eq!((taken.added.len(), mark(&store, key).split), (1, Some(13)));
    take(&store, &b[8..14]);
    assert_eq!(mark(&store, key).split, Some(7));
    take(&store, &b[4..8]);
    assert_eq!(mark(&store, key).split, Some(5));
    take(&store, &b);
    assert_eq!(mark(&store, key).split, Some(5));
    audit(&store);
}

#[test]
fn a_split_feed_cannot_fill_the_disk() {
    let limits = Limits {
        apart: 5_000,
        ..Limits::default()
    };
    let (_folder, store) = home_with(limits);
    let (key, a, b) = fork(2, 1, 40);
    take(&store, &a);
    let taken = take(&store, &b);
    assert!(taken.added.len() < 10 && taken.full.contains(&key));
    let taken = take(&store, &b);
    assert_eq!(taken.added.len(), 0);
    audit(&store);
}

#[test]
fn a_feed_that_is_full_can_still_be_caught() {
    let (_folder, store) = home_with(small());
    let mut ann = Writer::new(1);
    let mut twin = ann.twin();
    let taken = take(&store, &ann.notes(200, 7));
    assert!(taken.full.contains(&ann.key()));
    let taken = take(&store, &[twin.say("other", object! {}, 7)]);
    assert_eq!(taken.split, BTreeSet::from([ann.key()]));
    assert!(store.proof(&ann.key()).expect("a store").is_some());
    let taken = take(&store, &[twin.say("other", object! {}, 7)]);
    assert_eq!(
        (taken.added.len(), taken.full.len()),
        (0, 1),
        "the proof, and nothing beyond it"
    );
    audit(&store);
}

#[test]
fn a_line_of_ours_that_we_did_not_write_stops_us_from_writing() {
    let (_folder, store) = home();
    store
        .append("note", object! {"n" => 0}, 5, &[], &[])
        .expect("a line");
    let first = store.feed(&store.me().id, 0, 1).expect("a feed").remove(0);
    let mut copy = Writer {
        me: store.me().clone(),
        last: Some((*first).clone()),
    };
    let theirs = copy.say("note", object! {"n" => 1}, 6);
    take(&store, std::slice::from_ref(&theirs));
    assert_eq!(store.unsure(), Ok(Some(Unsure::Behind)));
    store
        .append("note", object! {"n" => 2}, 6, &[], &[])
        .expect_err("somebody else writes too");
    store.confirm().expect("the owner knows");
    let next = store
        .append("note", object! {"n" => 2}, 6, &[], &[])
        .expect("a line");
    assert_eq!(next.seq, 2);

    take(&store, &[copy.say("note", object! {"n" => 3}, 7)]);
    store.confirm().expect("the owner thinks so");
    let error = store
        .append("note", object! {"n" => 4}, 8, &[], &[])
        .expect_err("two stories");
    assert!(error.message.contains("two different stories"), "{error}");
}

// --- space on the disk ----------------------------------------------------------------------------------------------------

/// Lanes of 100, 50 and 50 kB, with 25 kB for a friend and 12 kB for a stranger.
fn small() -> Limits {
    Limits {
        disk: 200_000,
        newcomers: 4,
        players: 4,
        one_newcomer: 4,
        one_known: 4,
        ..Limits::default()
    }
}

#[test]
fn a_crowd_of_new_keys_pushes_out_nobody_we_know() {
    let (_folder, store) = home_with(small());
    let (mut friend, mut player) = (Writer::new(1), Writer::new(2));
    store.know(&[friend.key()], "contact", 1).expect("known");
    store.know(&[player.key()], "player", 1).expect("known");
    let page = vec![7; 3_000];
    let mut raws = friend.notes(10, 7);
    raws.push(friend.say("settle", object! {"page" => Ref::of(&page)}, 7));
    raws.extend(player.notes(10, 7));
    take(&store, &raws);
    assert_eq!(store.put_blob(&Ref::of(&page), &page, 1), Ok(true));
    let kept = store.sizes().expect("sizes");
    for i in 0..500 {
        let mut crowd = Writer::new(1_000 + i);
        let raws: Vec<_> = crowd.notes(2, 7);
        let raws = raws.iter().map(Vec::as_slice);
        store.take(raws, 200 + u64::from(i)).expect("a store");
    }
    let sizes = store.sizes().expect("sizes");
    assert_eq!((sizes.friends, sizes.players), (kept.friends, kept.players));
    assert!(
        sizes.newcomers > 45_000 && sizes.newcomers <= 50_000,
        "{sizes:?}"
    );
    assert_eq!(store.has_blob(&Ref::of(&page)), Ok(true));

    // The longest silent left first, and they are remembered.
    let (first, last) = (Writer::new(1_000).key(), Writer::new(1_499).key());
    assert_eq!(store.gone(&[first, last]), Ok(vec![Some(1), None]));
    assert_eq!(store.head(&first), Ok(None));
    assert!(store.head(&last).expect("a store").is_some());
    audit(&store);
}

#[test]
fn nobody_takes_more_than_their_share() {
    let (_folder, store) = home_with(small());
    let (mut friend, mut stranger) = (Writer::new(1), Writer::new(2));
    store.know(&[friend.key()], "contact", 1).expect("known");
    let few = take(&store, &stranger.notes(200, 7));
    let many = take(&store, &friend.notes(200, 7));
    assert!(few.full.contains(&stranger.key()) && many.full.contains(&friend.key()));
    assert!(few.added.len() * 3 / 2 < many.added.len());
    // Big files count too.
    let mut host = Writer::new(3);
    let page = vec![1; 13_000];
    take(
        &store,
        &[host.say("settle", object! {"page" => Ref::of(&page)}, 7)],
    );
    assert_eq!(
        store.put_blob(&Ref::of(&page), &page, 1),
        Ok(false),
        "too much for a stranger"
    );
    store.know(&[host.key()], "host", 1).expect("known");
    assert_eq!(
        store.put_blob(&Ref::of(&page), &page, 1),
        Ok(true),
        "but not for a host"
    );
    // Whoever is forgotten counts as a stranger again, and has too much.
    store
        .forget(&[host.key(), friend.key()], "contact", 1)
        .expect("forgotten");
    assert_eq!(
        store
            .head(&host.key())
            .expect("a store")
            .map(|head| head.lane),
        Some(Lane::Friend)
    );
    store
        .know(&[friend.key()], "enemy", 1)
        .expect_err("no such reason");
    audit(&store);
}

#[test]
fn files_go_when_nobody_needs_them_any_more() {
    let (_folder, store) = home_with(small());
    let (mut ann, mut bob) = (Writer::new(1), Writer::new(2));
    let (page, name) = (vec![5; 2_000], Ref::of(&[5; 2_000]));
    assert_eq!(
        store.put_blob(&name, &page, 1),
        Ok(false),
        "nobody asked for it"
    );
    take(
        &store,
        &[
            ann.say("settle", object! {"page" => name}, 7),
            bob.say("settle", object! {"page" => name}, 7),
        ],
    );
    assert_eq!(store.missing_of(&[ann.key()], 9), Ok(vec![name]));
    assert_eq!(
        store.missing(9),
        Ok(vec![]),
        "files of strangers are not fetched"
    );
    store.know(&[bob.key()], "contact", 1).expect("known");
    assert_eq!(store.missing(9), Ok(vec![name]));
    store
        .put_blob(&name, b"other bytes", 1)
        .expect_err("not that file");
    assert_eq!(store.put_blob(&name, &page, 1), Ok(true));
    let bytes = |who: &Writer| {
        store
            .head(&who.key())
            .expect("a store")
            .expect("a feed")
            .bytes
    };
    assert!(
        bytes(&bob) > 2_000 && bytes(&ann) < 1_000,
        "the friend pays for it"
    );

    // Wanted for ourselves, then no longer: it goes back to those who name it.
    store.want(&[(name, 5_000)]).expect("wanted");
    assert!(bytes(&bob) < 1_000);
    store.release(&[name]).expect("released");
    assert!(bytes(&bob) > 2_000);
    audit(&store);

    let alone = store.hold(b"a piece", 1).expect("held");
    store.release(&[alone]).expect("released");
    assert_eq!(store.has_blob(&alone), Ok(false));
    let big = Ref::of(&[9; 100]);
    store.want(&[(big, 99)]).expect("wanted");
    assert_eq!(
        store.put_blob(&big, &[9; 100], 1),
        Ok(false),
        "larger than announced"
    );
    store.want(&[(big, 100)]).expect("wanted");
    assert_eq!(store.put_blob(&big, &[9; 100], 1), Ok(true));
    audit(&store);
}

#[test]
fn lines_that_wait_take_a_fixed_amount_of_memory() {
    let limits = Limits {
        waiting: 20_000,
        ..Limits::default()
    };
    let (_folder, store) = home_with(limits);
    let mut ann = Writer::new(1);
    let raws = ann.notes(200, 7);
    let taken = take(&store, &raws[1..]);
    assert_eq!(taken.waiting, 199);
    {
        let waiting = held(&store.waiting);
        assert!(waiting.is_within(20_000));
    }
    // The last ones are still there, so only what was dropped has to come again.
    let again = take(&store, &raws[..195]);
    assert_eq!(again.added.len(), 200);
}

// --- looking things up --------------------------------------------------------------------------------------------------

#[test]
fn a_part_of_a_feed_never_ends_inside_a_number() {
    let (_folder, store) = home();
    let (key, a, b) = fork(2, 3, 3);
    take(&store, &a);
    take(&store, &b);
    let all = store.raws(&key, 0, usize::MAX).expect("lines");
    assert_eq!(all.len(), 8);
    let size = all.iter().map(Vec::len).max().expect("a line");
    for most in (0..9 * size).step_by(41) {
        let (mut from, mut found, mut steps) = (Some(0), Vec::new(), 0);
        while let Some(at) = from {
            let part = store.part(&key, at, most).expect("lines");
            if part.lines.is_empty() && part.more.is_some() {
                break;
            }
            assert!(part.lines.concat().len() <= most);
            found.extend(part.lines);
            from = part.more;
            steps += 1;
        }
        if most >= 2 * size {
            assert!(found == all, "parts of {most} bytes");
        }
        assert!(steps <= 8);
    }
}

#[test]
fn a_game_is_read_with_what_decides_it_and_nothing_else() {
    let (_folder, store) = home();
    let game = store
        .append("game", object! {"title" => "t"}, 5, &[], &[])
        .expect("a game");
    let mut people: Vec<Writer> = (1..=6).map(Writer::new).collect();
    let keys: Vec<Key> = people.iter().map(Writer::key).collect();
    let [player, inviter, root, outsider, honored, other] = [0, 1, 2, 3, 4, 5];
    let vouch = |who: Key| object! {"key" => who};
    let mut raws = vec![
        people[player].say(
            "ask",
            object! {"game" => game.id, "round" => 0, "units" => 1},
            6,
        ),
        people[player].say("vouch", vouch(keys[inviter]), 6),
        people[inviter].say("vouch", vouch(keys[player]), 6),
        people[inviter].say("vouch", vouch(keys[root]), 6),
        people[root].say("vouch", vouch(keys[inviter]), 6),
        people[honored].say(
            "settle",
            object! {"game" => Ref::of(b"another"), "round" => 0},
            6,
        ),
    ];
    let wanted = raws.len() + 1;
    raws.push(people[outsider].say("vouch", vouch(keys[player]), 6));
    raws.push(people[other].say(
        "settle",
        object! {"game" => Ref::of(b"another"), "round" => 0},
        6,
    ));
    raws.push(people[player].say(
        "ask",
        object! {"game" => Ref::of(b"another"), "round" => 0, "units" => 1},
        6,
    ));
    take(&store, &raws);
    let terms = terms_of(&game, keys[honored]);
    let lines = store.of_game(&terms).expect("lines");
    assert_eq!(lines.len(), wanted);
    assert!(lines
        .iter()
        .all(|line| ![keys[outsider], keys[other]].contains(&line.feed)));
    assert_eq!(store.vouched_for(&keys[player]).expect("lines").len(), 2);
}

#[test]
fn a_crowd_that_vouches_for_itself_does_not_slow_a_game_down() {
    let (_folder, store) = home();
    let game = store
        .append("game", object! {"title" => "t"}, 5, &[], &[])
        .expect("a game");
    let mut crowd: Vec<Writer> = (1..=300).map(Writer::new).collect();
    let keys: Vec<Key> = crowd.iter().map(Writer::key).collect();
    let mut raws = vec![crowd[0].say(
        "ask",
        object! {"game" => game.id, "round" => 0, "units" => 1},
        6,
    )];
    for (i, one) in crowd.iter_mut().enumerate() {
        for step in 1..=10 {
            let (next, last) = ((i + step) % 300, (i + 300 - step) % 300);
            raws.push(one.say("vouch", object! {"key" => keys[next]}, 6));
            raws.push(one.say("vouch", object! {"key" => keys[last]}, 6));
            raws.push(one.say("vouch", object! {"key" => keys[0]}, 6));
        }
    }
    take(&store, &raws);
    let lines = store
        .of_game(&terms_of(&game, keys[0]))
        .expect("lines")
        .len();
    assert!((100..2_100).contains(&lines), "{lines} of {}", raws.len());
}

fn terms_of(game: &Entry, honored: Key) -> popperpad_commons::terms::Terms {
    use popperpad_commons::terms::{Clock, Play, Reward, Terms};
    Terms {
        id: game.id,
        host: game.feed,
        title: String::new(),
        about: String::new(),
        play: Play::Sweep,
        family: String::new(),
        params: Json::Null,
        size: 1,
        count: 1,
        unit: String::new(),
        reward: Reward::Dealt { rate: 1, budget: 1 },
        clock: Clock {
            opens: 0,
            ask: 1,
            work: 1,
            open: 1,
            rounds: 1,
        },
        witnesses: Vec::new(),
        lobby: 1,
        bar: 1,
        honors: vec![honored],
    }
}

#[test]
fn a_list_of_people_is_read_from_the_disk_once() {
    let (_folder, store) = home();
    let raws: Vec<Vec<u8>> = (0..50)
        .map(|i| Writer::new(i).say("note", object! {}, 7))
        .collect();
    take(&store, &raws);
    let rows = store.rows(false).expect("rows");
    assert_eq!(rows.len(), 50);
    assert!(rows.windows(2).all(|pair| pair[0].feed < pair[1].feed));
    assert!(
        Arc::ptr_eq(&rows, &store.rows(false).expect("rows")),
        "nothing changed"
    );
    store
        .take([Writer::new(77).say("note", object! {}, 7).as_slice()], 500)
        .expect("a store");
    let heads = store.heads().expect("heads");
    assert_eq!((heads.len(), heads[0].feed), (51, Writer::new(77).key()));
    assert_eq!(store.rows(false).expect("rows").len(), 51);
}

#[test]
fn addresses_are_remembered_by_how_much_they_are_trusted() {
    let (_folder, store) = home_with(Limits {
        addresses: 3,
        ..Limits::default()
    });
    store
        .add_peer("http://10.0.0.1", "heard", 1)
        .expect("a peer");
    store
        .add_peer("http://10.0.0.1:17677/", "hand", 2)
        .expect("the same peer");
    store
        .add_peer("http://10.0.0.1", "heard", 3)
        .expect("the same peer");
    let peers = store.peers().expect("peers");
    assert_eq!(
        (peers.len(), peers[0].how.as_str(), peers[0].chosen()),
        (1, "hand", true)
    );
    for i in 0..9 {
        store
            .add_peer(&format!("http://relay{i}.example.org"), "heard", i)
            .expect("a peer");
    }
    assert_eq!(store.peers().expect("peers").len(), 4, "hearsay is limited");
    store
        .add_peer("http://a/b", "hand", 1)
        .expect_err("not an address");
    store
        .add_peer("http://a", "guess", 1)
        .expect_err("not a way to know it");
    store.drop_peer("http://10.0.0.1").expect("removed");
    assert_eq!(store.peers().expect("peers").len(), 3);
}

#[test]
fn many_threads_read_and_write_at_once() {
    let (_folder, store) = home();
    let batches: BTreeMap<u32, Vec<Vec<u8>>> =
        (1..=4).map(|i| (i, Writer::new(i).notes(60, 7))).collect();
    std::thread::scope(|scope| {
        for raws in batches.values() {
            scope.spawn(|| {
                for part in raws.chunks(10) {
                    take(&store, part);
                }
            });
        }
        scope.spawn(|| {
            for i in 0..40 {
                store
                    .append("note", object! {"n" => i}, 5, &[], &[])
                    .expect("a line");
            }
        });
        for _ in 0..3 {
            scope.spawn(|| {
                for _ in 0..40 {
                    let heads = store.heads().expect("heads");
                    for head in heads {
                        let lines = store.feed(&head.feed, 0, 1_000).expect("lines");
                        assert!(lines.len() as u64 > head.seq, "what is announced is there");
                    }
                }
            });
        }
    });
    assert_eq!(count(&store, "entries"), 4 * 60 + 40);
    audit(&store);
}

#[test]
#[ignore = "a measurement"]
fn signatures_on_several_threads() {
    let raws = Writer::new(1).notes(8_000, 7);
    let raws: Vec<&[u8]> = raws.iter().map(Vec::as_slice).collect();
    for threads in [1, 2, 3, 4, 8] {
        let begin = std::time::Instant::now();
        assert!(take::check_on(&raws, threads).iter().all(Option::is_some));
        let each = begin.elapsed().as_secs_f64() * 1e6 / 8_000.0;
        println!("{threads} threads: {each:.1} us for a line");
    }
}

// --- the second signature ------------------------------------------------------------------------------------------------

#[test]
fn everything_we_said_is_signed_twice_in_one_line() {
    let (_folder, store) = home();
    assert_eq!(store.bind(5), Ok(None), "nothing said yet");
    for n in 0..3 {
        store
            .append("note", object! {"n" => n}, 5, &[], &[])
            .expect("a line");
    }
    let line = store.bind(6).expect("a store").expect("a line");
    assert_eq!((line.seq, line.at, bind::read(&line)), (3, 6, Ok(2)));
    assert_eq!(store.bind(7), Ok(None), "nothing new");
    let next = store
        .append("note", object! {"n" => 3}, 8, &[], &[])
        .expect("a line");
    assert_eq!(next.prev, Some(line.id));
    let line = store.bind(9).expect("a store").expect("a line");
    assert_eq!(bind::read(&line), Ok(4));

    // Others take it in like any line, and can check it.
    let (_other, other) = home();
    let raws = store.raws(&store.me().id, 0, usize::MAX).expect("a feed");
    assert_eq!(take(&other, &raws).added.len(), 6);
    let there = other.feed(&store.me().id, 0, 9).expect("a feed");
    let cover = Cover::of(there.iter().map(|line| &**line), |line| {
        bind::read(line).is_ok()
    });
    assert_eq!((cover.last(), cover.split()), (Some(4), None));
    audit(&store);
    audit(&other);
}

/// A second signature vouches for every line before it, so there must be none that this computer did not write.
#[test]
fn nothing_is_signed_twice_while_somebody_else_may_have_written_it() {
    let (_folder, store) = home();
    let first = store
        .append("note", object! {"n" => 0}, 5, &[], &[])
        .expect("a line");
    let mut thief = Writer {
        me: store.me().clone(),
        last: Some((*first).clone()),
    };
    take(&store, &[thief.say("note", object! {"n" => 1}, 6)]);
    assert_eq!(store.bind(7).expect_err("not ours").class, NOT_SURE);
    assert_eq!(count(&store, "entries"), 2);
}

/// The signature takes most of a second. A line that lands in this time is not covered by it, and nothing contradicts.
#[test]
fn a_line_that_comes_in_between_is_covered_the_next_time() {
    let (_folder, store) = home();
    store
        .append("note", object! {"n" => 0}, 5, &[], &[])
        .expect("a line");
    let bound = std::thread::scope(|scope| {
        let signing = scope.spawn(|| store.bind(6));
        let mut n = 0;
        while !signing.is_finished() {
            n += 1;
            store
                .append("note", object! {"n" => n}, 6, &[], &[])
                .expect("the store stays open");
        }
        signing.join().expect("no panic")
    });
    assert_eq!(bound, Ok(None));
    let line = store.bind(7).expect("a store").expect("a line");
    assert_eq!(bind::read(&line), Ok(line.seq - 1));
    audit(&store);
}

/// What somebody wrote about swaps is found without reading everything else they wrote, and none of the kinds is forgotten.
#[test]
fn lines_about_swaps_have_an_index() {
    let kinds: Vec<&str> = super::schema::SWAPS
        .split('\'')
        .skip(1)
        .step_by(2)
        .collect();
    assert_eq!(kinds, popperpad_commons::credit::KINDS);
    let (_folder, store) = home();
    store
        .append("note", object! {"text" => "x".repeat(9_000)}, 5, &[], &[])
        .expect("a line");
    let me = store.me().id;
    assert_eq!(store.size_of_swaps(&me), Ok(0));
    let body = object! {"to" => Key([1; 32]), "limit" => 1_u64, "share" => 1_u64};
    let line = store.append("trust", body, 6, &[], &[]).expect("a line");
    assert_eq!(store.size_of_swaps(&me), Ok(line.raw.len() as u64));
    assert_eq!(store.swaps_of(&me), Ok(vec![line]));
    let sql = format!(
        "EXPLAIN QUERY PLAN SELECT raw FROM entries WHERE feed = 1 AND {} ORDER BY seq, id",
        super::schema::SWAPS
    );
    let plan = store.read(|db| Ok(db.query_row(&sql, [], |row| row.get::<_, String>(3))?));
    assert!(plan.expect("a plan").contains("entries_swap"));
}
