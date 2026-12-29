//! Swaps: who owes whom, requests, offers, circles and kept files.

use super::{field, number_of, text_of, thin, unknown, with, Answer, LocalDesk, Refuse};
use crate::safe;
use popperpad_commons::credit::{
    find_circles, Closing, Deal, Ledger, Offer, Order, Ring, State, SHARE,
};
use popperpad_commons::name::{Key, Ref};
use popperpad_commons::rounds::World;
use popperpad_commons::shelf::{self, Keep, MAX_SIZE};
use popperpad_commons::standing::{records, Deeds, Reader};
use popperpad_commons::value::{key, MAX_INT};
use popperpad_commons::{object, Json};
use std::io::Read;

/// Requests by strangers that are shown. Those to me and by me are always there.
const MOST_ASKED: usize = 50;
/// Letters of an answer that the page shows as they are. Anything longer is better looked at as a picture.
const MOST_SHOWN: usize = 2_000;
/// A circle needs everybody's yes, so only people who were here within three days are asked, for two days.
const AWAKE: u64 = 3 * 86_400;
const CIRCLE_LASTS: u64 = 2 * 86_400;
/// Four people is as many as one can expect to be awake in the same two days.
const LONGEST: usize = 4;

/// Offers of one person that are shown.
const OFFERS_EACH: usize = 3;
/// Where the names of files are remembered that others keep.
const KEPT: &str = "kept-name";

impl LocalDesk {
    pub(super) fn swaps(&self) -> Answer {
        let (book, me, now) = (self.engine.book(), self.engine.me(), self.engine.now());
        // A file to keep is a request until I say yes. From then on it stands on the shelf.
        let asks_me = |deal: &&Deal| {
            deal.order.to == Some(me)
                && deal.state == State::Open
                && !self.engine.took(&deal.order.id)
        };
        let orders = book
            .deals
            .values()
            .filter(|deal| deal.order.keep.is_none() || asks_me(deal));
        let (own, others): (Vec<&Deal>, Vec<&Deal>) = orders
            .filter(|deal| {
                now < deal.order.due || deal.order.author == me || deal.order.to == Some(me)
            })
            .partition(|deal| deal.order.author == me || deal.order.to == Some(me));
        // Requests from strangers cost them nothing, so they cannot push anything else out of sight.
        let contacts = self.engine.contacts();
        let (mut own, mut strange): (Vec<&Deal>, Vec<&Deal>) = own.into_iter().partition(|deal| {
            let author = deal.order.author;
            author == me || contacts.contains(&author) || self.engine.took(&deal.order.id)
        });
        let newest = |deal: &&Deal| std::cmp::Reverse((deal.order.at, deal.order.id));
        strange.sort_by_key(newest);
        let mut hidden = thin(&mut strange, OFFERS_EACH, MOST_ASKED, |deal| {
            Some(deal.order.author)
        });
        own.extend(strange);
        // Whoever asks anybody gets the same few places, and people the owner knows are always there.
        let open = |deal: &&Deal| deal.order.to.is_none() && deal.state == State::Open;
        let mut open: Vec<&Deal> = others.into_iter().filter(open).collect();
        open.sort_by_key(newest);
        hidden += thin(&mut open, OFFERS_EACH, MOST_ASKED, |deal| {
            let who = deal.order.author;
            (!contacts.contains(&who) && !self.engine.took(&deal.order.id)).then_some(who)
        });
        let mut orders: Vec<&Deal> = own.into_iter().chain(open).collect();
        orders.sort_by_key(newest);
        let kept = book.deals.values().filter(|deal| deal.order.keep.is_some());
        let kept = kept.filter(|deal| {
            deal.order.author == me
                || (deal.order.to == Some(me) && self.engine.took(&deal.order.id))
        });
        let (offers, more_offers) = self.offers(now)?;
        let (circles, more_circles) = self.circles(&book, now);
        Ok(object! {
            "people" => self.swap_people(&book)?,
            "offers" => offers, "hidden_offers" => more_offers,
            "orders" => orders.into_iter().map(|deal| self.order_json(deal)).collect::<Vec<_>>(),
            "circles" => circles, "hidden_circles" => more_circles, "hidden" => hidden,
            "shelf" => kept.map(|deal| self.shelf_json(deal, now)).collect::<Vec<_>>(),
        })
    }

