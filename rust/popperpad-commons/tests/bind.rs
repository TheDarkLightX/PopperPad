//! The second signature: what it covers, what it does not, and what somebody can do who has broken the first key.
//!
//! These people have both private keys, unlike those of the other tests.

use ed25519_dalek::{Signer as _, SigningKey};
use fips205::slh_dsa_sha2_128s as second;
use fips205::traits::{KeyGen, SerDes, Signer as _, Verifier as _};
use popperpad_commons::bind::{self, Cover, SIGNATURE};
use popperpad_commons::entry::{self, told_two_stories, Draft, Entry, MAX_BYTES};
use popperpad_commons::name::Keys;
use popperpad_commons::value::encode;
use popperpad_commons::{object, Json, Key};
use popperpad_core::json::loads_bytes;
use popperpad_core::key_file::base64;
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

// --- people with two keys --------------------------------------------------------------------------------------------

struct Person {
    keys: Keys,
    line: SigningKey,
    bind: second::PrivateKey,
}

impl Person {
    fn new(name: &str) -> Self {
        let bytes = |what: &str| -> [u8; 32] { Sha256::digest(format!("{what} {name}")).into() };
        let part = |what: &str| -> [u8; 16] { bytes(what)[..16].try_into().expect("16 bytes") };
        let line = SigningKey::from_bytes(&bytes("line"));
        let (public, bind) = second::KG::keygen_from_seed(&part("a"), &part("b"), &part("c"));
        let keys = Keys {
            line: line.verifying_key().to_bytes(),
            bind: public.into_bytes(),
        };
        Self { keys, line, bind }
    }

    /// The line after `last`.
    fn say(&self, last: Option<&Entry>, kind: &str, body: Json) -> Entry {
        let draft = Draft {
            keys: self.keys,
            seq: last.map_or(0, |last| last.seq + 1),
            prev: last.map(|last| last.id),
            at: 1_000,
            kind,
            body,
        };
        let line = entry::write(draft, |text| self.line.sign(text).to_bytes()).expect("a line");
        assert_eq!(entry::read(&line.raw).as_ref(), Ok(&line));
        line
    }

    fn note(&self, last: Option<&Entry>, text: &str) -> Entry {
        self.say(last, "note", object! {"text" => text})
    }

    fn second(&self, message: &[u8]) -> [u8; SIGNATURE] {
        self.bind.try_sign(message, &[], false).expect("no context")
    }

    fn bind(&self, last: &Entry) -> Entry {
        let body = bind::body(last.feed, last.seq, last.id, |text| self.second(text));
        self.say(Some(last), bind::KIND, body)
    }

    /// A line of a kind and body of its own with whatever stands in `sig`.
    fn claim(&self, last: &Entry, signature: impl Into<Json>) -> Entry {
        self.say(Some(last), bind::KIND, object! {"sig" => signature.into()})
    }
}

/// Making a second key takes a moment, and signing with it most of a second. So all tests share these.
static ANA: LazyLock<Person> = LazyLock::new(|| Person::new("ana"));
static BEN: LazyLock<Person> = LazyLock::new(|| Person::new("ben"));

/// Three notes and a second signature over them.
static FEED: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let mut feed: Vec<Entry> = Vec::new();
    for text in ["zero", "one", "two"] {
        feed.push(ANA.note(feed.last(), text));
    }
    feed.push(ANA.bind(&feed[2]));
    feed
});

fn good(line: &Entry) -> bool {
    bind::read(line).is_ok()
}

fn cover<'a>(lines: impl IntoIterator<Item = &'a Entry>) -> Cover {
    Cover::of(lines, good)
}

// --- the official test vectors ---------------------------------------------------------------------------------------

