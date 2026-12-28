//! The games about swaps, acted out with signed lines. After every way to play them, the real ledger has to say what
//! the game says.

#[path = "../../popperpad-commons/tests/common/mod.rs"]
mod common;
#[path = "../../popperpad-commons/tests/swaps/mod.rs"]
mod swaps;

use common::world::World;
use popperpad_commons::credit::{Broke, Closing, Ledger, State};
use popperpad_commons::{object, Entry, Json, Ref};
use popperpad_models::arena::{paths, Arena, Game};
use popperpad_models::{circle, keep, swap};
use std::sync::Arc;
use swaps::{ask, keep_file, Ask, Kept, EVERY};

/// More moves than any of these games lasts.
const LONGEST: usize = 40;
const PRICE: u64 = 5;

/// The states a game goes through, and the move that led to each. No move leads to the start.
type Story<G> = Vec<(Option<<G as Game>::Move>, <G as Game>::State)>;

/// Every path of a game.
fn stories<G: Game>(game: &G) -> Vec<Story<G>> {
    let mut out = Vec::new();
    paths(game, LONGEST, |path, end| {
        assert!(path.len() < LONGEST, "this game does not end");
        let mut story = vec![(None, game.start())];
        for step in path {
            let (_, moves) = game.moves(&story.last().unwrap().1);
            let same =
                |(other, _): &&(G::Move, G::State)| format!("{other:?}") == format!("{step:?}");
            let (step, state) = moves.iter().find(same).unwrap().clone();
            story.push((Some(step), state));
        }
        assert_eq!(story.last().unwrap().1, *end);
        out.push(story);
    });
    out
}

/// `who` writes another line under the number of one that is already out: the start of a second story.
fn contradict(world: &mut World, who: &str, line: Ref) -> Arc<Entry> {
    let now = world.now;
    let person = world.person(who);
    let at = person.feed.iter().position(|said| said.id == line).unwrap();
    let later = person.feed.split_off(at);
    world.now = later[0].at;
    world.say(who, "note", object! {"text" => "I never said that."});
    world.now = now;
    let person = world.person(who);
    let other = person.feed.pop().unwrap();
    person.feed.extend(later);
    Arc::new(other)
}

fn book(world: &World, more: &[Arc<Entry>]) -> Ledger {
    let mut lines = world.all();
    lines.extend_from_slice(more);
    world.book_of(lines)
}

// --- the helper ----------------------------------------------------------------------------------------------------

/// Ana asks, and Ben is the honest helper. Eva is the one who issued the promises that Ana holds.
#[test]
fn a_helper_is_paid_or_has_proof() {
    let game = swap::Helper(None);
    let stories = stories(&game);
    assert_eq!(stories.len(), 16);
    for story in stories {
        let mut world = World::new();
        let [ana, ben, eva] = ["ana", "ben", "eva"].map(|name| world.id(name));
        let given = world.give("eva", "ana", "eva", PRICE);
        let (mut order, mut two) = (given, Vec::new());
        let mut issuer = ana;
        for (step, state) in &story {
            world.now += 1;
            match step {
                None | Some(swap::Move::Wait | swap::Move::Work | swap::Move::SayNothing) => {}
                Some(swap::Move::Offer(backing)) => {
                    let (paid_with, by) = match backing {
                        swap::Backing::Own => (None, ana),
                        swap::Backing::Held => (Some("eva"), eva),
                        // Dan has never promised her anything.
                        swap::Backing::Short => (Some("dan"), world.id("dan")),
                    };
                    let ask = Ask {
                        paid_with,
                        ..ask("ben", PRICE)
                    };
                    (order, issuer) = (world.order("ana", ask), by);
                    let covered = book(&world, &two).deals[&order].covered;
                    assert_eq!(covered, *backing != swap::Backing::Short, "{story:?}");
                }
                Some(swap::Move::Decline) => {
                    world.reply("ben", order, None);
                }
                Some(swap::Move::KeepTheAnswer) => {}
                Some(swap::Move::Deliver) => {
                    world.reply("ben", order, Some(6));
                }
                Some(swap::Move::SpendThemAgain) => {
                    world.give("ana", "dan", "eva", PRICE);
                }
                Some(swap::Move::HandInTheSameAnswerAsAFriend) => {
                    world.reply("dan", order, Some(6));
                }
                Some(swap::Move::TellTwoStories) => {
                    two.push(contradict(&mut world, "ana", order));
                }
                Some(swap::Move::TheIssuerTellsTwoStories) => {
                    two.push(contradict(&mut world, "eva", given));
                }
                Some(swap::Move::Approve | swap::Move::Refuse) => unreachable!("not in this game"),
            }
            let book = book(&world, &two);
            let faults: Vec<Broke> = book.faults.iter().map(|fault| fault.what).collect();
            let wanted: &[Broke] = if state.proof {
                &[Broke::TwoStories]
            } else {
                &[]
            };
            assert_eq!(faults, wanted, "{story:?}");
            if state.phase == swap::Phase::Over {
                let earned = book.owes(issuer, ben);
                assert_eq!(earned, if state.entitled { PRICE } else { 0 }, "{story:?}");
                assert!(!swap::lost(state), "{story:?}");
            }
        }
    }
}

