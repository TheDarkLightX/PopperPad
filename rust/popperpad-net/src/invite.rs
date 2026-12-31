//! Bring a friend: a link that works once and for a short time, and makes two people known to each other.
//!
//! The link names a key, a secret code and relays where both can meet. Whoever opens it vouches for the sender in
//! their own feed, with a proof that they had the code. The proof holds for their key only, so a copy of it is of no
//! use to anybody else. When the line reaches the sender's computer, that vouches back. Neither has to be online at
//! the same moment.

use crate::address::Address;
use crate::identity::{derive, random};
use crate::store::Store;
use popperpad_commons::entry::Entry;
use popperpad_commons::name::Key;
use popperpad_commons::value::{bad, key};
use popperpad_core::{object, Json, Result};
use std::sync::Arc;

const START: &str = "popperpad://join/";
/// Three days: long enough for a mail that is read after the weekend.
pub const LASTS: u64 = 3 * 86_400;
/// How much longer an answer given in time may be on its way, for example while a computer is off for a holiday.
const ON_ITS_WAY: u64 = 14 * 86_400;
/// Addresses in one link. A second one helps when a relay is gone, more only make the link longer.
const ADDRESSES: usize = 3;
/// Links that are still open at once: more than anybody hands out in three days.
const OPEN: usize = 200;
/// Longer than any link: three addresses with the longest names.
const LONGEST: usize = 1_024;
const KIND: &str = "invite";
/// The setting that says which lines were looked at.
const SEEN: &str = "invite:seen";
/// Vouches looked at in one turn, so that a crowd that vouches for us cannot take all our time.
const AT_ONCE: usize = 1_000;

/// What a link says, for a look before opening it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub from: Key,
    pub until: u64,
    pub addresses: Vec<Address>,
    code: [u8; 16],
}

/// A new link for one person.
pub fn make(store: &Store, now: u64) -> Result<String> {
    let addresses = meeting_places(store)?;
    if addresses.is_empty() {
        return bad(
            "Connect to a relay first, so that your friend's computer has a place to meet yours.",
        );
    }
    let open = open_invites(store, now)?;
    if open.is_empty() {
        // Nobody can have answered yet, so there is no need to look at older lines.
        store.set_setting(SEEN, Some(&store.latest()?.to_string()))?;
    }
    if open.len() >= OPEN {
        return bad(
            "There are many open invitations already. Wait until some of them have run out.",
        );
    }
    let invite = Invite {
        from: store.me().id,
        until: now + LASTS,
        addresses,
        code: random()?,
    };
    store.keep_private(
        KIND,
        &hex::encode(invite.code),
        invite.until.to_string().as_bytes(),
    )?;
    Ok(invite.link())
}

/// Our own relay first, then those that the owner chose, the one that answered last before the others.
fn meeting_places(store: &Store) -> Result<Vec<Address>> {
    let me = store.me().id;
    let own = store
        .of_kind("peer")?
        .into_iter()
        .find(|line| line.feed == me);
    let own = own.and_then(|line| line.body.get("address")?.as_str()?.parse().ok());
    let mut chosen: Vec<_> = store
        .peers()?
        .into_iter()
        .filter(|peer| peer.chosen())
        .collect();
    chosen.sort_by_key(|peer| (peer.fails, std::cmp::Reverse(peer.seen)));
    let mut found: Vec<Address> = own.into_iter().collect();
    for peer in chosen {
        if !found.contains(&peer.address) {
            found.push(peer.address);
        }
    }
    found.truncate(ADDRESSES);
    Ok(found)
}

/// Codes that may still be answered, each with the end of its time. Older ones are forgotten here.
fn open_invites(store: &Store, now: u64) -> Result<Vec<(String, u64)>> {
    let mut open = Vec::new();
    for (code, until) in store.privates(KIND)? {
        let until = String::from_utf8(until)
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(0);
        if now > until + ON_ITS_WAY {
            store.drop_private(KIND, &code)?;
        } else {
            open.push((code, until));
        }
    }
    Ok(open)
}

impl Invite {
    fn link(&self) -> String {
        let places: Vec<String> = self.addresses.iter().map(Address::to_string).collect();
        let code = hex::encode(self.code);
        format!(
            "{START}{}/{code}/{}?{}",
            self.from,
            self.until,
            places.join("&")
        )
    }