/// The vectors that NIST publishes for this set of parameters (ACVP-Server, gen-val/json-files, files `keyGen`,
/// `sigGen` and `sigVer` of `SLH-DSA-...-FIPS205`): all ten keys, one signature without extra randomness and without a
/// context, as they are used here, and a right and a wrong one to check.
#[test]
fn the_official_vectors_hold() {
    fn bytes(row: &Json, name: &str) -> Vec<u8> {
        hex::decode(row.get(name).and_then(Json::as_str).expect("digits")).expect("digits")
    }
    fn exact<const N: usize>(row: &Json, name: &str) -> [u8; N] {
        bytes(row, name).try_into().expect("the right length")
    }
    let all = loads_bytes(include_bytes!("nist/slh-dsa-sha2-128s.json")).expect("JSON");
    let rows = |part: &str, count: usize| {
        let rows = all.get(part).and_then(Json::as_array).expect("a list");
        assert_eq!(rows.len(), count, "{part}");
        rows
    };
    for row in rows("keys", 10) {
        let [a, b, c] = ["skSeed", "skPrf", "pkSeed"].map(|name| exact::<16>(row, name));
        let (public, _) = second::KG::keygen_from_seed(&a, &b, &c);
        assert_eq!(public.into_bytes(), exact(row, "pk"));
    }
    for row in rows("signs", 1) {
        let key = second::PrivateKey::try_from_bytes(exact(row, "sk")).expect("a key");
        let signature = key.try_sign(&bytes(row, "message"), &bytes(row, "context"), false);
        assert_eq!(signature, Ok(exact(row, "signature")));
    }
    let mut right = 0;
    for row in rows("checks", 2) {
        let key = second::PublicKey::try_from_bytes(exact(row, "pk")).expect("a key");
        let (message, context) = (bytes(row, "message"), bytes(row, "context"));
        let passes = key.verify(&message, &exact(row, "signature"), &context);
        assert_eq!(Some(passes), row.get("testPassed").and_then(Json::as_bool));
        right += usize::from(passes);
    }
    assert_eq!(right, 1);
}

// --- names -----------------------------------------------------------------------------------------------------------

/// A line put together by hand: what [`entry::write`] would never do.
fn forged(record: &Json, signer: &SigningKey) -> Vec<u8> {
    let message = object! {"body" => record.clone(), "domain" => entry::DOMAIN};
    let signature = signer.sign(&encode(&message).expect("a record")).to_bytes();
    let Json::Object(mut line) = record.clone() else {
        unreachable!("a record has names")
    };
    line.insert("sig".to_owned(), hex::encode(signature).into());
    encode(&line.into()).expect("a line")
}

#[test]
fn keys_speak_only_for_the_name_that_is_their_hash() {
    let record = |feed: Key, keys: Json| {
        object! {
            "at" => 5, "body" => object! {}, "feed" => feed, "keys" => keys, "kind" => "note",
            "prev" => Json::Null, "seq" => 0,
        }
    };
    let (ana, ben) = (ANA.keys, BEN.keys);
    let read = |feed: Key, keys: Json, signer: &Person| {
        entry::read(&forged(&record(feed, keys), &signer.line)).map(|line| line.feed)
    };
    assert_eq!(read(ana.name(), ana.into(), &ANA), Ok(ana.name()));
    let mixed = Keys {
        line: ben.line,
        bind: ana.bind,
    };
    let turned = Keys {
        line: ana.bind,
        bind: ana.line,
    };
    // Ben signs under Ana's name with his keys, with her second key beside his first, and with her keys.
    for keys in [ben, mixed, turned, ana] {
        read(ana.name(), keys.into(), &BEN).expect_err("somebody else's name");
    }
    // The name is not one of the two keys either, as it is in simpler systems.
    read(Key(ben.line), ben.into(), &BEN).expect_err("a key is not a name");
    let text = ana.to_string();
    for wrong in [
        text.to_uppercase(),
        text[..127].to_owned(),
        format!("{text}0"),
        text[..64].to_owned(),
        String::new(),
    ] {
        assert!(Keys::parse(&wrong).is_err());
        read(ana.name(), wrong.into(), &ANA).expect_err("another spelling");
    }
    read(ana.name(), Json::Null, &ANA).expect_err("no keys");
    let Json::Object(mut without) = record(ana.name(), ana.into()) else {
        unreachable!("a record has names")
    };
    without.shift_remove("keys");
    entry::read(&forged(&without.into(), &ANA.line)).expect_err("no keys");
}

