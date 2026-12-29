//! What somebody can do to others with lines alone: fill the space of their own feed, or, once the first signature can
//! be broken, of anybody's. An independent reviewer found most of these ways, and each of them worked at that time.

mod common;

use common::*;
use popperpad_commons::entry::{self, Draft};
use popperpad_commons::name::Ref;
use popperpad_commons::{bind, object, Entry, Json};
use popperpad_net::store::{Lane, Limits as Space};
use popperpad_net::{Me, Store};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// A line with a valid first signature, whoever `me` is.
fn craft(me: &Me, seq: u64, prev: Option<Ref>, at: u64, kind: &str, body: Json) -> Entry {
    let draft = Draft {
        keys: me.keys,
        seq,
        prev,
        at,
        kind,
        body,
    };
    entry::write(draft, |message| me.sign(message)).expect("a line")
}

fn after(me: &Me, last: &Entry, kind: &str, body: Json) -> Entry {
    craft(me, last.seq + 1, Some(last.id), NOW, kind, body)
}

/// What only the real person can write.
fn sealed(me: &Me, last: &Entry) -> Entry {
    let body = bind::body(last.feed, last.seq, last.id, |message| me.bind(message));
    after(me, last, bind::KIND, body)
}

fn raws(lines: &[Entry]) -> Vec<Vec<u8>> {
    lines.iter().map(|line| line.raw.clone()).collect()
}

fn text(n: usize, size: usize) -> Json {
    object! {"text" => format!("{n:05}{}", "x".repeat(size))}
}

fn person() -> Me {
    Me::for_tests([1; 16])
}

/// A diary of so many ordinary lines, with a second signature after every `each` of them and at the end.
fn diary(me: &Me, lines: usize, each: usize, size: usize) -> Vec<Entry> {
    let mut all = vec![craft(me, 0, None, NOW - 9, "note", text(0, size))];
    for n in 1..lines {
        let last = all.last().expect("a line").clone();
        all.push(after(me, &last, "note", text(n, size)));
        if n % each == 0 {
            let last = all.last().expect("a line").clone();
            all.push(sealed(me, &last));
        }
    }
    let last = all.last().expect("a line").clone();
    if last.kind != bind::KIND {
        all.push(sealed(me, &last));
    }
    all
}

/// Lines that contradict the first one of `me`: enough to use up all the room there is for them.
fn flood(me: &Me) -> Vec<Entry> {
    let size = |n: usize| [15_000, 7_000, 900, 50, 0][n / 30];
    let line = |n| craft(me, 0, None, NOW - 9, "note", text(n, size(n)));
    (0..150).map(line).collect()
}

fn here(computer: &Computer, lines: &[Entry]) -> usize {
    let has = |line: &&Entry| computer.store.entry(&line.id).expect("a store").is_some();
    lines.iter().filter(has).count()
}

/// Everything but the last line, which has the last signature and is not covered by any.
fn covered(lines: &[Entry]) -> &[Entry] {
    &lines[..lines.len() - 1]
}

#[test]
fn lines_that_are_sought_have_a_limit_and_end_no_exchange() {
    let (reader, other) = (Computer::new(), Computer::new());
    let eve = Me::for_tests([5; 16]);
    let long = |n| craft(&eve, 0, None, NOW, "note", text(n, 15_000));
    let lines: Vec<Entry> = (0..90).map(long).collect();
    let small = craft(&eve, 0, None, NOW, "note", text(0, 10));
    for (n, part) in lines.chunks(10).enumerate() {
        give(&other.store, &raws(part));
        give(&reader.store, &raws(part));
        assert!(
            reader
                .store
                .head(&eve.id)
                .expect("a store")
                .expect("a feed")
                .bytes
                < 300_000,
            "{n}"
        );
    }
    // Whatever a page names, the reader keeps it only in memory, and only up to a limit for each game.
    let more: Vec<Entry> = (90..300).map(long).collect();
    let all = || lines.iter().chain(&more);
    let names: BTreeSet<Ref> = all().map(|line| line.id).collect();
    let game = Ref([9; 32]);
    reader.store.seek([(game, names.clone())].into());
    let relay = other.relay();
    reader.knows(relay.address());
    let began = Instant::now();
    for turn in 0..3 {
        assert_eq!(reader.meet_at(NOW + turn).answered, 1);
    }
    let path = reader.folder.path().join("out.lines");
    popperpad_net::file::export_file(&reader.store, &path).expect("an export");
    assert!(began.elapsed() < Duration::from_secs(20));
    let kept = |store: &Store| -> usize {
        let lines = store.spares();
        lines.values().map(|line| line.raw.len()).sum()
    };
    for line in all() {
        reader.store.spare(line.clone());
    }
    let full = kept(&reader.store);
    assert!((4 << 20) - 20_000 < full && full <= 4 << 20, "{full}");
    // Another game still has room.
    let other = (Ref([8; 32]), BTreeSet::from([small.id]));
    reader.store.seek([(game, names), other].into());
    assert_eq!(kept(&reader.store), full);
    assert!(reader.store.spare(small.clone()));
    assert!(!reader.store.spare(small.clone()), "once is enough");
    reader.store.seek(BTreeMap::new());
    assert!(reader.store.spares().is_empty(), "nobody needs it any more");
}

