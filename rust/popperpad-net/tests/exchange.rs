//! Several computers exchange what they have, over real sockets.

mod common;

use common::{give, Computer, Writer, NOW};
use popperpad_commons::entry::{self, Draft};
use popperpad_commons::name::Ref;
use popperpad_commons::object;
use popperpad_net::address::Address;
use popperpad_net::file::{export_file, import_file};
use popperpad_net::store::{Limits as Space, Unsure};
use popperpad_net::sync::announce;
use popperpad_net::{identity, invite, open_home};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

#[test]
fn two_computers_end_with_the_same_lines_and_files() {
    let (host, guest) = (Computer::new(), Computer::new());
    let relay = host.relay();
    guest.knows(relay.address());
    host.say("note", object! {"n" => 1});
    let page = b"page of the host".to_vec();
    let body = object! {"page" => Ref::of(&page)};
    host.store
        .append("settle", body, NOW, std::slice::from_ref(&page), &[])
        .expect("a line");
    let answer = b"answer of the guest".to_vec();
    let body = object! {"answer" => Ref::of(&answer)};
    guest
        .store
        .append("result", body, NOW, std::slice::from_ref(&answer), &[])
        .expect("a line");
    guest.store.know(&[host.me()], "host", NOW).expect("known");

    let report = guest.meet();
    assert_eq!(
        (report.peers, report.answered, report.added, report.given),
        (1, 1, 2, 2)
    );
    assert_eq!(report.blobs, 1);
    assert_eq!(guest.all(), host.all());
    assert_eq!(
        host.store
            .blob(&Ref::of(&answer))
            .expect("a store")
            .as_deref(),
        Some(&answer[..])
    );
    assert_eq!(
        guest
            .store
            .blob(&Ref::of(&page))
            .expect("a store")
            .as_deref(),
        Some(&page[..])
    );

    let report = guest.meet();
    assert_eq!(
        (report.answered, report.added, report.given, report.blobs),
        (1, 0, 0, 0),
        "nothing is new"
    );
    guest.say("note", object! {"n" => 2});
    host.say("note", object! {"n" => 3});
    guest.meet();
    assert_eq!(guest.all(), host.all());
}

#[test]
fn a_thousand_small_files_travel_in_one_turn() {
    let (host, guest) = (Computer::new(), Computer::new());
    let relay = host.relay();
    guest.knows(relay.address());
    let answers: Vec<Vec<u8>> = (0..1_000_u32).map(|i| i.to_be_bytes().to_vec()).collect();
    for part in answers.chunks(60) {
        let names: Vec<Ref> = part.iter().map(|data| Ref::of(data)).collect();
        guest
            .store
            .append("result", object! {"blobs" => names}, NOW, part, &[])
            .expect("a line");
    }
    let report = guest.meet();
    assert_eq!(report.given, 17 + 1_000);
    assert_eq!(host.store.missing_of(&[guest.me()], 9), Ok(vec![]));
}

/// Neither of the two can be reached from outside. They only make outgoing requests.
#[test]
fn two_computers_behind_routers_meet_through_a_relay() {
    let (relay, ann, bob) = (Computer::new(), Computer::new(), Computer::new());
    let open = relay.relay();
    ann.knows(open.address());
    bob.knows(open.address());
    let work = vec![3; 40_000];
    let body = object! {"answer" => Ref::of(&work)};
    ann.store
        .append("result", body, NOW, std::slice::from_ref(&work), &[])
        .expect("a line");
    bob.say("ask", object! {"units" => 4});
    bob.store.know(&[ann.me()], "player", NOW).expect("known");
    ann.meet();
    bob.meet();
    ann.meet();
    assert_eq!(ann.all(), bob.all());
    assert_eq!(ann.store.heads().expect("feeds").len(), 2);
    assert_eq!(
        bob.store.blob(&Ref::of(&work)).expect("a store").as_deref(),
        Some(&work[..])
    );
    // The relay is a stranger to both and kept what it could check.
    assert_eq!(relay.all(), bob.all());
}