// --- one second signature --------------------------------------------------------------------------------------------

#[test]
fn a_second_signature_covers_the_line_before_it() {
    let last = FEED.last().expect("a line");
    assert_eq!(bind::read(last), Ok(2));
    assert!(
        last.raw.len() <= MAX_BYTES * 3 / 4,
        "{} bytes",
        last.raw.len()
    );
    println!(
        "{} bytes in a note, {} in a bind",
        FEED[2].raw.len(),
        last.raw.len()
    );
    bind::read(&FEED[2]).expect_err("a note");
    // Another key pair that signs lines cannot stand in for the second one.
    let ed25519 = [
        ANA.line.sign(b"x").to_bytes().to_vec(),
        vec![0; SIGNATURE - 64],
    ]
    .concat();
    for wrong in [ed25519, vec![0; SIGNATURE], vec![0xff; SIGNATURE]] {
        bind::read(&ANA.claim(&FEED[2], base64(&wrong))).expect_err("no second signature");
    }
}

#[test]
fn a_second_signature_holds_for_one_feed_one_number_and_one_line() {
    let last = &FEED[2];
    let sealed = |text: Vec<u8>, who: &Person| base64(&who.second(&text));
    let right = bind::message(last.feed, last.seq, last.id);
    assert_eq!(
        bind::read(&ANA.claim(last, sealed(right.clone(), &ANA))),
        Ok(2)
    );
    for wrong in [
        bind::message(BEN.keys.name(), last.seq, last.id),
        bind::message(last.feed, last.seq + 1, last.id),
        bind::message(last.feed, last.seq, FEED[1].id),
        last.id.0.to_vec(),
    ] {
        bind::read(&ANA.claim(last, sealed(wrong, &ANA))).expect_err("signed for something else");
    }
    bind::read(&ANA.claim(last, sealed(right, &BEN)))
        .expect_err("the second key of another person");
    // The same words after another line, and in the first line of a feed, where there is nothing to cover.
    let signature = FEED[3].body.get("sig").expect("a signature").clone();
    bind::read(&ANA.claim(&FEED[1], signature.clone())).expect_err("after another line");
    let first = ANA.say(None, bind::KIND, object! {"sig" => signature});
    bind::read(&first).expect_err("nothing before it");
}

#[test]
fn a_second_signature_has_one_spelling() {
    let last = &FEED[2];
    let text = FEED[3]
        .body
        .get("sig")
        .and_then(Json::as_str)
        .expect("digits");
    let bytes = |change: fn(&mut Vec<u8>)| {
        let mut out = ANA
            .second(&bind::message(last.feed, last.seq, last.id))
            .to_vec();
        change(&mut out);
        out
    };
    assert_eq!(
        base64(&bytes(|_| {})),
        text,
        "the same message, the same signature"
    );
    assert!(text.ends_with('=') && !text.ends_with("=="));
    let at = text.len() - 2;
    // The last digit has two bits that stand for nothing.
    let digit = text.as_bytes()[at];
    let twin = |step: u8| format!("{}{}=", &text[..at], char::from(digit + step));
    let wrong = [
        twin(1),
        twin(2),
        text[..text.len() - 1].to_owned(),
        format!("{text}="),
        format!("{text}AAAA"),
        format!("{}\n", &text[..text.len() - 1]),
        format!(" {}", &text[1..]),
        format!("={}", &text[1..]),
        format!("{}==", &text[..at]),
        text.replace(['+', '/'], "-"),
        String::new(),
        base64(&bytes(|out| out.truncate(SIGNATURE - 1))),
        base64(&bytes(|out| out.push(0))),
        "é".repeat(text.len() / 2),
    ];
    for wrong in wrong {
        bind::read(&ANA.claim(last, wrong.as_str())).expect_err(&wrong);
    }
    bind::read(&ANA.claim(last, Json::Null)).expect_err("no text");
    let more = object! {"sig" => text, "more" => 1};
    bind::read(&ANA.say(Some(last), bind::KIND, more)).expect_err("one field too many");
    bind::read(&ANA.say(Some(last), bind::KIND, object! {})).expect_err("no field");
}

