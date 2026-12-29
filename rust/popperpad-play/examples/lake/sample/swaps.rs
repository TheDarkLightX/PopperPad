//! People, and what they do for each other.

use super::{
    bird, done, hostile_bird, nothing_here, now, refuse, text, with, Bird, Refuse, Scene, ANA,
    CURLEW, DAY, FLOCK, HERON, HOUR, ME, SAM, TEAL, TERN, WREN,
};
use popperpad_core::{object, Json};

/// Who, what they owe me, what I owe them, how much of their promises I take and what share of my time they may have,
/// when they were last here, what they kept and missed.
type Terms = (u32, u32, u32, u32, u64, u32, u32);

fn friend(who: Json, terms: Terms) -> Json {
    let (owes_me, i_owe, limit, share, seen, kept, missed) = terms;
    let why = vec![
        format!(
            "{} owes you {owes_me} units of computer time.",
            text(&who, "name")
        ),
        format!("{owes_me} were promised for work you did."),
    ];
    let why = if owes_me == 0 { Vec::new() } else { why };
    let own = object! {
        "owes_me" => owes_me, "i_owe" => i_owe,
        "trust" => object! {"limit" => limit, "share" => share, "line" => limit.min(kept * 20)},
        "room" => limit.min(kept * 20).saturating_sub(owes_me),
        "last_seen" => seen, "kept" => kept, "missed" => missed, "friend" => true, "why" => why,
    };
    with(who, own)
}

fn order(name: &str, from: Bird, to: Option<Bird>, title: &str, text: &str, own: Json) -> Json {
    let both = object! {
        "ref" => name, "from" => from, "to" => to, "title" => title, "text" => text, "mine" => from == ME,
        "to_me" => to == Some(ME), "family" => "sample", "covered" => true, "outcome" => Json::Null,
        "keep" => Json::Null, "issuer" => from, "room" => if from == ANA { 400 } else { 0 },
    };
    with(both, own)
}