#[test]
fn three_computers_that_each_know_one_other_come_together() {
    let all: Vec<Computer> = (0..3).map(|_| Computer::new()).collect();
    let relays: Vec<_> = all.iter().map(Computer::relay).collect();
    for (i, computer) in all.iter().enumerate() {
        computer.knows(relays[(i + 1) % 3].address());
        computer.say("note", object! {"who" => i});
    }
    for _ in 0..3 {
        for computer in &all {
            computer.meet();
        }
    }
    assert_eq!(all[0].all().len(), 3);
    assert!(all.iter().all(|computer| computer.all() == all[0].all()));
}

#[test]
fn a_story_told_differently_to_two_relays_is_found_out() {
    let (one, two, reader) = (Computer::new(), Computer::new(), Computer::new());
    let mut cheat = Writer::new(1);
    let mut past: Vec<Vec<u8>> = (0..300)
        .map(|i| cheat.say("note", object! {"n" => i}))
        .collect();
    let mut twin = cheat.twin();
    let mut other = past.clone();
    past.extend((0..20).map(|i| cheat.say("left", object! {"n" => i})));
    other.extend((0..900).map(|i| twin.say("right", object! {"n" => i})));
    give(&one.store, &past);
    give(&two.store, &other);
    let relays = [one.relay(), two.relay()];
    relays
        .iter()
        .for_each(|relay| reader.knows(relay.address()));
    let mut forks = reader.meet().forks;
    forks.extend(reader.meet().forks);
    let key = cheat.me.id;
    assert_eq!(forks, BTreeSet::from([key]));
    let head = reader.store.head(&key).expect("a store").expect("a feed");
    // The room for the second story ends inside it. When the lines after the first story come before those beside it,
    // they fill that room, and the place where the two part stays unknown.
    assert!(
        head.split.is_some_and(|split| (300..320).contains(&split)),
        "{:?}",
        head.split
    );
    assert!(reader.store.proof(&key).expect("a store").is_some());
    let lines = reader.all().len();
    assert!(
        lines > 340,
        "both stories, as far as there is room: {lines}"
    );

    // Whoever knows the cheat passes the proof on.
    assert_eq!(one.store.forked(), Ok(vec![]));
    reader.store.know(&[key], "player", NOW).expect("known");
    reader.meet_at(NOW + 4_000);
    assert_eq!(
        (one.store.forked(), two.store.forked()),
        (Ok(vec![key]), Ok(vec![key]))
    );
}

#[test]
fn computers_with_different_halves_of_a_split_feed_come_to_agree() {
    let (host, guest) = (Computer::new(), Computer::new());
    let mut cheat = Writer::new(1);
    let past: Vec<Vec<u8>> = (0..400)
        .map(|i| cheat.say("note", object! {"n" => i}))
        .collect();
    let mut twin = cheat.twin();
    let left: Vec<Vec<u8>> = (0..100)
        .map(|i| cheat.say("left", object! {"n" => i}))
        .collect();
    let right: Vec<Vec<u8>> = (0..50)
        .map(|i| twin.say("right", object! {"n" => i}))
        .collect();
    give(&host.store, &past);
    give(&host.store, &left);
    give(&guest.store, &past);
    give(&guest.store, &right);
    guest
        .store
        .know(&[cheat.me.id], "player", NOW)
        .expect("known");
    let relay = host.relay();
    guest.knows(relay.address());
    for i in 0..3 {
        guest.meet_at(NOW + i);
    }
    assert_eq!(guest.all().len(), 550);
    assert_eq!(guest.all(), host.all());
    let report = guest.meet_at(NOW + 9);
    assert_eq!((report.added, report.given), (0, 0));
}

/// Another computer with the same key and nothing else.
fn restored(mine: &Computer) -> Computer {
    let words = mine.store.me().words().join(" ");
    let Computer {
        folder,
        store,
        sync,
    } = Computer::new();
    identity::prepare(store.folder(), &words).expect("twelve words");
    drop((store, sync));
    let store = Arc::new(open_home(&folder.path().join("home")).expect("the same person"));
    let sync = popperpad_net::sync::Sync::new(store.clone());
    Computer {
        folder,
        store,
        sync,
    }
}