/// Nobody can change one byte of the line, and whoever broke the first key and signs it again, none of the signature.
fn changed_in(digits: impl Iterator<Item = usize>) {
    let line = &FEED[3];
    let text = line.body.get("sig").and_then(Json::as_str).expect("digits");
    let start = line.raw.windows(8).position(|part| part == b"{\"sig\":\"");
    let start = start.expect("the second signature") + 8;
    let around = (0..start).chain(start + text.len()..line.raw.len());
    let digits: Vec<usize> = digits.collect();
    for i in around.chain(digits.iter().map(|digit| start + digit)) {
        let mut wrong = line.raw.clone();
        wrong[i] ^= 1;
        assert!(entry::read(&wrong).is_err(), "byte {i}");
    }
    for i in digits {
        let other = if text.as_bytes()[i] == b'A' { "B" } else { "A" };
        let body = object! {"sig" => [&text[..i], other, &text[i + 1..]].concat()};
        let again = Entry {
            body,
            ..line.clone()
        };
        assert!(bind::read(&again).is_err(), "digit {i}");
    }
}

/// Digits of one signature in base64.
const DIGITS: usize = 10_476;

#[test]
fn a_changed_bind_is_refused() {
    // All bytes around the signature, its first and last digits, and some of each part between them.
    let some = (0..DIGITS).filter(|i| i % 37 == 0 || *i < 30 || *i > DIGITS - 30);
    changed_in(some);
}

#[test]
#[ignore = "the same for each of ten thousand digits takes half a minute"]
fn a_bind_with_any_byte_changed_is_refused() {
    changed_in(0..DIGITS);
}

// --- a whole feed ----------------------------------------------------------------------------------------------------

#[test]
fn one_check_covers_a_feed_in_order() {
    let mut feed = FEED.clone();
    feed.push(ANA.note(feed.last(), "four"));
    feed.push(ANA.bind(&feed[4]));
    feed.push(ANA.note(feed.last(), "six"));
    let mut asked = Vec::new();
    let found = Cover::of(feed.iter().rev(), |line| {
        asked.push(line.seq);
        good(line)
    });
    assert_eq!(asked, [5], "the last one stands for the one before");
    assert_eq!((found.last(), found.split()), (Some(4), None));
    let covered: Vec<bool> = feed.iter().map(|line| found.has(line)).collect();
    assert_eq!(covered, [true, true, true, true, true, false, false]);

    // When the last one is worth nothing, the one before still holds.
    let found = Cover::of(&feed, |line| line.seq != 5 && good(line));
    assert_eq!(found.last(), Some(2));
    // What stands before a gap is not known to be the same story.
    let found = cover(feed.iter().filter(|line| line.seq != 1));
    let covered: Vec<bool> = feed.iter().map(|line| found.has(line)).collect();
    assert_eq!(covered, [false, true, true, true, true, false, false]);
    let nothing = cover(&feed[..3]);
    assert_eq!(
        (nothing.clone(), nothing.last(), nothing.split()),
        (Cover::default(), None, None)
    );
}