    /// Everybody I know or have something open with.
    fn swap_people(&self, book: &Ledger) -> Result<Vec<Json>, Refuse> {
        let me = self.engine.me();
        let mut people: Vec<Key> = self.engine.store.known(Some("contact"))?;
        people.extend(book.balances().filter_map(|(issuer, holder, _)| {
            match (issuer == me, holder == me) {
                (true, false) => Some(holder),
                (false, true) => Some(issuer),
                _ => None,
            }
        }));
        people.sort_unstable();
        people.dedup();
        let (friends, seen) = (self.friends()?, self.engine.last_seen());
        let mut rows: Vec<(u64, Json)> = Vec::new();
        let games = self.engine.games();
        let read = games
            .iter()
            .filter_map(|known| known.view.as_deref())
            .map(|view| (&view.facts, &view.game));
        let knows = friends.iter().copied().collect();
        let records = records(&Deeds::of(read, book), &Reader { me, knows: &knows });
        for who in people.into_iter().filter(|who| *who != me) {
            let trust = book.trusts.get(&(me, who));
            let (kept, missed) = records.get(&who).map_or((0, 0), |record| {
                (record.total().kept, record.total().missed)
            });
            let at = seen.get(&who).copied().unwrap_or(0);
            let more = object! {
                "owes_me" => book.owes(who, me), "i_owe" => book.owes(me, who), "last_seen" => at, "kept" => kept,
                "trust" => object! {
                    "limit" => trust.map_or_else(|| book.line(me, who), |trust| trust.limit.min(MAX_INT)),
                    "share" => trust.map_or(SHARE, |trust| trust.share), "line" => book.line(me, who),
                },
                "missed" => missed, "friend" => friends.contains(&who), "room" => book.room(me, who),
                "why" => book.explain(me, who, Some(me), |key| crate::people::name(&self.engine.store, key)),
            };
            rows.push((at, with(self.person(&who), more)));
        }
        rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    }

    /// What people offer, the newest first, and how many offers of strangers are left out.
    fn offers(&self, now: u64) -> Result<(Vec<Json>, usize), Refuse> {
        let (me, contacts) = (self.engine.me(), self.engine.contacts());
        let lines = self.engine.store.of_kind("offer")?;
        let open = lines
            .iter()
            .filter_map(|line| Some((line, Offer::read(line).ok()?)))
            .filter(|(_, offer)| now < offer.until);
        let mut open: Vec<_> = open.collect();
        // What the owner put up comes first, then what people they know offer.
        open.sort_by_key(|(line, _)| (line.feed != me, !contacts.contains(&line.feed)));
        let hidden = thin(&mut open, OFFERS_EACH, MOST_ASKED, |(line, _)| {
            (line.feed != me && !contacts.contains(&line.feed)).then_some(line.feed)
        });
        let rows = open.iter().map(|(line, offer)| {
            object! {
                "ref" => line.id, "who" => self.person(&line.feed), "what" => offer.what.as_str(), "text" => offer.text.as_str(),
                "units" => offer.units, "until" => offer.until, "mine" => line.feed == me,
            }
        });
        Ok((rows.collect(), hidden))
    }

    fn pay_words(&self, order: &Order) -> String {
        let Some(issuer) = order.issuer else {
            return "thanks".into();
        };
        let units = crate::events::grouped(order.price);
        let each = if order.keep.is_some() { " a day" } else { "" };
        let me = self.engine.me();
        let who = if issuer == me {
            "you".to_owned()
        } else {
            crate::people::name(&self.engine.store, &issuer)
        };
        if issuer == order.author {
            format!("a promise of {units} units{each} from {who}")
        } else if order.author == me {
            format!("{units}{each} of the units {who} owes you")
        } else {
            format!("{units}{each} of the units {who} owes them")
        }
    }