#[test]
fn a_relay_that_never_saw_a_restored_key_proves_nothing() {
    let (old, new, mine) = (Computer::new(), Computer::new(), Computer::new());
    let (there, fresh) = (old.relay(), new.relay());
    mine.knows(there.address());
    for i in 0..5 {
        mine.say("note", object! {"n" => i});
    }
    mine.meet();

    let back = restored(&mine);
    back.knows(fresh.address());
    for turn in 0..3 {
        assert_eq!(back.meet_at(NOW + turn).answered, 1);
        assert_eq!(back.store.unsure(), Ok(Some(Unsure::Restored)));
    }
    // With both, the one that knows this key decides.
    back.knows(there.address());
    back.meet_at(NOW + 9);
    assert_eq!(back.store.unsure(), Ok(None));
    assert_eq!(back.say("note", object! {"n" => 5}).seq, 5);

    // When every relay is new, only the owner can know.
    let again = restored(&mine);
    let empty = Computer::new();
    let newest = empty.relay();
    again.knows(newest.address());
    assert_eq!(again.meet().answered, 1);
    assert_eq!(again.store.unsure(), Ok(Some(Unsure::Restored)));
    again.store.confirm().expect("the owner is sure");
    assert_eq!(again.store.unsure(), Ok(None));
}

/// The next line of somebody with a date before the one it follows.
fn backdated(who: &Writer) -> Vec<u8> {
    let last = who.last.as_ref().expect("a line before");
    let draft = Draft {
        keys: who.me.keys,
        seq: last.seq + 1,
        prev: Some(last.id),
        at: last.at - 1,
        kind: "note",
        body: object! {"late" => true},
    };
    let new = entry::write(draft, |message| who.me.sign(message));
    new.expect("a valid line").raw
}

#[test]
fn a_backdated_line_is_not_the_fault_of_whoever_passes_it_on() {
    let (host, relay, guest) = (Computer::new(), Computer::new(), Computer::new());
    let (first, second) = (host.relay(), relay.relay());
    let mut ann = Writer::new(1);
    for computer in [&host, &guest] {
        let known = computer.store.know(&[ann.me.id], "player", NOW);
        known.expect("a store");
    }
    // The line and a late one after it go to different places.
    let line = ann.say("note", object! {"n" => 1});
    give(&relay.store, &[backdated(&ann)]);
    give(&host.store, &[line]);
    guest.say("note", object! {"n" => 2});
    guest.knows(first.address());
    guest.meet();
    guest.knows(second.address());
    let report = guest.meet_at(NOW + 1);
    assert_eq!((report.answered, report.lies), (2, vec![]));
    assert_eq!(relay.all(), guest.all());

    // A feed that is split at a line this computer has no room for. The late one beside it would still fit.
    let space = Space {
        disk: 32 << 20,
        ..Space::default()
    };
    let small = Computer::with(space);
    let mut ben = Writer::new(2);
    let long = || object! {"x" => "x".repeat(14_000)};
    let mut lines: Vec<_> = (0..4).map(|_| ben.say("note", long())).collect();
    let late = backdated(&ben);
    lines.extend([ben.say("note", long()), late]);
    give(&host.store, &lines);
    small.knows(first.address());
    small.say("note", object! {"n" => 3});
    for turn in 0..3 {
        let report = small.meet_at(NOW + turn);
        assert_eq!((report.answered, report.lies), (1, vec![]));
    }
}

#[test]
fn a_restored_key_waits_until_somebody_shows_what_it_wrote() {
    let (relay, mine) = (Computer::new(), Computer::new());
    let open = relay.relay();
    mine.knows(open.address());
    for i in 0..5 {
        mine.say("note", object! {"n" => i});
    }
    mine.meet();
    let back = restored(&mine);
    assert_eq!(
        (back.me(), back.store.unsure()),
        (mine.me(), Ok(Some(Unsure::Restored)))
    );
    let write = || back.store.append("note", object! {"n" => 5}, NOW, &[], &[]);
    write().expect_err("this key may have written more");
    back.meet();
    write().expect_err("there was nobody to ask");
    back.knows(open.address());
    back.meet();
    assert_eq!(back.store.unsure(), Ok(None));
    assert_eq!(write().expect("a line").seq, 5);
}

