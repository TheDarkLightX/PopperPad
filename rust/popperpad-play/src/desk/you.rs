//! You: experience, track record, finds, and the few settings that are about the person.

use super::{field, text_of, Answer, LocalDesk, Refuse};
use popperpad_commons::name::Key;
use popperpad_commons::standing::{portrait, Deeds, Portrait, Reader};
use popperpad_commons::value::text;
use popperpad_commons::{object, Json};
use popperpad_core::json::loads;
use popperpad_net::identity::{self, Profile};
use std::collections::{BTreeMap, BTreeSet};

/// Longer names push everything else off a small screen.
const NAME: usize = 40;

impl LocalDesk {
    /// Puzzles solved by hand, by kind.
    pub(super) fn by_hand(&self) -> BTreeMap<String, u64> {
        let saved = self
            .engine
            .store
            .setting("by-hand")
            .ok()
            .flatten()
            .and_then(|text| loads(&text).ok());
        let rows = saved
            .as_ref()
            .and_then(Json::as_object)
            .into_iter()
            .flatten();
        rows.filter_map(|(kind, count)| Some((kind.clone(), count.as_u64()?)))
            .collect()
    }

    pub(super) fn portrait(&self, who: Key) -> popperpad_commons::Result<Portrait> {
        let (book, games) = (self.engine.book(), self.engine.games());
        let read = games
            .iter()
            .filter_map(|known| known.view.as_deref())
            .map(|view| (&view.facts, &view.game));
        let knows: BTreeSet<Key> = self.friends()?.into_iter().collect();
        let reader = Reader {
            me: self.engine.me(),
            knows: &knows,
        };
        Ok(portrait(
            &Deeds::of(read, &book),
            &self.by_hand(),
            who,
            &reader,
            self.engine.now(),
        ))
    }

    /// The owner, with level and weeks, as the page shows them everywhere.
    pub(super) fn me(&self) -> Answer {
        let me = self.engine.me();
        let kept = self.engine.store.setting("words-seen")?.is_some();
        let person = super::with(self.person(&me), self.portrait(me)?.brief());
        Ok(super::with(person, object! {"backed_up" => kept}))
    }

    pub(super) fn you(&self) -> Answer {
        let me = self.engine.me();
        let now = self.engine.now();
        let store = &self.engine.store;
        let others = self.same_person()?;
        let row = |key: &Key, name: &str, this: bool, seen: u64| {
            object! {"id" => *key, "name" => name, "this" => this, "last_seen" => seen}
        };
        let mut computers = vec![row(&me, "This computer", true, now)];
        for key in &others {
            let seen = store.head(key)?.map_or(0, |head| head.at);
            computers.push(row(key, &crate::people::name(store, key), false, seen));
        }
        let about = object! {
            "version" => env!("CARGO_PKG_VERSION"), "key" => me.to_string(),
            "folder" => store.folder().display().to_string(), "protections" => self.engine.crew.look().protections,
        };
        let more = object! {
            "me" => self.me()?, "computers" => computers, "limits" => self.engine.crew.look().rules.json(), "about" => about,
            "strict" => self.engine.second.strict(),
        };
        Ok(super::with(self.portrait(me)?.json(), more))
    }

    /// Other computers of the owner, as this one's profile names them.
    fn same_person(&self) -> popperpad_commons::Result<Vec<Key>> {
        let profile = self.engine.store.profile(&self.engine.me())?;
        profile.map_or_else(
            || Ok(Vec::new()),
            |line| Ok(identity::read_profile(&line.body)?.1),
        )
    }

    pub(super) fn rename(&self, body: &Json) -> Answer {
        let name = text(field(body, "name")?, 1, NAME)
            .map_err(|_| Refuse::new("name", format!("A name has 1 to {NAME} letters.")))?;
        let profile = Profile {
            name: name.trim().to_owned(),
            same: self.same_person()?,
        };
        self.engine.say("profile", profile.json()?, &[], &[])?;
        Ok(object! {"ok" => true, "me" => self.me()?})
    }

    /// The twelve words that bring this computer's record back. The reminder ends when the owner has typed some of them
    /// from the paper, not when they were on the screen.
    pub(super) fn words(&self, body: &Json) -> Answer {
        if body.get("done").and_then(Json::as_bool) == Some(true) {
            self.engine.store.set_setting("words-seen", Some("1"))?;
            return Ok(object! {"ok" => true});
        }
        Ok(object! {"words" => self.engine.store.me().words().to_vec()})
    }

    /// Whether to believe only what the second signature covers.
    pub(super) fn strict(&self, body: &Json) -> Answer {
        let on = field(body, "on")?
            .as_bool()
            .ok_or_else(|| Refuse::new("on", "Say yes or no."))?;
        self.engine.be_strict(on)?;
        let say = if on {
            "From now on your computer believes only what the second signature covers."
        } else {
            "Your computer trusts the first signature again."
        };
        Ok(object! {"ok" => true, "say" => say})
    }

    /// The owner says that this computer has everything they wrote elsewhere.
    pub(super) fn sure(&self) -> Answer {
        self.engine.store.confirm()?;
        self.engine.ring();
        Ok(object! {"ok" => true, "say" => "Good. This computer goes on from here."})
    }

    /// Check the twelve words. The key itself is only replaced at the next start, when nothing else is running.
    pub(super) fn restore(&self, body: &Json) -> Answer {
        let words = text_of(body, "words")?;
        identity::prepare(self.engine.store.folder(), &words)?;
        Ok(object! {
            "ok" => true,
            "say" => "These words are right. Close PopperPad and open it again to go on as that person.",
        })
    }
}