// --- the one who asks ----------------------------------------------------------------------------------------------

#[test]
fn the_one_who_asks_pays_for_right_answers_only() {
    let game = swap::Asker(None);
    let stories = stories(&game);
    assert_eq!(stories.len(), 123);
    for story in stories {
        let mut world = World::new();
        let [ana, ben, eva] = ["ana", "ben", "eva"].map(|name| world.id(name));
        world.give("eva", "ana", "eva", PRICE);
        let ask = Ask {
            paid_with: Some("eva"),
            ..ask("ben", PRICE)
        };
        let (order, due) = (world.order("ana", ask.clone()), world.now + ask.within);
        for (step, _) in &story {
            let Some(step) = step else { continue };
            world.now += 1;
            match step {
                swap::Answer::LetTheDeadlinePass => world.now = due,
                swap::Answer::Wrong => {
                    world.reply("ben", order, Some(7));
                }
                swap::Answer::BySomebodyElse => {
                    world.reply("dan", order, Some(6));
                }
                swap::Answer::Right | swap::Answer::RightWithALateDate => {
                    world.reply("ben", order, Some(6));
                }
                swap::Answer::RightWithAnEarlyDate => {
                    let now = std::mem::replace(&mut world.now, due - 1);
                    world.reply("ben", order, Some(6));
                    world.now = now;
                }
                swap::Answer::NameItWithoutBytes => {
                    let nowhere = Ref::of(b"bytes that nobody ever sees");
                    let body =
                        object! {"order" => order, "answer" => nowhere, "window" => Json::Null};
                    world.say("ben", "deliver", body);
                }
                swap::Answer::SayNo => {
                    world.reply("ben", order, None);
                }
                swap::Answer::WriteOn => world.note(&["ben"]),
                swap::Answer::Stop => {}
            }
        }
        let (book, end) = (world.book(), story.last().unwrap().1);
        let wanted = match end.outcome {
            swap::Outcome::Right => State::Done,
            swap::Outcome::Refused => State::Refused,
            swap::Outcome::Named => State::Waiting,
            swap::Outcome::Open if end.past => State::Missed,
            swap::Outcome::Open => State::Open,
        };
        assert_eq!(book.deals[&order].state, wanted, "{story:?}");
        let charged = if game.charged(&end) { PRICE } else { 0 };
        assert_eq!(book.owes(eva, ben), charged, "{story:?}");
        let held = if swap::held_back(&end) { PRICE } else { 0 };
        assert_eq!(book.reserved(ana, eva), held, "{story:?}");
    }
}

// --- a circle ------------------------------------------------------------------------------------------------------

fn ending(state: Closing) -> Option<circle::Ending> {
    match state {
        Closing::Open => None,
        Closing::Done => Some(circle::Ending::Cleared),
        Closing::Off => Some(circle::Ending::Off),
    }
}

/// Two people owe each other. Ana proposed to cancel it, so Lou's yes is the one that is missing, and Cleo closes.
struct Room {
    world: World,
    circle: Ref,
    until: u64,
    /// Lines that Ana has not seen, or that stand under a number she knows another line for.
    hidden: Vec<Ref>,
    more: Vec<Arc<Entry>>,
}