#[test]
fn an_invitation_makes_two_people_known_to_each_other_once() {
    let (relay, ann, bob, eve) = (
        Computer::new(),
        Computer::new(),
        Computer::new(),
        Computer::new(),
    );
    invite::make(&ann.store, NOW).expect_err("there is no place to meet");
    let open = relay.relay();
    ann.knows(open.address());
    let link = invite::make(&ann.store, NOW).expect("a link");
    assert_eq!(
        invite::Invite::read(&link).expect("our link").from,
        ann.me()
    );
    invite::accept(&ann.store, &link, NOW).expect_err("her own");
    invite::accept(&bob.store, &link[..link.len() / 2], NOW).expect_err("half a link");
    invite::accept(&bob.store, &link, NOW + invite::LASTS + 1).expect_err("too late");
    assert_eq!(bob.all().len(), 0);
    assert_eq!(
        invite::accept(&bob.store, &format!(" {link}\n"), NOW),
        Ok(ann.me())
    );
    invite::accept(&bob.store, &link, NOW).expect("twice does no harm");
    assert_eq!(bob.all().len(), 1);

    // Eve copies the proof from his line, and later opens the same link herself.
    let proof = bob.store.vouches(&bob.me()).expect("lines")[0].body.clone();
    eve.knows(open.address());
    eve.say("vouch", proof);
    eve.meet();
    ann.meet();
    assert_eq!(
        ann.store.known(Some("contact")),
        Ok(vec![]),
        "the proof is for his key only"
    );
    // Many strangers vouch for her too. That is no answer either.
    let crowd: Vec<Vec<u8>> = (0..1_500)
        .map(|i| {
            Writer::new(100 + i).say(
                "vouch",
                object! {"key" => ann.me(), "invite" => "0".repeat(64)},
            )
        })
        .collect();
    give(&ann.store, &crowd);
    bob.meet();
    for _ in 0..3 {
        ann.meet();
    }
    invite::accept(&eve.store, &link, NOW).expect("she has the link too");
    eve.meet();
    ann.meet();
    assert_eq!(ann.store.known(Some("contact")), Ok(vec![bob.me()]));
    assert_eq!(bob.store.known(Some("contact")), Ok(vec![ann.me()]));
    bob.meet();
    let both = bob.store.vouched_for(&bob.me()).expect("lines");
    assert_eq!(
        both.iter().map(|line| line.feed).collect::<Vec<_>>(),
        [ann.me()]
    );
}

#[test]
fn an_address_from_somebody_we_know_is_a_hint_and_no_more() {
    let (host, guest) = (Computer::new(), Computer::new());
    let relay = host.relay();
    let secret = Computer::new();
    let inside = secret.relay();
    let trap: Address = format!("http://{}", inside.address())
        .parse()
        .expect("an address");
    announce(&host.store, Some(&trap), NOW).expect("said");
    announce(&host.store, Some(&trap), NOW).expect("said once");
    assert_eq!(host.all().len(), 1);
    guest.knows(relay.address());
    guest.meet();
    assert_eq!(
        guest.store.peers().expect("peers").len(),
        1,
        "hints of strangers are not even kept"
    );
    host.say("peer", object! {"address" => trap.to_string(), "n" => 1});
    guest
        .store
        .know(&[host.me()], "contact", NOW)
        .expect("known");
    guest.meet();
    let heard = guest.store.peers().expect("peers");
    assert_eq!(heard.len(), 2);
    secret.say("note", object! {"inside" => true});
    let report = guest.meet_at(NOW + 50);
    assert_eq!(
        (report.peers, report.answered),
        (2, 1),
        "it leads into a private network"
    );
    assert_eq!(guest.store.head(&secret.me()), Ok(None));
}