    fn order_json(&self, deal: &Deal) -> Json {
        let (order, me, now) = (&deal.order, self.engine.me(), self.engine.now());
        let state = match deal.state {
            State::Done => "done",
            State::Refused => "refused",
            State::Waiting => "answered",
            State::Missed => "late",
            State::Open | State::Running if now >= order.due => "late",
            State::Open | State::Running if self.engine.took(&order.id) => "taken",
            State::Open | State::Running => "asked",
        };
        let family = popperpad_kernels::get(&order.family);
        let title = match (&order.keep, family) {
            (Some(_), _) => format!("Keep a file for them: {}", order.text),
            (None, Some(family)) => family.describe(&order.params, order.shard),
            (None, None) => order.family.clone(),
        };
        let text = if order.keep.is_some() {
            ""
        } else {
            order.text.as_str()
        };
        object! {
            "ref" => order.id, "family" => order.family.as_str(), "from" => self.person(&order.author), "to" => order.to.map(|who| self.person(&who)),
            "issuer" => order.issuer.map(|who| self.person(&who)), "room" => self.engine.room_for(order).min(MAX_INT),
            "title" => title, "text" => text, "units" => order.price, "price" => order.price,
            "pay_text" => self.pay_words(order), "due" => order.due, "state" => state, "mine" => order.author == me,
            "to_me" => order.to == Some(me), "covered" => deal.covered, "outcome" => self.outcome(deal),
            "keep" => order.keep.as_ref().map(|keep| object! {"size" => keep.size, "every" => keep.every, "times" => keep.times}),
        }
    }

    /// The bytes of the answer that held, with who gave it and when.
    pub(super) fn answered(&self, deal: &Deal) -> Option<(Key, u64, std::sync::Arc<[u8]>)> {
        let help = deal.helps.last()?;
        let line = self.engine.store.entry(&help.line).ok().flatten()?;
        let name = popperpad_commons::value::reference(line.body.get("answer")?).ok()?;
        Some((help.by, help.at, self.engine.blob(&name)?))
    }

    /// What came back for a request, for the person who asked and the one who answered.
    fn outcome(&self, deal: &Deal) -> Json {
        let (order, me) = (&deal.order, self.engine.me());
        let family = popperpad_kernels::get(&order.family);
        let (Some(family), Some((by, at, raw))) = (family, self.answered(deal)) else {
            return Json::Null;
        };
        if order.author != me && by != me {
            return Json::Null;
        }
        let answer = popperpad_kernels::read_answer(&raw).unwrap_or(Json::Null);
        object! {
            "by" => self.person(&by), "at" => at,
            "text" => String::from_utf8_lossy(&raw).chars().take(MOST_SHOWN).collect::<String>(),
            "picture" => family.picture(&order.params, order.shard, &answer).unwrap_or(Json::Null),
        }
    }

    fn shelf_json(&self, deal: &Deal, now: u64) -> Json {
        let order = &deal.order;
        let keep = order
            .keep
            .as_ref()
            .expect("only kept files are on the shelf");
        let window = keep.window_at(order.due, now);
        let next = window
            .and_then(|window| keep.span(order.due, window).ok())
            .map_or(order.due, |(_, end)| end);
        object! {
            "ref" => order.id, "name" => self.name_of_file(order), "size" => keep.size, "owner" => self.person(&order.author),
            "keeper" => order.to.map(|who| self.person(&who)), "mine" => order.author == self.engine.me(),
            "state" => match deal.state {
                State::Open | State::Waiting => "asked",
                State::Running => "kept",
                State::Done => "done",
                State::Refused => "refused",
                State::Missed => "late",
            },
            "passed" => deal.paid(), "missed" => deal.lost(), "next_check" => next,
            "until" => order.due + keep.every * keep.times, "price" => order.price,
            "here" => self.engine.kept_file(keep).is_some(),
            // Its time is over, or its owner went quiet, so the space was used for something else.
            "gone" => now >= order.due + (keep.times + 1) * keep.every
                || self.engine.gave_up(&order.id, keep, now).unwrap_or(false),
            // Answers that are only named. Nobody here has seen them.
            "unseen" => deal.windows.values().filter(|state| **state == State::Waiting).count(),
        }
    }