/// A page names a line of somebody who had to leave because strangers filled their space, and a line of somebody whose
/// space here is full. Both come by their names.
#[test]
fn a_line_that_a_page_names_comes_whoever_wrote_it() {
    let space = Space {
        disk: 16 << 20,
        ..Space::default()
    };
    let (reader, other) = (Computer::with(space), Computer::new());
    let (mut ben, mut eve) = (Writer::new(7), Writer::new(9));
    let mut wanted = BTreeSet::new();
    let line = ben.say("ask", object! {"n" => 1});
    wanted.insert(ben.last.as_ref().expect("a line").id);
    give(&other.store, std::slice::from_ref(&line));
    give(&reader.store, &[line]);
    for n in 0..80 {
        let mut stranger = Writer::new(1_000 + n);
        let lines: Vec<_> = (0..4)
            .map(|k| stranger.say("note", text(k, 7_000)))
            .collect();
        give(&reader.store, &lines);
    }
    assert!(reader.store.head(&ben.me.id).expect("a store").is_none());
    let limit = reader.store.limits().feed(Lane::Newcomer);
    let file = vec![7; usize::try_from(limit).expect("a size") - 1_500];
    let first = eve.say("note", object! {"blobs" => vec![Ref::of(&file)]});
    for computer in [&reader, &other] {
        give(&computer.store, std::slice::from_ref(&first));
    }
    assert!(reader
        .store
        .put_blob(&Ref::of(&file), &file, NOW)
        .expect("a store"));
    let line = eve.say("ask", object! {"n" => 1});
    wanted.insert(eve.last.as_ref().expect("a line").id);
    give(&other.store, std::slice::from_ref(&line));
    assert_eq!(
        reader
            .store
            .take([&line[..]], NOW)
            .expect("a store")
            .added
            .len(),
        0
    );
    reader.store.seek([(Ref([9; 32]), wanted.clone())].into());
    let relay = other.relay();
    reader.knows(relay.address());
    let report = reader.meet();
    assert_eq!((report.lies, report.answered), (vec![], 1));
    for name in &wanted {
        assert!(reader.store.line(name).expect("a store").is_some());
    }
}

/// A forger was here first and has filled all the room. Whoever asks for the second signature gets the whole real diary
/// all the same, however long it is and whatever lies beside it, and none of the forged lines.
#[test]
fn a_covered_diary_takes_the_place_of_a_forged_one() {
    let ana = person();
    for (lines, each, size, junk) in [
        (10, 100, 10, 0_u64),
        (10, 100, 10, 60),
        (2_600, 100, 300, 4),
    ] {
        let (reader, other) = (Computer::new(), Computer::new());
        reader.store.be_strict(true).expect("a store");
        let real = diary(&ana, lines, each, size);
        for part in real.chunks(500) {
            give(&other.store, &raws(part));
        }
        // The meeting place asks for nothing, so it passes on whatever it has room for.
        give(&other.store, &raws(&flood(&ana)[60..]));
        let fake = |n| {
            craft(
                &ana,
                9_000 + n,
                Some(Ref([7; 32])),
                NOW,
                "bind",
                object! {"sig" => "x"},
            )
        };
        give(
            &other.store,
            &raws(&(0..junk).map(fake).collect::<Vec<_>>()),
        );
        give(&reader.store, &raws(&flood(&ana)));
        let relay = other.relay();
        reader.knows(relay.address());
        let began = Instant::now();
        for turn in 0..3 {
            reader.meet_at(NOW + turn);
        }
        assert_eq!(
            here(&reader, covered(&real)),
            real.len() - 1,
            "{lines} {junk}"
        );
        assert_eq!(here(&reader, &flood(&ana)), 0, "{lines} {junk}");
        assert_eq!(
            reader
                .store
                .head(&ana.id)
                .expect("a store")
                .expect("a feed")
                .split,
            None
        );
        assert!(began.elapsed() < Duration::from_secs(30));
    }
}

