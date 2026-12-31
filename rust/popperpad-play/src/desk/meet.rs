//! Where computers meet: relays the owner chose, and this computer as a relay for others.

use super::{field, text_of, Answer, LocalDesk, Refuse};
use crate::engine::lock;
use popperpad_commons::{object, Json, Result};
use popperpad_net::address::Address;
use popperpad_net::relay::{Limits, Relay};
use popperpad_net::sync;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

/// The port that others are told. Any other free one is taken if a program already uses it.
const PORT: u16 = 4747;
const SLOT: &str = "meet-here";

impl LocalDesk {
    pub(super) fn meeting(&self) -> Result<Json> {
        let peers = self.engine.store.peers()?;
        let rows = peers.iter().map(|peer| {
            object! {
                "address" => peer.address.to_string(), "chosen" => peer.chosen(), "seen" => peer.seen,
                "fails" => peer.fails,
            }
        });
        let here = lock(&self.relay)
            .as_ref()
            .and_then(|relay| here(relay.address().port()));
        Ok(
            object! {"here" => here.map(|address| address.to_string()), "relays" => rows.collect::<Vec<_>>()},
        )
    }

    /// Add the address of a relay, or take one off the list.
    pub(super) fn relay(&self, body: &Json) -> Answer {
        let store = &self.engine.store;
        if body.get("drop").is_some() {
            store.drop_peer(&text_of(body, "drop")?)?;
            return Ok(
                object! {"ok" => true, "say" => "Taken off the list.", "meeting" => self.meeting()?},
            );
        }
        let text = text_of(body, "address")?;
        let text = if text.contains("://") {
            text
        } else {
            format!("http://{text}")
        };
        let address: Address = text.parse().map_err(|_| {
            Refuse::new(
                "address",
                "That doesn't look like an address. It should be like lake.example:4747.",
            )
        })?;
        store.add_peer(&address.to_string(), "hand", self.engine.now())?;
        self.engine.hurry();
        Ok(
            object! {"ok" => true, "say" => "Saved. This computer now meets others there.", "meeting" => self.meeting()?},
        )
    }

    /// Make this computer a meeting place, or stop.
    pub(super) fn meet_here(&self, body: &Json) -> Answer {
        if field(body, "on")?.as_bool() != Some(true) {
            self.engine.store.set_setting(SLOT, None)?;
            drop(lock(&self.relay).take());
            // Links made from now on must not lead here.
            sync::announce(&self.engine.store, None, self.engine.now())?;
            return Ok(
                object! {"ok" => true, "say" => "Closed. Others can't meet here any more.", "meeting" => self.meeting()?},
            );
        }
        if self.practice {
            return Err(Refuse::new(
                "practice",
                "This is a practice pond. Start PopperPad without --demo to meet real people.",
            ));
        }
        let address = self.open_meeting()?;
        sync::announce(&self.engine.store, Some(&address), self.engine.now())?;
        self.engine.store.set_setting(SLOT, Some("1"))?;
        let say = "Open. People on the same network can meet here as long as PopperPad runs. For somebody farther away, \
                   use a meeting place on the internet.";
        Ok(object! {"ok" => true, "say" => say, "meeting" => self.meeting()?})
    }

    /// Open the meeting place again if the owner left it open last time.
    pub fn resume_meeting(&self) -> Result<()> {
        if self.practice || self.engine.store.setting(SLOT)?.is_none() {
            return Ok(());
        }
        let address = self.open_meeting();
        let address = address.map_err(|refuse| popperpad_commons::Error::value(refuse.say))?;
        self.engine.will_announce(address);
        Ok(())
    }

    fn open_meeting(&self) -> Result<Address, Refuse> {
        let mut relay = lock(&self.relay);
        if relay.is_none() {
            let store = &self.engine.store;
            let start = |port| {
                Relay::start_at(
                    store.clone(),
                    SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
                    Limits::default(),
                    self.engine.clock.teller(),
                )
            };
            *relay = Some(start(PORT).or_else(|_| start(0))?);
        }
        let port = relay.as_ref().expect("just started").address().port();
        let Some(address) = here(port) else {
            *relay = None;
            return Err(Refuse::new(
                "network",
                "This computer isn't on a network right now.",
            ));
        };
        Ok(address)
    }
}

/// The address of this computer in its own network. Asking for a route sends nothing.
pub(crate) fn here(port: u16) -> Option<Address> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        return None;
    }
    format!("http://{ip}:{port}").parse().ok()
}