    /// Circles with the owner in them, and how many of strangers are left out. Anybody can propose any circle. One that
    /// waits for the owner's yes is only shown if they are really owed and really owe what it says.
    fn circles(&self, book: &Ledger, now: u64) -> (Vec<Json>, usize) {
        let me = self.engine.me();
        let contacts = self.engine.contacts();
        let real = |ring: &Ring| {
            let mut mine = ring
                .circle
                .debts
                .iter()
                .filter(|debt| [debt.debtor, debt.creditor].contains(&me));
            mine.all(|debt| book.owes(debt.debtor, debt.creditor) >= debt.amount)
        };
        let mine = book.circles.iter().filter(|(_, ring)| {
            let waits = ring.state == Closing::Open && !ring.agreed.contains_key(&me);
            ring.circle.people().contains(&me)
                && (!waits || (now < ring.circle.until && real(ring)))
        });
        let mut mine: Vec<_> = mine.collect();
        mine.sort_by_key(|(id, ring)| (std::cmp::Reverse(ring.circle.until), **id));
        let hidden = thin(&mut mine, OFFERS_EACH, MOST_ASKED, |(_, ring)| {
            let author = ring.circle.author;
            let known = author == me || contacts.contains(&author) || ring.agreed.contains_key(&me);
            (!known).then_some(author)
        });
        let rows = mine.into_iter();
        let rows = rows.map(|(id, ring)| {
            let edges = ring.circle.debts.iter().map(|debt| {
                object! {
                    "from" => self.person(&debt.debtor), "to" => self.person(&debt.creditor),
                    "issuer" => self.person(&debt.debtor), "amount" => debt.amount,
                }
            });
            let everybody = ring.agreed.len() == ring.circle.people().len();
            let state = match ring.state {
                Closing::Done => "closed",
                Closing::Off => "failed",
                Closing::Open if now >= ring.circle.until => "failed",
                Closing::Open if everybody => "agreed",
                Closing::Open => "proposed",
            };
            object! {
                "ref" => *id, "closer" => self.person(&ring.circle.closer), "until" => ring.circle.until, "state" => state,
                "agreed" => ring.agreed.keys().copied().collect::<Vec<_>>(), "need_me" => !ring.agreed.contains_key(&me),
                "edges" => edges.collect::<Vec<_>>(),
            }
        });
        (rows.collect(), hidden)
    }

    /// The first request to me that waits for an answer: (request, who asks, what).
    pub(super) fn asked_of_me(&self) -> Result<Option<(Ref, String, String)>, Refuse> {
        let (book, me, now) = (self.engine.book(), self.engine.me(), self.engine.now());
        let waiting = book.deals.values().filter(|deal| {
            deal.order.to == Some(me)
                && deal.state == State::Open
                && now < deal.order.due
                && !self.engine.took(&deal.order.id)
        });
        // Somebody the owner knows goes first, and of the others whoever asked last.
        let contacts = self.engine.contacts();
        let waiting = waiting.max_by_key(|deal| {
            let order = &deal.order;
            (contacts.contains(&order.author), order.at, order.id)
        });
        Ok(waiting.map(|deal| {
            let family = popperpad_kernels::get(&deal.order.family);
            let what = family.map_or_else(
                || "Keep a file for them.".into(),
                |f| f.describe(&deal.order.params, deal.order.shard),
            );
            (
                deal.order.id,
                crate::people::name(&self.engine.store, &deal.order.author),
                what,
            )
        }))
    }

    // --- buttons ----------------------------------------------------------------------------------------------------

    pub(super) fn swap(&self, what: &str, body: &Json) -> Answer {
        match what {
            "order" => self.ask_for_help(body),
            "answer" => self.answer_order(body),
            "give" => self.give(body),
            "offer" => {
                let line = object! {
                    "what" => text_of(body, "what")?, "text" => text_of(body, "text")?,
                    "units" => number_of(body, "units")?, "until" => number_of(body, "until")?,
                };
                self.publish("offer", line, "Your offer is up.")
            }
            "trust" => {
                let line = object! {
                    "to" => key(field(body, "to")?)?, "limit" => number_of(body, "limit")?, "share" => number_of(body, "share")?,
                };
                self.publish("trust", line, "Saved.")
            }
            "circle" => match body.get("agree") {
                Some(id) => self.publish(
                    "circle",
                    object! {"agree" => popperpad_commons::value::reference(id)?},
                    "Agreed.",
                ),
                None => self.propose_circle(),
            },
            "keep" => self.keep_file(body),
            "save" => self.save_file(body),
            _ => Err(unknown()),
        }
    }