/// Somebody has computed Ana's first private key from her public one. The second they cannot.
#[test]
fn whoever_breaks_the_first_key_writes_lines_that_do_not_count() {
    let honest = {
        let mut feed = FEED.clone();
        feed.push(ANA.note(feed.last(), "four"));
        feed
    };
    // Everything a forger can do is made of these: lines beside hers, after hers, and copies of her second signature.
    let beside = ANA.note(Some(&honest[0]), "not hers");
    let further = ANA.note(Some(&beside), "nor this");
    let signature = honest[3].body.get("sig").expect("a signature").clone();
    let copied = ANA.claim(&further, signature.clone());
    let after = ANA.note(Some(&honest[4]), "nor that");
    let stolen = ANA.claim(
        &after,
        base64(&BEN.second(&bind::message(after.feed, 5, after.id))),
    );
    // The same second signature in another line with the same number: true for what is before it, and for no more.
    let again = ANA.say(
        Some(&honest[2]),
        bind::KIND,
        object! {"sig" => signature.clone()},
    );
    assert_eq!(again, honest[3]);
    let other = {
        let draft = Draft {
            keys: ANA.keys,
            seq: 3,
            prev: Some(honest[2].id),
            at: 1_001,
            kind: bind::KIND,
            body: object! {"sig" => signature},
        };
        entry::write(draft, |text| ANA.line.sign(text).to_bytes()).expect("a line")
    };
    let forgery = [beside, further, copied, after, stolen, other];
    for line in &forgery {
        entry::read(&line.raw).expect("a broken key signs everything");
    }
    assert!(told_two_stories(&forgery[0], &honest[1]) && told_two_stories(&forgery[5], &honest[3]));

    // Without the switch she told two stories. With it, only what she signed twice was ever said.
    let found = cover(honest.iter().chain(&forgery));
    assert_eq!((found.last(), found.split()), (Some(2), None));
    assert!(honest[..3].iter().all(|line| found.has(line)));
    assert!(!forgery.iter().any(|line| found.has(line)));
    assert!(!found.proves(&forgery[0], &honest[1]) && !found.proves(&honest[1], &forgery[0]));
    assert!(!found.proves(&forgery[5], &honest[3]));

    // She goes on where she was, whatever others wrote in her name.
    let next = ANA.bind(&honest[4]);
    let found = cover(honest.iter().chain(&forgery).chain([&next]));
    assert_eq!((found.last(), found.split()), (Some(4), None));
    assert!(honest.iter().all(|line| found.has(line)));
    assert!(!forgery.iter().any(|line| found.has(line)));
}

/// Two stories under both keys are nobody's fault but hers.
#[test]
fn a_person_who_signs_both_stories_twice_is_caught() {
    let left = [ANA.note(Some(&FEED[1]), "left")];
    let left = [left[0].clone(), ANA.bind(&left[0])];
    let lines = || FEED.iter().chain(&left);
    let found = cover(lines());
    assert_eq!((found.last(), found.split()), (Some(2), Some(2)));
    assert!(found.proves(&FEED[2], &left[0]) && found.proves(&left[0], &FEED[2]));
    assert!(!found.proves(&FEED[2], &FEED[1]) && !found.proves(&FEED[2], &FEED[2]));
    // Both sides are needed: with one second signature less there is one story.
    for missing in [&FEED[3], &left[1]] {
        let found = cover(lines().filter(|line| line.id != missing.id));
        assert_eq!((found.last(), found.split()), (Some(2), None));
        assert!(!found.proves(&FEED[2], &left[0]));
    }
    // Half of a story proves it too: this line follows one that nobody has shown yet.
    let unseen = lines().filter(|line| line.id != left[0].id);
    assert_eq!(cover(unseen).split(), Some(2));
}

/// A second signature names a number and a line. If the line says another number, it is not a part of the story.
#[test]
fn a_line_under_a_wrong_number_covers_nothing_before_it() {
    let draft = Draft {
        keys: ANA.keys,
        seq: 7,
        prev: Some(FEED[2].id),
        at: 1_000,
        kind: bind::KIND,
        body: bind::body(ANA.keys.name(), 6, FEED[2].id, |text| ANA.second(text)),
    };
    let line = entry::write(draft, |text| ANA.line.sign(text).to_bytes()).expect("a line");
    assert_eq!(bind::read(&line), Ok(6));
    let found = cover(FEED[..3].iter().chain([&line]));
    assert!(!FEED[..3].iter().any(|line| found.has(line)));
}
