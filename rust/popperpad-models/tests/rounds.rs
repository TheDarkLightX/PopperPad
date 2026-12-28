//! The games about sealed answers and dealt work, acted out with signed lines. After every way to play them, the real
//! rules have to say what the game says: whether somebody is owed the reward, and whether there is proof.

#[path = "../../popperpad-commons/tests/common/mod.rs"]
mod common;
mod table;

use common::games::{answer, ask, dealt, field, open_all, relay, seal, sweep, Sealed};
use popperpad_commons::pages::{Basis, First, Lock, Scored, Settle, Void};
use popperpad_commons::replay::Broke;
use popperpad_commons::rounds::Shown;
use popperpad_commons::{object, Ref};
use popperpad_models::arena::paths;
use popperpad_models::sealed::{self, Move, State, FIELD, RELAY};
use popperpad_models::work::{self, Pay, Work};
use table::{resting_on, Old, Table};

/// Witnesses, and how many of them are honest: three groups with most of them, one with half, one with fewer.
const GROUPS: [(u8, u8); 5] = [(1, 1), (3, 2), (5, 3), (4, 2), (3, 1)];
/// More moves than any of these games lasts.
const LONGEST: usize = 40;

struct Play {
    table: Table,
    model: sealed::Sealed,
    sealed: Sealed,
    /// The honest feeds before their owners saw the seal, the lock and the answer.
    before_seal: Old,
    before_lock: Old,
    before_answer: Old,
    /// The bad witnesses never show their value for the draw.
    kept_back: bool,
}

impl Play {
    fn new(model: sealed::Sealed, path: &[Move]) -> Self {
        let setup = if model.drawn.is_some() {
            field()
        } else {
            relay()
        };
        let rounds = u64::from(model.spare) + 1;
        let table = Table::new(setup, model.named, model.honest, rounds);
        Self {
            table,
            model,
            sealed: Sealed::new(),
            before_seal: Old::new(),
            before_lock: Old::new(),
            before_answer: Old::new(),
            kept_back: path.contains(&Move::KeepADrawBack),
        }
    }

    fn lock_round(&mut self) {
        let table = &mut self.table;
        table.world.now = table.span().close;
        table.check_in(&table.everybody());
        assert_eq!(table.host(), [format!("lock {}", table.n)]);
        self.before_lock = table.heads(&table.good);
    }

    /// The honest witnesses do all they should while the lock is out, and so many bad ones play along.
    fn show_lock(&mut self, lent: u8) {
        let span = self.table.span();
        let table = &mut self.table;
        let (good, bad) = (table.good.clone(), table.bad.clone());
        let lent = &bad[..lent.into()];
        table.world.now = span.close + 1;
        table.stamp(&good);
        table.stamp(lent);
        table.drop(&good);
        table.drop(if self.kept_back { lent } else { &bad });
        table.world.now = span.shown;
        table.stamp(&good);
        table.stamp(lent);
        table.world.now = span.drop;
        self.before_answer = table.heads(&good);
    }

    /// The real program of the host settles.
    fn settle(&mut self) {
        let table = &mut self.table;
        table.world.now = table.span().due;
        table.check_in(&table.everybody());
        assert_eq!(table.host(), [format!("settle {}", table.n)]);
    }

    /// The lock came too late. If there is another round, the same answers are locked in again.
    fn put_off(&mut self) {
        self.settle();
        let read = self.table.read();
        assert_eq!(read.faults.last().unwrap().what, Broke::LateLock);
        if self.table.n + 1 < self.table.game.clock.rounds {
            self.table.n += 1;
            self.lock_round();
        }
    }

    /// Old copies of all but the first few honest and bad witnesses. The last line of a bad one is from after the
    /// deadline, so its old copy lacks just that.
    fn quote(&self, honest: usize, others: usize, before: &Old) -> Old {
        let good = before.iter().skip(honest).copied();
        let bad = self.table.heads(&self.table.bad);
        let bad = bad.into_iter().skip(others);
        good.chain(bad.map(|(name, last)| (name, last.saturating_sub(1))))
            .collect()
    }

    /// Lock in nothing, and quote these copies.
    fn lock_nothing(&mut self, old: &Old) {
        let facts = self.table.without(old, &[]);
        let pledges = facts.pledges.iter();
        let page = Lock {
            game: self.table.game.id,
            round: self.table.n,
            seals: Vec::new(),
            pledges: pledges
                .map(|(who, lines)| (*who, lines[0].mark.id))
                .collect(),
            basis: Basis {
                upto: facts.everything().upto,
                ..Basis::default()
            },
        };
        self.table.publish("lock", &First::Lock(page).json());
    }

    /// A settlement that pays nobody, and quotes these copies.
    fn settle_nothing(&mut self, void: Option<Void>, old: &Old) {
        let page = Scored {
            game: self.table.game.id,
            round: self.table.n,
            void,
            drops: Vec::new(),
            struck: Vec::new(),
            seed: None,
            scores: Vec::new(),
            missed: Vec::new(),
            missing: Vec::new(),
            paid: Vec::new(),
            record: 0,
            upto: self.table.without(old, &[]).everything().upto,
        };
        self.table.publish("settle", &Settle::Scored(page).json());
    }