    /// Sign a line after reading it the way everybody else will.
    fn publish(&self, kind: &str, body: Json, say: &str) -> Answer {
        self.engine.read_back(kind, &body)?;
        let line = self.engine.say(kind, body, &[], &[])?;
        Ok(object! {"ok" => true, "ref" => line.id, "say" => say})
    }

    /// Pay with what they owe me first, then with a new promise of mine.
    fn issuer(&self, to: Option<Key>, price: u64) -> Option<Key> {
        let (book, me) = (self.engine.book(), self.engine.me());
        to.filter(|_| price > 0).map(|to| {
            if book.spendable(me, to) >= price {
                to
            } else {
                me
            }
        })
    }

    fn ask_for_help(&self, body: &Json) -> Answer {
        let to = match field(body, "to")? {
            Json::Null => None,
            other => Some(key(other)?),
        };
        let task = field(body, "task")?;
        let family = text_of(task, "family")?;
        let params = super::own::settings(&family, field(task, "params")?)?;
        let kernel = popperpad_kernels::get(&family)
            .ok_or_else(|| Refuse::new("family", "We can't check that kind of thing."))?;
        kernel.admit(&params)?;
        let price = if to.is_some() {
            number_of(body, "price")?
        } else {
            0
        };
        let line = object! {
            "to" => to, "task" => object! {"family" => family, "params" => params, "shard" => Json::Null},
            "price" => price, "issuer" => self.issuer(to, price), "due" => number_of(body, "due")?,
            "text" => text_of(body, "text")?,
        };
        Ok(object! {"ok" => true, "ref" => self.engine.ask(line, &[])?, "say" => "Asked."})
    }

    fn answer_order(&self, body: &Json) -> Answer {
        let id = popperpad_commons::value::reference(field(body, "order")?)?;
        if body.get("no").and_then(Json::as_bool) == Some(true) {
            self.engine.deliver(&id, None, None)?;
            return Ok(object! {"ok" => true, "say" => "They know, and can ask somebody else."});
        }
        let first = body.get("first").and_then(Json::as_bool) == Some(true);
        if body.get("auto").and_then(Json::as_bool) == Some(true) {
            if first {
                self.engine.go_first(&id)?;
            } else {
                self.stay_within(&id)?;
                self.engine.take_order(&id)?;
            }
            return Ok(object! {"ok" => true, "say" => "Your computer is on it."});
        }
        let raw = popperpad_kernels::write_answer(field(body, "answer")?)?;
        self.engine.check_order(&id, &raw).map_err(|error| {
            Refuse::new(
                "wrong",
                format!(
                    "That doesn't pass the check here: {}. Nothing was sent.",
                    error.message
                ),
            )
        })?;
        if !first {
            self.stay_within(&id)?;
        }
        self.engine.deliver(&id, Some(raw), None)?;
        Ok(object! {"ok" => true, "say" => "It passed the check here, and it's sent."})
    }

    /// Working for more than others have earned needs a yes of its own.
    fn stay_within(&self, id: &Ref) -> Result<(), Refuse> {
        let book = self.engine.book();
        match book
            .deals
            .get(id)
            .map(|deal| &deal.order)
            .filter(|order| !self.engine.fits(order))
        {
            None => Ok(()),
            Some(order) => {
                let who = order.issuer.map_or_else(String::new, |who| {
                    crate::people::name(&self.engine.store, &who)
                });
                let say = format!("This pays with promises of {who}, and it is more than you accept so far. You'd be going first.");
                Err(Refuse::new("first", say).act("Go first").status(409))
            }
        }
    }

    fn give(&self, body: &Json) -> Answer {
        let (to, amount) = (key(field(body, "to")?)?, number_of(body, "amount")?);
        let issuer = self
            .issuer(Some(to), amount)
            .unwrap_or_else(|| self.engine.me());
        let line = object! {"to" => to, "issuer" => issuer, "amount" => amount, "text" => text_of(body, "text")?};
        self.publish("give", line, "Given.")
    }