    /// What somebody pasted. Every error can be shown to them.
    pub fn read(link: &str) -> Result<Self> {
        let link = link.trim();
        let parts = || {
            let (path, places) = link.strip_prefix(START)?.split_once('?')?;
            let mut path = path.split('/');
            let (from, code, until, None) = (path.next()?, path.next()?, path.next()?, path.next())
            else {
                return None;
            };
            let mut bytes = [0; 16];
            hex::decode_to_slice(code, &mut bytes).ok()?;
            let addresses = places.split('&').map(|place| place.parse().ok());
            Some(Self {
                from: Key::parse(from).ok()?,
                until: until.parse().ok()?,
                addresses: addresses.collect::<Option<Vec<_>>>()?,
                code: bytes,
            })
        };
        match parts().filter(|invite| link.len() <= LONGEST && invite.addresses.len() <= ADDRESSES)
        {
            Some(invite) => Ok(invite),
            None => {
                bad("That is not an invitation link. Copy all of it, from popperpad:// to the end.")
            }
        }
    }

    /// Shows that `guest` had the code, without telling it.
    fn proof(&self, guest: &Key) -> String {
        proof(&self.code, &self.from, guest)
    }
}

fn proof(code: &[u8; 16], from: &Key, guest: &Key) -> String {
    hex::encode(derive::<32>(code, &format!("invite\n{from}\n{guest}")))
}

/// Open a link. Gives the person it came from. Doing it twice does no harm.
pub fn accept(store: &Store, link: &str, now: u64) -> Result<Key> {
    let invite = Invite::read(link)?;
    let me = store.me().id;
    if invite.from == me {
        return bad("This is your own invitation. Send it to a friend.");
    }
    if now > invite.until {
        return bad("This invitation has run out. Ask for a new one.");
    }
    let proof = invite.proof(&me);
    let already = store
        .vouches(&me)?
        .iter()
        .any(|line| line.body.get(KIND).and_then(Json::as_str) == Some(&proof));
    if !already {
        let body = object! {"key" => invite.from, KIND => proof};
        store.append("vouch", body, now, &[], &[])?;
    }
    store.know(&[invite.from], "contact", now)?;
    for address in &invite.addresses {
        store.add_peer(&address.to_string(), "invite", now)?;
    }
    Ok(invite.from)
}

/// Vouch back for everybody who opened one of our links. Each link counts for the first who did. Returns the new
/// friends. Every turn of a sync does this.
pub fn welcome(store: &Store, now: u64) -> Result<Vec<Key>> {
    let mut open = open_invites(store, now)?;
    if open.is_empty() || store.unsure()?.is_some() {
        return Ok(Vec::new());
    }
    let me = store.me().id;
    let seen = store
        .setting(SEEN)?
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    let (last, lines) = store.new_vouches(&me, seen, AT_ONCE)?;
    let mut friends = Vec::new();
    for line in lines {
        let answered = |(code, until): &(String, u64)| answers(&line, code, *until, &me);
        let Some(at) = open.iter().position(answered) else {
            continue;
        };
        let (code, _) = open.swap_remove(at);
        // In this order a crash in between only means that it is done again.
        store.know(&[line.feed], "contact", now)?;
        let vouched =
            |own: &Arc<Entry>| own.body.get("key").and_then(|who| key(who).ok()) == Some(line.feed);
        if !store.vouches(&me)?.iter().any(vouched) {
            store.append("vouch", object! {"key" => line.feed}, now, &[], &[])?;
        }
        store.drop_private(KIND, &code)?;
        friends.push(line.feed);
    }
    if last > seen {
        store.set_setting(SEEN, Some(&last.to_string()))?;
    }
    Ok(friends)
}

fn answers(line: &Entry, code: &str, until: u64, me: &Key) -> bool {
    let mut bytes = [0; 16];
    let shown = line.body.get(KIND).and_then(Json::as_str);
    line.at <= until
        && hex::decode_to_slice(code, &mut bytes).is_ok()
        && shown == Some(&proof(&bytes, me, &line.feed))
}
