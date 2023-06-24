// Copyright (c) 2019 Emmanuel Gil Peyrot <linkmauve@linkmauve.fr>
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![deny(bare_trait_objects)]

use xmpp_parsers::{BareJid, FullJid};
use xmpp_parsers::jid::ResourcePart;
use std::fmt;
//use crate::Error;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Room(BareJid);

impl AsRef<BareJid> for Room {
    fn as_ref(&self) -> &BareJid {
        self.bare()
    }
}

impl fmt::Display for Room {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(fmt)
    }
}

impl Room {
    /// Builds a [`Room`] bare JID from any [`BareJid`].
    /// Make sure that bare JID is actually a room before using!
    pub fn from_bare_dangerous(jid: &BareJid) -> Room {
        Room(jid.to_owned())
    }

    /// Returns a reference to the inner [`BareJid`] for this room.
    pub fn bare(&self) -> &BareJid {
        &self.0
    }

    /// Returns the full JID of a room participant as a [`RoomParticipant`] instance.
    /// TODO: Dangerous? See note about RoomNick type
    pub fn participant(&self, nick: &RoomNick) -> RoomParticipant {
        RoomParticipant::new(&self, nick)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoomParticipant(FullJid);

impl AsRef<FullJid> for RoomParticipant {
    fn as_ref(&self) -> &FullJid {
        self.full()
    }
}

impl fmt::Display for RoomParticipant {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(fmt)
    }
}

impl RoomParticipant {
    /// Builds a [`RoomParticipant`] from a typed [`Room`] and [`RoomNick`].
    pub fn new(room: &Room, nick: &RoomNick) -> RoomParticipant {
        RoomParticipant::from_full_dangerous(
            &room.bare().with_resource(nick.resource())
        )
    }
    
    /// Builds a [`RoomParticipant`] bare JID from any [`BareJid`].
    /// Make sure that bare JID is actually a room before using!
    pub fn from_full_dangerous(jid: &FullJid) -> RoomParticipant {
        RoomParticipant(jid.to_owned())
    }

    /// Returns a reference to the inner [`FullJid`] for this room.
    pub fn full(&self) -> &FullJid {
        &self.0
    }

    /// Returns an owned [`Room`] the [`RoomParticipant`] is in.
    pub fn room(&self) -> Room {
        Room::from_bare_dangerous(&self.0.to_bare())
    }

    /// Returns an owned [`RoomNick`] for the [`RoomParticipant`].
    pub fn nick(&self) -> RoomNick {
        RoomNick::from_resource_dangerous(&self.0.resource())
   }
}

// TODO: Do we really really want to have a RoomNick type? This makes it possible to mix nicks from different
// rooms. RoomParticipant on the other hand, by having an inner FullJid, deeply associated those two infos.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RoomNick(ResourcePart);

impl AsRef<ResourcePart> for RoomNick {
    fn as_ref(&self) -> &ResourcePart {
        self.resource()
    }
}

impl fmt::Display for RoomNick {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(fmt)
    }
}

impl RoomNick {
    /// Builds a [`RoomParticipant`] bare JID from any [`BareJid`].
    /// Make sure that bare JID is actually a room before using!
    pub fn from_resource_dangerous(resource: &ResourcePart) -> RoomNick {
        RoomNick(resource.to_owned())
    }

    /// Returns a reference to the inner [`ResourcePart`] for this nick.
    pub fn resource(&self) -> &ResourcePart {
        &self.0
    }

    /// Returns an owned [`RoomParticipant`] for this nick in a specific [`Room`].
    /// TODO: Dangerous? See note about RoomNick type
    pub fn in_room(&self, room: &Room) -> RoomParticipant {
        room.participant(self)
    }
}