/// The line with a second signature is not covered itself, so a forger can write it again with other dates. Neither
/// fills the room of the real person, and the next real lines find their place.
#[test]
fn copies_of_a_second_signature_take_no_room() {
    let (reader, ana) = (Computer::new(), person());
    reader.store.be_strict(true).expect("a store");
    let first = craft(&ana, 0, None, NOW - 9, "note", text(0, 10));
    let real = sealed(&ana, &first);
    let copy = |n| craft(&ana, 1, Some(first.id), NOW + n, "bind", real.body.clone());
    // One of the copies is here before the real one.
    give(&reader.store, &raws(&[first.clone(), copy(1)]));
    let before = reader
        .store
        .head(&ana.id)
        .expect("a store")
        .expect("a feed")
        .bytes;
    give(&reader.store, &raws(std::slice::from_ref(&real)));
    for n in 0..30 {
        give(
            &reader.store,
            &raws(&(2..6).map(|k| copy(4 * n + k)).collect::<Vec<_>>()),
        );
    }
    let after_all = reader
        .store
        .head(&ana.id)
        .expect("a store")
        .expect("a feed")
        .bytes;
    assert_eq!(after_all, before);
    let more = after(&ana, &real, "note", text(2, 10));
    let lines = [first, real, more.clone(), sealed(&ana, &more)];
    give(&reader.store, &raws(&lines));
    assert_eq!(here(&reader, covered(&lines)), 3);
}

/// Two covered stories of one person. Every strict reader follows the longer one, whichever came first.
#[test]
fn of_two_covered_stories_everybody_takes_the_same() {
    let ana = person();
    let (short, mut long) = (diary(&ana, 3, 9, 10), diary(&ana, 3, 9, 10)[..2].to_vec());
    for n in 0..4 {
        long.push(after(
            &ana,
            long.last().expect("a line"),
            "note",
            text(70 + n, 5),
        ));
    }
    long.push(sealed(&ana, long.last().expect("a line")));
    for order in [[&short, &long], [&long, &short]] {
        let reader = Computer::new();
        reader.store.be_strict(true).expect("a store");
        for lines in order {
            give(&reader.store, &raws(lines));
        }
        assert_eq!(here(&reader, covered(&long)), long.len() - 1);
        assert_eq!(here(&reader, &short), 2, "only what both have in common");
    }
}

/// Somebody forges a line of ana's that contradicts her, and the next one after her last. With the switch on, neither
/// gets into her own diary, and she goes on writing under her name.
#[test]
fn a_forged_line_does_not_silence_the_real_person() {
    let (ana, other) = (Computer::new(), Computer::new());
    ana.say("note", object! {"n" => 1});
    ana.say("note", object! {"n" => 2});
    let relay = other.relay();
    ana.knows(relay.address());
    ana.meet();
    let me = ana.store.me();
    let own = ana.store.feed(&me.id, 0, 9).expect("a store");
    let next = craft(
        me,
        2,
        Some(own[1].id),
        NOW,
        "note",
        object! {"n" => "forged"},
    );
    let other_story = craft(
        me,
        1,
        Some(own[0].id),
        NOW,
        "note",
        object! {"n" => "forged"},
    );
    give(&other.store, &raws(&[other_story, next]));
    // Without the switch her computer has to believe that she told two stories.
    ana.meet_at(NOW + 1);
    let write = |now| ana.store.append("note", object! {"n" => 3}, now, &[], &[]);
    assert!(write(NOW + 2).is_err());
    ana.store.confirm().expect("a store");
    assert!(write(NOW + 2).is_err());
    ana.store.be_strict(true).expect("a store");
    assert_eq!(write(NOW + 2).expect("a line").seq, 2);
    assert!(ana.store.bind(NOW + 3).expect("a store").is_some());
    for turn in 4..8 {
        ana.meet_at(NOW + turn);
        assert_eq!(ana.store.unsure(), Ok(None));
    }
    assert!(ana
        .store
        .append("note", object! {"n" => 4}, NOW + 9, &[], &[])
        .is_ok());
}