impl Room {
    fn new() -> Self {
        let mut world = World::new();
        world.give("ana", "lou", "ana", PRICE);
        world.give("lou", "ana", "lou", PRICE);
        let until = world.now + 50;
        let debts = [("ana", "lou", PRICE), ("lou", "ana", PRICE)];
        let circle = world.circle("ana", &debts, "cleo", until);
        world.now += 1;
        Self {
            world,
            circle,
            until,
            hidden: Vec::new(),
            more: Vec::new(),
        }
    }

    /// What Ana takes the ending to be, from the lines she has.
    fn ana(&self) -> Option<circle::Ending> {
        let mut lines = self.world.all();
        lines.retain(|line| !self.hidden.contains(&line.id));
        let book = self.world.book_of(lines);
        assert!(book.faults.is_empty());
        ending(book.circles[&self.circle].state)
    }

    fn everything(&self) -> Ledger {
        book(&self.world, &self.more)
    }

    fn after_the_date(&mut self, who: &str) {
        let now = std::mem::replace(&mut self.world.now, self.until);
        self.world.note(&[who]);
        self.world.now = now;
    }

    fn act(&mut self, step: circle::Move) {
        let (id, yes) = (self.circle, circle::Ending::Cleared);
        match step {
            circle::Move::LouSignsAndShowsIt | circle::Move::LouSignsWithAnOldDate => {
                self.world.agree("lou", id);
            }
            circle::Move::LouSignsInSecret => {
                let line = self.world.agree("lou", id);
                self.hidden.push(line);
            }
            circle::Move::LouShowsIt => {
                let lou = self.world.person("lou").last().id;
                self.hidden.retain(|line| *line != lou);
            }
            circle::Move::LouWritesOnWithoutSigning => self.after_the_date("lou"),
            circle::Move::CloserSays(ending) => {
                self.world.close("cleo", id, ending == yes);
            }
            circle::Move::CloserSaysYesInSecret => {
                let line = self.world.close("cleo", id, true);
                self.hidden.push(line);
            }
            circle::Move::CloserShowsIt => {
                let cleo = self.world.person("cleo").last().id;
                self.hidden.retain(|line| *line != cleo);
            }
            circle::Move::CloserWritesOn => self.after_the_date("cleo"),
            circle::Move::CloserSaysBothAndTellsAna(ending) => {
                self.world.close("cleo", id, ending == yes);
                let body = object! {"close" => id, "done" => ending != yes};
                let other = self.world.other_story("cleo", "circle", body);
                self.more.push(other);
            }
            circle::Move::NothingMore | circle::Move::TreatItAs(_) => {}
            circle::Move::Wait | circle::Move::TheDatePasses => {
                unreachable!("changes nothing, or is not in this game")
            }
        }
    }
}

#[test]
fn a_circle_ends_the_same_way_for_everybody() {
    for (closer, count) in [(circle::Closer::Anybody, 39), (circle::Closer::Honest, 6)] {
        let game = circle::Circle {
            closer,
            ..circle::CIRCLE
        };
        let stories = stories(&game);
        assert_eq!(stories.len(), count);
        for story in stories {
            let mut room = Room::new();
            for (step, state) in &story {
                if let Some(circle::Move::TreatItAs(ending)) = step {
                    assert_eq!(room.ana(), Some(*ending), "{story:?}");
                }
                step.iter().for_each(|step| room.act(*step));
                if state.over {
                    let book = room.everything();
                    let truth = ending(book.circles[&room.circle].state);
                    let both = state.word == circle::Word::Both;
                    assert_eq!(!book.faults.is_empty(), both, "{story:?}");
                    // An open circle can still end either way, so Ana would have acted too early.
                    if !both {
                        assert_eq!(truth, state.ana, "{story:?}");
                    }
                }
            }
        }
    }
}

// --- a kept file ---------------------------------------------------------------------------------------------------

struct Shelf {
    world: World,
    kept: Kept,
    two: Vec<Arc<Entry>>,
}

impl Shelf {
    fn new() -> Self {
        let mut world = World::new();
        let kept = keep_file(&mut world, PRICE, u64::from(keep::WINDOWS));
        kept.show(&mut world);
        world.now = kept.due;
        Self {
            world,
            kept,
            two: Vec::new(),
        }
    }

    fn start(&self, window: u8) -> u64 {
        self.kept.due + u64::from(window) * EVERY
    }

    fn ask(&mut self, window: u8) {
        self.world.now = self.start(window) + 1;
        self.kept.ask(&mut self.world, window.into());
    }