    /// Look for a circle of debts with me in it, and propose the largest.
    fn propose_circle(&self) -> Answer {
        let (book, me, now) = (self.engine.book(), self.engine.me(), self.engine.now());
        let seen = self.engine.last_seen();
        let found = find_circles(&book, &seen, now.saturating_sub(AWAKE), LONGEST, Some(me));
        let Some(circle) = found.first() else {
            return Err(Refuse::new(
                "none",
                "There is no circle of promises with you in it right now.",
            ));
        };
        let line = self
            .engine
            .say("circle", circle.json(now + CIRCLE_LASTS), &[], &[])?;
        self.publish(
            "circle",
            object! {"agree" => line.id},
            "Proposed. It counts when everybody has agreed.",
        )
    }

    fn keep_file(&self, body: &Json) -> Answer {
        let path = std::path::PathBuf::from(text_of(body, "path")?);
        let cannot = |why: &str| Refuse::new("file", format!("We can't use that file: {why}."));
        let info =
            std::fs::metadata(&path).map_err(|_| cannot("it isn't there or can't be read"))?;
        if !info.is_file() || info.len() == 0 {
            return Err(cannot("it is a folder or empty"));
        }
        if info.len() > MAX_SIZE - safe::HEAD as u64 {
            return Err(cannot("it is larger than 64 MB. Cut it into parts first"));
        }
        let mut data = Vec::new();
        let file = std::fs::File::open(&path).map_err(|_| cannot("it can't be read"))?;
        file.take(MAX_SIZE)
            .read_to_end(&mut data)
            .map_err(|_| cannot("it can't be read"))?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The pieces are named in public, so only a locked copy leaves this computer, and its name stays here.
        let data = safe::lock(self.engine.store.me(), &data)?;
        let tree = shelf::Tree::of(&data)?;
        let keep = Keep {
            root: tree.root(),
            size: data.len() as u64,
            every: number_of(body, "every")?,
            times: number_of(body, "times")?,
            blobs: shelf::pieces(&data).map(|(name, _)| name).collect(),
        };
        let (to, price) = (key(field(body, "to")?)?, number_of(body, "price")?);
        let line = object! {
            "to" => to, "task" => object! {"family" => "keep", "params" => keep.json(), "shard" => Json::Null},
            "price" => price, "issuer" => self.issuer(Some(to), price.saturating_mul(keep.times)),
            "due" => self.engine.now() + keep.every, "text" => "",
        };
        let blobs: Vec<Vec<u8>> = shelf::pieces(&data)
            .map(|(_, piece)| piece.to_vec())
            .collect();
        let id = self.engine.ask(line, &blobs)?;
        self.engine
            .store
            .keep_private(KEPT, &id.to_string(), name.as_bytes())?;
        Ok(
            object! {"ok" => true, "ref" => id, "say" => "Asked. They get a locked copy. Keep your own until they have shown it once."},
        )
    }

    /// Write a kept file back to this computer, unlocked.
    fn save_file(&self, body: &Json) -> Answer {
        let id = popperpad_commons::value::reference(field(body, "ref")?)?;
        let path = std::path::PathBuf::from(text_of(body, "path")?);
        let book = self.engine.book();
        let order = book.deals.get(&id).map(|deal| &deal.order);
        let mine = order.filter(|order| order.author == self.engine.me());
        let keep = mine
            .and_then(|order| order.keep.as_ref())
            .ok_or_else(|| Refuse::new("file", "This is not a file of yours."))?;
        let locked = self.engine.kept_file(keep).ok_or_else(|| {
            Refuse::new("file", "Not all pieces have come back yet.").act("Try again in a minute")
        })?;
        let data = safe::unlock(self.engine.store.me(), &locked)?;
        let cannot = |_| {
            Refuse::new(
                "file",
                "We can't write there. A file of that name may exist already.",
            )
        };
        let mut file = std::fs::File::create_new(&path).map_err(cannot)?;
        std::io::Write::write_all(&mut file, &data).map_err(cannot)?;
        Ok(object! {"ok" => true, "say" => "Saved.", "size" => data.len() as u64})
    }

    /// What the owner called a file. Nobody else is told.
    fn name_of_file(&self, order: &Order) -> String {
        let name = self.engine.store.private(KEPT, &order.id.to_string());
        let name = name
            .ok()
            .flatten()
            .and_then(|raw| String::from_utf8(raw).ok());
        name.unwrap_or_else(|| "A locked file".to_owned())
    }
}