#[test]
fn a_file_carries_the_same_as_the_network() {
    let (ann, bob) = (Computer::new(), Computer::new());
    let page = vec![8; 5_000];
    let body = object! {"page" => Ref::of(&page)};
    ann.store
        .append(
            "settle",
            body,
            NOW,
            std::slice::from_ref(&page),
            &[("salt", "x", b"secret-salt".to_vec())],
        )
        .expect("a line");
    let mut stranger = Writer::new(1);
    give(&ann.store, &[stranger.say("note", object! {"n" => 1})]);
    let mut friend = Writer::new(2);
    give(
        &ann.store,
        &(0..3_000)
            .map(|i| friend.say("note", object! {"n" => i}))
            .collect::<Vec<_>>(),
    );
    ann.store
        .know(&[friend.me.id], "contact", NOW)
        .expect("known");
    let path = ann.folder.path().join("lines.pop");
    assert_eq!(export_file(&ann.store, &path), Ok(3_001));
    let raw = std::fs::read(&path).expect("a file");
    assert!(!raw.windows(11).any(|part| part == b"secret-salt"));
    assert!(!path.with_extension("pop.part").exists());

    let found = import_file(&bob.store, &path, NOW).expect("a good file");
    assert_eq!((found.lines, found.blobs, found.refused), (3_001, 1, 0));
    assert_eq!(
        bob.store.blob(&Ref::of(&page)).expect("a store").as_deref(),
        Some(&page[..])
    );
    let found = import_file(&bob.store, &path, NOW).expect("the same file");
    assert_eq!((found.lines, found.blobs, found.refused), (0, 0, 0));

    // Damaged in every way, it brings what is still good and nothing else.
    let eve = Computer::new();
    for (at, byte) in [(0, b'x'), (300, b'x'), (raw.len() - 3_000, b'x')] {
        let mut bad = raw.clone();
        bad[at] ^= byte;
        std::fs::write(&path, bad).expect("a file");
        let _ = import_file(&eve.store, &path, NOW);
    }
    for (cut, tail) in [
        (raw.len() - 10, &b""[..]),
        (raw.len(), b"file 99999999999\n"),
        (raw.len(), b"file 0\n"),
        (5, b""),
    ] {
        let mut bad = raw[..cut].to_vec();
        bad.extend_from_slice(tail);
        std::fs::write(&path, bad).expect("a file");
        import_file(&eve.store, &path, NOW).expect_err("a damaged file");
    }
    let good = ann.all();
    assert!(eve.all().iter().all(|line| good.contains(line)));
}

#[test]
fn a_link_with_the_name_of_an_export_is_not_followed() {
    let mine = Computer::new();
    mine.say("note", object! {"n" => 1});
    let shared = tempfile::tempdir().expect("a folder");
    let (letter, path) = (
        mine.folder.path().join("letter"),
        shared.path().join("lines"),
    );
    let part = shared.path().join("lines.part");
    std::fs::write(&letter, b"years of work").expect("a file");
    std::os::unix::fs::symlink(&letter, &part).expect("a link");
    assert_eq!(export_file(&mine.store, &path), Ok(1));
    std::fs::hard_link(&letter, &part).expect("another name");
    assert_eq!(export_file(&mine.store, &path), Ok(1));
    assert_eq!(std::fs::read(&letter).expect("a file"), b"years of work");
    // What is left of an export that was cut short does not matter.
    std::fs::write(&part, b"half of it").expect("a file");
    assert_eq!(export_file(&mine.store, &path), Ok(1));
    assert!(!part.exists());
    let link = std::fs::symlink_metadata(&path).expect("the export");
    assert!(link.is_file());
}