    fn answer(&mut self, window: u8, raw: Vec<u8>) {
        self.kept.deliver(&mut self.world, Some(window.into()), raw);
    }

    fn right(&self, window: u8) -> Vec<u8> {
        let window = u64::from(window);
        self.kept.answer(&swaps::nonce(window), window)
    }

    fn paid(&self) -> u64 {
        let book = book(&self.world, &self.two);
        assert_eq!(book.faults.is_empty(), self.two.is_empty());
        let deal = book.deals.get(&self.kept.order);
        deal.map_or(0, |deal| deal.paid())
    }
}

/// Ben keeps a file for Ana, who does what she likes.
#[test]
fn a_keeper_is_paid_for_what_was_kept() {
    for (game, count) in [
        (keep::Keeper(None), 60),
        (keep::Keeper(Some(keep::Broken::NeverLooks)), 108),
    ] {
        let stories = stories(&game);
        assert_eq!(stories.len(), count);
        for story in stories {
            let mut shelf = Shelf::new();
            let mut before = game.start();
            for (step, state) in &story {
                let Some(step) = step else { continue };
                let window = before.window;
                match step {
                    keep::Move::Ask => shelf.ask(window),
                    keep::Move::Answer => {
                        let raw = shelf.right(window);
                        shelf.answer(window, raw);
                    }
                    keep::Move::WriteOnWithoutAsking => {
                        shelf.world.now = shelf.start(window + 1);
                        shelf.world.note(&["ana"]);
                    }
                    keep::Move::GoQuiet | keep::Move::StayQuiet => {}
                    keep::Move::GoOn => {
                        // The program of the keeper would have told it to stop.
                        let now = shelf.start(window);
                        let quiet = shelf.world.book().quiet(&shelf.kept.order, now);
                        assert_eq!(quiet.is_some(), before.quiet > 0, "{story:?}");
                    }
                    keep::Move::AskWithOldDates => {
                        for old in window - before.quiet..window {
                            shelf.ask(old);
                        }
                        // Ben has written on, so none of these can be answered in time any more.
                        shelf.world.now = shelf.start(window + 1);
                        shelf.world.note(&["ben"]);
                    }
                    keep::Move::WriteOn => {
                        shelf.world.now = shelf.start(window);
                        shelf.world.note(&["ana"]);
                    }
                    keep::Move::TellTwoStories => {
                        let other = contradict(&mut shelf.world, "ana", shelf.kept.order);
                        shelf.two.push(other);
                    }
                    keep::Move::ConfirmTheAnswer | keep::Move::SayItNeverCame => {
                        unreachable!("not in this game")
                    }
                }
                before = *state;
                assert_eq!(shelf.paid(), u64::from(state.paid), "{story:?}");
            }
        }
    }
}

/// Ana asks in every window, and Ben does what he likes.
#[test]
fn an_owner_never_pays_for_a_question_that_went_unanswered() {
    let stories = stories(&keep::Owner(None));
    assert_eq!(stories.len(), 125);
    for story in stories {
        let mut shelf = Shelf::new();
        let mut window = 0;
        for (step, state) in &story {
            let Some(step) = step else { continue };
            match step {
                keep::Reply::Ask => shelf.ask(window),
                keep::Reply::Right => {
                    let raw = shelf.right(window);
                    shelf.answer(window, raw);
                }
                keep::Reply::Wrong => shelf.answer(window, b"not a piece of any file".to_vec()),
                keep::Reply::Late => {
                    let raw = shelf.right(window);
                    // One whole window after the question it is too late.
                    shelf.world.now += EVERY;
                    shelf.answer(window, raw);
                }
                keep::Reply::Nothing => {}
                keep::Reply::PiecesOfAnotherFile => {
                    // The same pieces, asked for in another window.
                    let raw = shelf.kept.answer(&swaps::nonce(99), window.into());
                    shelf.answer(window, raw);
                }
            }
            assert_eq!(shelf.paid(), u64::from(state.paid), "{story:?}");
            window = state.window;
        }
    }
}

/// The same games lose where a rule is missing, so the paths above do reach what the rule prevents.
#[test]
fn the_broken_variants_lose() {
    for broken in [swap::Broken::Approval, swap::Broken::NotSetAside] {
        assert!(!Arena::never(&swap::Helper(Some(broken)), swap::lost).holds());
    }
}