    /// Settle by the rules, as if the answer had never been opened, and quote these copies.
    fn deny(&mut self, old: &Old) {
        let hide = self.table.lines(&["ana"], "open");
        let facts = self.table.without(old, &hide);
        let best = self.table.would(&facts);
        // With too few witnesses the program has nothing to say. Then the lie is made from all of them.
        let page = best.or_else(|| self.table.would(&self.table.without(&Old::new(), &hide)));
        let page = Settle::read(&Table::page_of(&page.expect("a settlement"))).unwrap();
        assert!(page.paid().is_empty());
        let page = resting_on(page, facts.everything().upto);
        self.table.publish("settle", &page.json());
    }

    fn act(&mut self, step: Move) {
        let span = self.table.span();
        let good = self.table.good.clone();
        let most = usize::from(self.model.most());
        // So many honest witnesses have to be quoted as well, or everybody sees that it was too early.
        let needed = most.saturating_sub(self.table.bad.len());
        match step {
            Move::SealIt => {
                self.table.world.now = span.start + 5;
                self.before_seal = self.table.heads(&good);
                let game = self.table.game.clone();
                self.sealed = seal(&mut self.table.world, &game, 0, &[("ana", 8)]);
                self.table.stamp(&good);
            }
            Move::LockItIn => self.lock_round(),
            Move::LeaveItOut | Move::LeaveItOutAfterStampingIt => {
                if step == Move::LeaveItOutAfterStampingIt {
                    self.table.stamp(&["host"]);
                }
                self.table.world.now = span.close;
                self.table.check_in(&self.table.everybody());
                let old = self.quote(needed, self.table.bad.len(), &self.before_seal);
                self.lock_nothing(&old);
            }
            Move::LockBeforeMostWitnessesWrote => {
                self.table.world.now = span.close;
                self.lock_nothing(&Old::new());
            }
            Move::ShowTheLock => self.show_lock(self.model.lent()),
            Move::ShowTheLockToTheHonestOnly => {
                self.show_lock(0);
                self.put_off();
            }
            Move::ShowTheLockTooLate => {
                self.table.world.now = span.drop;
                self.table.stamp(&good);
                self.put_off();
            }
            Move::Open => {
                // Her program opens only if the lock holds and a draw is certain to count.
                let table = &mut self.table;
                let (facts, (line, page)) = (table.world.facts(&table.game), table.lock());
                assert_eq!(
                    facts.shown(&line, span.shown, &facts.everything()),
                    Shown::InTime
                );
                let history = table.read().history;
                let safe = || facts.draw_safe(&history, table.n, &page.pledges);
                assert!(!table.game.drawn() || safe());
                let game = table.game.clone();
                open_all(&mut table.world, &game, table.n, &self.sealed);
                table.stamp(&good);
            }
            Move::AlreadyOpen => {}
            Move::Settle => self.settle(),
            Move::SettleBeforeTime => {
                self.table.world.now = span.due;
                self.settle_nothing(None, &Old::new());
            }
            Move::Deny { honest, others } => {
                self.table.world.now = span.due;
                self.table.check_in(&self.table.everybody());
                self.deny(&self.quote(honest.into(), others.into(), &self.before_answer));
            }
            Move::HideAStampOnTheLock => {
                self.table.world.now = span.due;
                self.table.check_in(&self.table.everybody());
                let old = self.quote(needed, self.table.bad.len(), &self.before_lock);
                self.settle_nothing(Some(Void::Lock), &old);
            }
            Move::PayACopier => {
                self.table.world.now = span.due;
                self.table.check_in(&self.table.everybody());
                let table = &mut self.table;
                let right = table
                    .would(&table.world.facts(&table.game))
                    .expect("a settlement");
                let (ana, cam) = (table.world.id("ana"), table.world.id("cam"));
                let Settle::Scored(mut page) = Settle::read(&Table::page_of(&right)).unwrap()
                else {
                    panic!("not a sealed game")
                };
                assert_eq!(page.paid[0].0, ana);
                (page.paid[0].0, page.scores[0].0) = (cam, cam);
                table.publish("settle", &Settle::Scored(page).json());
            }
            Move::Vanish => {
                self.table.world.now = span.due;
                self.table.check_in(&good);
            }
            Move::KeepADrawBack => {
                self.settle();
                let read = self.table.read();
                let struck = read
                    .faults
                    .iter()
                    .filter(|fault| fault.what == Broke::NoDraw);
                let silent = self.table.bad.len() - usize::from(self.model.lent());
                assert_eq!(struck.count(), silent);
            }
        }
    }

    /// The real rules and the model say the same about the end.
    fn compare(&self, end: &State, path: &[Move]) {
        let (proof, owed) = (self.table.proof(), self.table.owed("ana"));
        let what = format!("{:?} {path:?} {:?}", self.model, self.table.read().faults);
        assert_eq!(proof, end.proof, "{what}");
        assert_eq!(end.public && !owed && !proof, end.lost(), "{what}");
        if !proof {
            assert_eq!(owed, end.entitled, "{what}");
        }
    }
}

