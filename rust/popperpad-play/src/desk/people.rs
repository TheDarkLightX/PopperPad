//! People: who is known, invitations, and vouching.

use super::{text_of, Answer, LocalDesk};
use popperpad_commons::name::Key;
use popperpad_commons::value::key;
use popperpad_commons::{object, Json, Result};
use popperpad_net::invite;
use std::collections::BTreeSet;

/// Strangers listed below the people one knows.
const MOST_STRANGERS: usize = 60;

impl LocalDesk {
    /// Keys that one person vouched for.
    fn vouched_by(&self, who: &Key) -> Result<BTreeSet<Key>> {
        let lines = self.engine.store.vouches(who)?;
        Ok(lines
            .iter()
            .filter_map(|entry| key(entry.body.get("key")?).ok())
            .collect())
    }

    pub(super) fn knows(&self, who: &Key) -> bool {
        self.engine
            .store
            .known(Some("contact"))
            .is_ok_and(|known| known.contains(who))
    }

    /// People I vouched for and who vouched for me.
    pub(super) fn friends(&self) -> Result<Vec<Key>> {
        let me = self.engine.me();
        let theirs: BTreeSet<Key> = self
            .engine
            .store
            .vouched_for(&me)?
            .iter()
            .map(|entry| entry.feed)
            .collect();
        Ok(self
            .vouched_by(&me)?
            .intersection(&theirs)
            .copied()
            .collect())
    }

    pub(super) fn people(&self) -> Answer {
        let store = &self.engine.store;
        let me = self.engine.me();
        let (friends, vouched) = (self.friends()?, self.vouched_by(&me)?);
        let known: BTreeSet<Key> = store.known(Some("contact"))?.into_iter().collect();
        let mut heads: Vec<_> = store
            .heads()?
            .into_iter()
            .filter(|head| head.feed != me)
            .collect();
        heads.sort_by_key(|head| (!known.contains(&head.feed), std::cmp::Reverse(head.at)));
        let rows: Vec<Json> = heads
            .iter()
            .take(known.len() + MOST_STRANGERS)
            .map(|head| {
                let more = object! {
                    "friend" => friends.contains(&head.feed), "vouched" => vouched.contains(&head.feed),
                    "last_seen" => head.at, "broken" => head.split.is_some(),
                };
                super::with(self.person(&head.feed), more)
            })
            .collect();
        Ok(object! {"people" => rows, "meeting" => self.meeting()?})
    }

    pub(super) fn vouch(&self, who: &Key) -> Answer {
        let me = self.engine.me();
        if *who == me {
            return Err(super::Refuse::new("self", "You already know yourself."));
        }
        if !self.vouched_by(&me)?.contains(who) {
            self.engine
                .say("vouch", object! {"key" => *who}, &[], &[])?;
        }
        self.engine
            .store
            .know(&[*who], "contact", self.engine.now())?;
        Ok(
            object! {"ok" => true, "say" => "Done. When they vouch for you too, you can share a seat."},
        )
    }

    pub(super) fn invite(&self) -> Answer {
        let link = invite::make(&self.engine.store, self.engine.now())?;
        let until = invite::Invite::read(&link)?.until;
        Ok(object! {"link" => link, "until" => until})
    }

    pub(super) fn accept(&self, body: &Json) -> Answer {
        let link = text_of(body, "link")?;
        if body.get("look").and_then(Json::as_bool) == Some(true) {
            let invite = invite::Invite::read(&link)?;
            if invite.until <= self.engine.now() {
                return Err(super::Refuse::new(
                    "late",
                    "This link is too old. Ask for a new one.",
                ));
            }
            return Ok(
                object! {"who" => self.person(&invite.from), "until" => invite.until, "joined" => false},
            );
        }
        let who = invite::accept(&self.engine.store, &link, self.engine.now())?;
        self.vouch(&who)?;
        Ok(
            object! {"ok" => true, "who" => self.person(&who), "joined" => true, "say" => "You know each other now."},
        )
    }
}