impl Scene {
    pub fn swaps(&self) -> Json {
        if self.state == "alone" || self.fresh() {
            let none = Vec::<Json>::new;
            return object! {
                "people" => none(), "offers" => self.offers.clone(), "orders" => none(), "circles" => none(),
                "shelf" => none(),
            };
        }
        let now = now();
        let mut people = vec![
            friend(ANA.into(), (340, 0, 500, 25, now - 40, 12, 0)),
            friend(SAM.into(), (0, 120, 300, 25, now - 600, 4, 0)),
            friend(HERON.into(), (1_000, 0, 2_000, 50, now - 20, 61, 0)),
            friend(CURLEW.into(), (90, 90, 200, 25, now - 7 * HOUR, 31, 1)),
            friend(TEAL.into(), (60, 0, 60, 10, now - 6 * DAY, 3, 4)),
        ];
        if self.state == "hostile" {
            people.insert(0, friend(hostile_bird(5, 12), (5, 0, 10, 10, now, 0, 0)));
        }
        people.extend(self.friends.iter().cloned());
        let offer = |name: &str, who: Bird, what: &str, text: &str, units: u32, days: u64| {
            object! {
                "ref" => name, "who" => who, "what" => what, "text" => text, "units" => units,
                "until" => now + days * DAY, "mine" => who == ME,
            }
        };
        let mut offers = vec![
            offer(
                "of1",
                CURLEW,
                "computer",
                "I can lend a quiet desktop from 20:00 to 08:00.",
                4_000,
                9,
            ),
            offer(
                "of2",
                SAM,
                "checking",
                "Happy to read proofs about graphs on Sundays.",
                0,
                20,
            ),
            offer(
                "of3",
                ME,
                "space",
                "2 GB of space for files that should not get lost.",
                200,
                30,
            ),
        ];
        offers.extend(self.offers.iter().cloned());
        let terms = |units: u32, price: u32, pay: &str, due: u64, state: &str| {
            object! {"units" => units, "price" => price, "pay_text" => pay, "due" => due, "state" => state}
        };
        let route = "[0,3,5,8,7,4,6,2,1]";
        let outcome = object! {
            "by" => CURLEW, "at" => now - DAY, "text" => format!("{route}\n"),
            "picture" => object! {"kind" => "text", "text" => route},
        };
        let orders = vec![
            order(
                "or1",
                SAM,
                None,
                "Is 1,000,003 prime?",
                "For a talk on Thursday. Please show the reason, not only yes or no.",
                terms(1, 0, "thanks", now + 2 * DAY, "asked"),
            ),
            order(
                "or2",
                ANA,
                Some(ME),
                "Colour a map of 48 regions with 4 colours",
                "The borders are in the file. Neighbours must differ.",
                terms(
                    48,
                    48,
                    "a promise of 48 units from Ana",
                    now + 5 * HOUR,
                    "asked",
                ),
            ),
            order(
                "or6",
                ANA,
                Some(ME),
                "Keep a file for them: Choir recordings",
                "",
                with(
                    terms(
                        10,
                        10,
                        "a promise of 10 units a day from Ana",
                        now + DAY,
                        "asked",
                    ),
                    object! {"keep" => object! {"size" => 41_000_000, "every" => DAY, "times" => 30}},
                ),
            ),
            order(
                "or3",
                ME,
                Some(HERON),
                "Check my list of 200 rulers",
                "",
                terms(
                    200,
                    200,
                    "200 of the units Quiet Heron owes you",
                    now + 26 * HOUR,
                    "asked",
                ),
            ),
            order(
                "or5",
                CURLEW,
                Some(ME),
                "Find the 2,000th prime",
                "",
                terms(
                    20,
                    20,
                    "20 of the units you owe them",
                    now + 9 * HOUR,
                    "taken",
                ),
            ),
            order(
                "or4",
                ME,
                Some(CURLEW),
                "Shortest route between 9 towns",
                "",
                with(
                    terms(9, 9, "a promise of 9 units from you", now - DAY, "done"),
                    object! {"outcome" => outcome},
                ),
            ),
            // A stranger asks, and pays with more promises of a friend than this computer accepts.
            order(
                "or7",
                TERN,
                Some(ME),
                "Sort 12 values with fewer than 40 comparisons",
                "",
                with(
                    terms(
                        160,
                        160,
                        "160 of the units Patient Curlew owes them",
                        now + 2 * DAY,
                        "asked",
                    ),
                    object! {"issuer" => CURLEW, "room" => 110},
                ),
            ),
        ];
        let edge = |from: Bird, to: Bird| object! {"from" => from, "to" => to, "issuer" => from, "amount" => 120};
        let circle = object! {
            "ref" => "ci1", "closer" => HERON, "until" => now + 2 * DAY, "state" => "proposed",
            "agreed" => vec![ANA.id(), HERON.id()], "need_me" => true,
            "edges" => vec![edge(ME, SAM), edge(SAM, HERON), edge(HERON, ANA), edge(ANA, ME)],
        };
        let kept = |name: &str, title: &str, size: u32, owner: Bird, keeper: Bird, own: Json| {
            let both = object! {
                "ref" => name, "name" => title, "size" => size, "owner" => owner, "keeper" => keeper,
                "mine" => owner == ME,
            };
            with(both, own)
        };
        let checks = |passed: u32, missed: u32, next: u64, until: u64, price: u32| {
            object! {
                "here" => true, "state" => "kept", "passed" => passed, "missed" => missed, "unseen" => 0, "gone" => false,
                "next_check" => next, "until" => until, "price" => price,
            }
        };
        let shelf = vec![
            kept(
                "sh1",
                "Thesis figures",
                48_200_000,
                ME,
                ANA,
                checks(11, 0, now + 3 * HOUR, now + 40 * DAY, 20),
            ),
            kept(
                "sh2",
                "Bird counts 1998 to 2020",
                310_000_000,
                ANA,
                ME,
                checks(8, 1, now + 9 * HOUR, now + 12 * DAY, 40),
            ),
            kept(
                "sh3",
                "Letters",
                1_200_000,
                ME,
                SAM,
                with(
                    checks(0, 0, now + DAY, now + 30 * DAY, 5),
                    object! {"state" => "asked"},
                ),
            ),
            // Its keeper says that two answers are there, and nobody has got them.
            kept(
                "sh4",
                "Song sheets",
                900_000,
                ME,
                HERON,
                with(
                    checks(3, 0, now + DAY, now + 9 * DAY, 5),
                    object! {"unseen" => 2},
                ),
            ),
            kept(
                "sh5",
                "Old maps",
                2_400_000,
                SAM,
                ME,
                with(
                    checks(7, 0, now - DAY, now - DAY, 5),
                    object! {"here" => false, "gone" => true, "state" => "done"},
                ),
            ),
        ];
        object! {
            "people" => people, "offers" => offers, "orders" => orders, "circles" => vec![circle], "shelf" => shelf,
            "hidden" => 1,
        }
    }