/// The switch is on, and somebody forges the line that would come next in ana's own diary. It is not taken for hers.
#[test]
fn nobody_writes_on_in_the_name_of_the_owner() {
    let (ana, other) = (Computer::new(), Computer::new());
    ana.store.be_strict(true).expect("a store");
    ana.say("note", object! {"n" => 1});
    let relay = other.relay();
    ana.knows(relay.address());
    ana.meet();
    let me = ana.store.me();
    let own = ana.store.feed(&me.id, 0, 9).expect("a store");
    let body = object! {"n" => "forged"};
    let next = craft(me, 1, Some(own[0].id), NOW, "note", body);
    give(&other.store, &raws(&[next]));
    for turn in 1..4 {
        ana.meet_at(NOW + turn);
        assert_eq!(ana.store.unsure(), Ok(None));
        assert_eq!(
            ana.store
                .head(&me.id)
                .expect("a store")
                .map(|head| head.seq),
            Some(0)
        );
    }
    let mine = ana
        .store
        .append("note", object! {"n" => 2}, NOW + 9, &[], &[]);
    assert_eq!(mine.expect("a line").seq, 1);
}

/// Turning the switch on is enough to get what was refused before.
#[test]
fn the_switch_works_at_once() {
    let (reader, other, ana) = (Computer::new(), Computer::new(), person());
    give(&reader.store, &raws(&flood(&ana)));
    let real = diary(&ana, 5, 9, 10);
    give(&other.store, &raws(&real));
    let relay = other.relay();
    reader.knows(relay.address());
    for turn in 0..3 {
        reader.meet_at(NOW + turn);
    }
    reader.store.be_strict(true).expect("a store");
    reader.meet_at(NOW + 60);
    assert_eq!(here(&reader, covered(&real)), 5);
}

/// Somebody who writes every day and signs everything twice once a week, for ten years, by way of a meeting place that
/// does not know them.
#[test]
fn an_honest_diary_of_ten_years_finds_room() {
    let (other, friend, ana) = (Computer::new(), Computer::new(), person());
    friend
        .store
        .know(&[ana.id], "contact", NOW)
        .expect("a store");
    let signature = "A".repeat(10_476);
    let (mut last, mut lines): (Option<Entry>, Vec<Entry>) = (None, Vec::new());
    for week in 0..520 {
        for (kind, body) in [
            ("note", text(week, 5_000)),
            ("bind", object! {"sig" => signature.clone()}),
        ] {
            let new = match &last {
                None => craft(&ana, 0, None, NOW, kind, body),
                Some(last) => after(&ana, last, kind, body),
            };
            lines.push(new.clone());
            last = Some(new);
        }
    }
    for part in lines.chunks(100) {
        give(&other.store, &raws(part));
    }
    let relay = other.relay();
    friend.knows(relay.address());
    friend.meet();
    assert_eq!(here(&friend, &lines), lines.len());
}

/// A meeting place of a version that did not tell the time is no liar.
#[test]
fn an_older_meeting_place_is_no_liar() {
    let reader = Computer::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a place");
    let address = listener.local_addr().expect("an address");
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let mut socket = socket.expect("a guest");
            let _ = socket.read(&mut [0; 65_536]);
            let session = "00".repeat(16);
            let body = format!(
                "{{\"answers\":[{{\"rows\":[]}}],\"same\":false,\"session\":\"{session}\",\"wants\":[]}}\n"
            );
            let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: ";
            let _ = write!(socket, "{head}{}\r\n\r\n{body}", body.len());
        }
    });
    reader.knows(address);
    let report = reader.meet();
    assert_eq!(
        (report.lies, report.answered, report.apart),
        (vec![], 1, None)
    );
}