#[test]
fn five_thousand_new_keys_leave_everybody_we_know_untouched() {
    let space = Space {
        disk: 24 << 20,
        ..Space::default()
    };
    let (relay, ann) = (Computer::with(space), Computer::with(space));
    let open = relay.relay();
    ann.knows(open.address());
    let page = vec![1; 9_000];
    let mut friend = Writer::new(1);
    let lines = [
        friend.say("settle", object! {"page" => Ref::of(&page)}),
        friend.say("note", object! {"n" => 1}),
    ];
    for computer in [&relay, &ann] {
        computer
            .store
            .know(&[friend.me.id], "contact", NOW)
            .expect("known");
        give(&computer.store, &lines);
        assert_eq!(
            computer.store.put_blob(&Ref::of(&page), &page, NOW),
            Ok(true)
        );
    }
    let own = ann.say("note", object! {"n" => 1});
    let start = Instant::now();
    let crowd: Vec<Vec<u8>> = (0..5_000)
        .map(|i| Writer::new(1_000 + i).say("note", object! {"text" => "x".repeat(300)}))
        .collect();
    for part in crowd.chunks(1_000) {
        give(&relay.store, part);
    }
    let made = start.elapsed();
    for _ in 0..3 {
        ann.meet();
    }
    println!(
        "5,000 new keys: {made:?} to sign and take, {:?} with three meetings",
        start.elapsed()
    );
    for computer in [&relay, &ann] {
        assert_eq!(
            computer.store.raws(&friend.me.id, 0, usize::MAX),
            Ok(lines.to_vec())
        );
        assert_eq!(computer.store.has_blob(&Ref::of(&page)), Ok(true));
        let sizes = computer.store.sizes().expect("sizes");
        assert!(sizes.newcomers <= 3 << 20, "{sizes:?}");
        let feeds = computer.store.heads().expect("feeds").len();
        assert!((2_000..5_000).contains(&feeds), "{feeds} feeds");
    }
    assert_eq!(ann.store.entry(&own.id), Ok(Some(own)));
}

/// A small generator, so that a failure can be repeated.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
}

/// `POPPERPAD_SEEDS=100` tries that many.
fn seeds() -> u64 {
    let more = std::env::var("POPPERPAD_SEEDS").ok();
    more.and_then(|text| text.parse().ok()).unwrap_or(3)
}

/// Honest people and keys that branch again and again write at random moments, and meetings happen in a random order.
#[test]
fn whatever_the_order_everybody_ends_with_the_same() {
    for seed in 1..=seeds() {
        let mut dice = Dice(seed);
        let all: Vec<Computer> = (0..4).map(|_| Computer::new()).collect();
        let relays: Vec<_> = all.iter().take(2).map(Computer::relay).collect();
        // Everybody asks the first relay, some the second too.
        for (i, computer) in all.iter().enumerate().skip(1) {
            computer.knows(relays[0].address());
            if i > 1 {
                computer.knows(relays[1].address());
            }
        }
        let mut cheats: Vec<Vec<Writer>> = (0..3).map(|i| vec![Writer::new(i)]).collect();
        let mut people: Vec<_> = all.iter().map(Computer::me).collect();
        people.extend(cheats.iter().map(|branches| branches[0].me.id));
        for computer in &all {
            computer.store.know(&people, "player", NOW).expect("known");
        }
        let mut now = NOW;
        for step in 0..60 {
            now += 1;
            let here = &all[dice.roll(4)];
            match dice.roll(5) {
                0 => drop(here.say("note", object! {"step" => step})),
                1 | 2 => {
                    let branches = &mut cheats[dice.roll(3)];
                    let which = dice.roll(branches.len());
                    if branches.len() < 4 && dice.roll(4) == 0 {
                        let twin = branches[which].twin();
                        branches.push(twin);
                    }
                    let lines: Vec<_> = (0..=dice.roll(30))
                        .map(|i| {
                            branches[which].say(
                                "note",
                                object! {"step" => step, "branch" => which, "i" => i},
                            )
                        })
                        .collect();
                    // Only some of them reach this computer, so there are gaps.
                    give(&here.store, &lines[dice.roll(lines.len())..]);
                    give(&all[dice.roll(4)].store, &lines);
                }
                _ => drop(here.meet_at(now)),
            }
        }
        let mut rounds = 0;
        while all.iter().any(|computer| computer.all() != all[0].all()) {
            rounds += 1;
            assert!(rounds < 12, "seed {seed}: they never agree");
            for computer in &all {
                now += 1;
                let report = computer.meet_at(now);
                assert_eq!(report.lies, vec![], "seed {seed}");
            }
        }
        let forks = all[0].store.forked().expect("a store");
        for computer in &all {
            assert_eq!(computer.store.forked(), Ok(forks.clone()), "seed {seed}");
            let report = computer.meet_at(now);
            assert_eq!((report.added, report.given), (0, 0), "seed {seed}");
        }
        println!(
            "seed {seed}: {} lines, {} keys that branched, {rounds} rounds",
            all[0].all().len(),
            forks.len()
        );
    }
}