    pub fn people(&self) -> Vec<Json> {
        let now = now();
        let mut people = Vec::new();
        if self.state != "alone" && !self.fresh() {
            people.extend((0..).zip(FLOCK).map(|(at, who)| {
                let own = object! {
                    "friend" => [ANA, SAM, HERON].contains(&who), "last_seen" => now - 60 * at, "vouched" => who == ANA,
                    "broken" => who == WREN,
                };
                with(who.into(), own)
            }));
        }
        people.extend(self.friends.iter().cloned());
        people
    }

    pub fn meeting(&self) -> Json {
        let relay = |address: &String| {
            object! {"address" => address, "chosen" => true, "seen" => now() - 20, "fails" => 0}
        };
        let here = self.meets_here.then_some("http://192.0.2.10:4747");
        object! {"here" => here, "relays" => self.relays.iter().map(relay).collect::<Vec<_>>()}
    }

    pub fn meet(&mut self, what: &[&str], body: &Json) -> Result<Json, Refuse> {
        match what {
            ["invite"] => {
                let link = "popperpad://join/198.51.100.7:47475/8f3c-otter-lantern-2k9d";
                Ok(object! {"link" => link, "until" => now() + 2 * DAY})
            }
            ["meet"] => {
                self.meets_here = body.get("on").is_some_and(Json::is_truthy);
                Ok(done(if self.meets_here {
                    "Open. People on the same network can meet here as long as PopperPad runs."
                } else {
                    "Closed. Others can't meet here any more."
                }))
            }
            ["relay"] if body.get("drop").is_some() => {
                self.relays.retain(|address| address != text(body, "drop"));
                Ok(done("Taken off the list."))
            }
            ["relay"] => match text(body, "address").trim_start_matches("http://") {
                address if address.contains(':') => {
                    self.relays.push(format!("http://{address}"));
                    Ok(done("Saved. This computer now meets others there."))
                }
                _ => {
                    let say = "That doesn't look like an address. It should be like lake.example:4747.";
                    Err(refuse(say, None, "address", 400))
                }
            },
            ["accept"] if !text(body, "link").starts_with("popperpad://join/") => Err(refuse(
                "That isn't a PopperPad invitation. Copy the whole link, from popperpad:// to the end.",
                None,
                "link",
                400,
            )),
            ["accept"] => {
                let joined = !body.get("look").is_some_and(Json::is_truthy);
                if joined {
                    let laptop = bird("Sam's laptop", 1, 150);
                    self.friends.push(friend(laptop.into(), (0, 0, 0, 0, now(), 0, 0)));
                }
                Ok(object! {"who" => SAM, "joined" => joined})
            }
            [_, "vouch"] => Ok(done("Done. They share your seat until they earn their own.")),
            _ => Err(nothing_here()),
        }
    }

    pub fn swap(&mut self, what: &str, body: &Json) -> Result<Json, Refuse> {
        Ok(done(match what {
            "offer" => {
                let name = format!("o{}", self.offers.len());
                let usual = object! {"what" => "other", "text" => "", "units" => 0, "until" => now() + 7 * DAY};
                let own = object! {"ref" => name, "who" => ME, "mine" => true};
                self.offers.push(with(with(usual, body.clone()), own));
                "Your offer is up."
            }
            "order" => "Asked. We'll tell you when somebody answers.",
            "answer" if body.get("no").is_some_and(Json::is_truthy) => {
                "They know, and can ask somebody else."
            }
            "answer"
                if text(body, "order") == "or7"
                    && !body.get("first").is_some_and(Json::is_truthy) =>
            {
                let say = "This pays with 160 units that Patient Curlew promised, and you accept 110 more of them.";
                return Err(refuse(say, None, "first", 409));
            }
            "answer" if body.get("auto").is_some_and(Json::is_truthy) => "Your computer is on it.",
            "answer" => {
                let regions = body
                    .get("answer")
                    .and_then(Json::as_array)
                    .map_or(0, <[Json]>::len);
                if text(body, "order") == "or2" && regions != 48 {
                    let say = format!(
                        "That doesn't pass the check here: {regions} colours for 48 regions. Nothing was sent."
                    );
                    return Err(refuse(&say, None, "wrong", 400));
                }
                "It passed the check here, and it's sent."
            }
            "give" => "Given.",
            "trust" => "Saved.",
            "circle" => "Agreed. It closes when everyone has.",
            "keep" if !text(body, "path").starts_with('/') => {
                let say = "We can't use that file: it isn't there or can't be read.";
                return Err(refuse(say, None, "file", 400));
            }
            "keep" => "Asked. Keep your own copy until they have shown it once.",
            _ => return Err(nothing_here()),
        }))
    }
}