#[test]
fn a_sealed_answer_ends_as_the_model_says() {
    let mut count = 0;
    for (named, honest) in GROUPS {
        for game in [RELAY, FIELD] {
            let model = sealed::Sealed {
                named,
                honest,
                ..game
            };
            paths(&model, LONGEST, |path, end| {
                let mut play = Play::new(model, path);
                path.iter().for_each(|step| play.act(*step));
                play.compare(end, path);
                count += 1;
            });
        }
    }
    println!("{count} ways");
}

/// Ana's program is part of a level field. The host reads her answer and then says that the lock was not clear, by
/// quoting one witness from before it stamped the lock.
#[test]
fn a_level_field_cannot_be_called_off_after_reading_the_answers() {
    let path = [
        Move::SealIt,
        Move::LockItIn,
        Move::ShowTheLock,
        Move::Open,
        Move::HideAStampOnTheLock,
    ];
    let mut play = Play::new(FIELD, &path);
    path.iter().for_each(|step| play.act(*step));
    let read = play.table.read();
    assert!(read.halted);
    assert_eq!(read.faults[0].what, Broke::TooSoon);
    // And the lines alone still give her the reward.
    assert!(play.table.owed("ana"));
}

// --- dealt work ----------------------------------------------------------------------------------------------------

fn work_ends(game: work::Paid, path: &[Pay]) -> (bool, bool) {
    let mut table = Table::new(sweep(), game.0.named, game.0.honest, 2);
    let (good, terms) = (table.good.clone(), table.game.clone());
    let span = table.span();
    table.world.now = span.start - 10;
    ask(&mut table.world, &terms, 0, &[("ana", 1)]);
    table.stamp(&["host"]);
    table.stamp(&good);
    table.world.now = span.start;
    table.check_in(&table.everybody());
    assert_eq!(table.host(), ["deal 0"]);
    let shard = dealt(&table.world, &terms, 0)["ana"][0];
    let mut before = Old::new();
    for step in path {
        if *step == Pay::HandIn {
            table.world.now = span.start + 40;
            before = table.heads(&good);
            let right = object! {"shard" => shard, "score" => 3};
            answer(&mut table.world, &terms, 0, "ana", shard, &right);
            table.stamp(&good);
            continue;
        }
        table.world.now = span.due;
        let hide: Vec<Ref> = table.lines(&["ana"], "result");
        match step {
            Pay::HandIn => unreachable!("done above"),
            Pay::Vanish => table.check_in(&good),
            Pay::SettleBeforeTime => {
                let upto = table.known(&Old::new(), &[]).everything().upto;
                table.world.now = span.due - 1;
                let page = popperpad_commons::pages::Paid {
                    game: terms.id,
                    round: 0,
                    results: Vec::new(),
                    missed: Vec::new(),
                    missing: Vec::new(),
                    paid: Vec::new(),
                    upto,
                };
                table.world.now = span.due;
                table.publish("settle", &Settle::Paid(page).json());
            }
            Pay::Settle | Pay::SayItIsWrong => {
                // Without a witness only the host can say that the work came in time.
                table.world.now = span.due - 1;
                table.stamp(&["host"]);
                table.world.now = span.due;
                table.check_in(&table.everybody());
                let due = table
                    .would(&table.world.facts(&terms))
                    .expect("a settlement");
                let Settle::Paid(mut page) = Settle::read(&Table::page_of(&due)).unwrap() else {
                    panic!("not dealt work")
                };
                if *step == Pay::SayItIsWrong {
                    let row = page.results.remove(0);
                    page.missed.push((row.0, row.2));
                    page.paid.clear();
                }
                table.publish("settle", &Settle::Paid(page).json());
            }
            Pay::SayItNeverCame | Pay::SayItNeverCameAfterStampingIt => {
                if *step == Pay::SayItNeverCameAfterStampingIt {
                    table.world.now = span.due - 1;
                    table.stamp(&["host"]);
                    table.world.now = span.due;
                }
                table.check_in(&table.everybody());
                let needed = usize::from(game.0.most()).saturating_sub(table.bad.len());
                let old: Old = before.iter().skip(needed).copied().collect();
                let due = table
                    .would(&table.without(&old, &hide))
                    .expect("a settlement");
                table.publish("settle", &Table::page_of(&due));
            }
        }
    }
    (table.owed("ana"), table.proof())
}

#[test]
fn dealt_work_ends_as_the_model_says() {
    for (named, honest) in GROUPS.into_iter().chain([(0, 0)]) {
        let game = work::Paid(sealed::Sealed {
            named,
            honest,
            ..RELAY
        });
        paths(&game, LONGEST, |path, end| {
            let (owed, proof) = work_ends(game, path);
            let Work::Over {
                entitled,
                proof: wanted,
            } = *end
            else {
                panic!("the game is not over")
            };
            assert_eq!(proof, wanted, "{game:?} {path:?}");
            assert_eq!(!owed && !proof, work::unpaid(end), "{game:?} {path:?}");
            if !proof {
                assert_eq!(owed, entitled, "{game:?} {path:?}");
            }
        });
    }
}
