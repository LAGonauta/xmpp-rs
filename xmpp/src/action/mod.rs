//! The actions API allows to create type-safe actions for an [`Agent`]. You need to enable the
//! `actions` feature in the `xmpp` crate to use it!
//!
//! You can build an action manually by generating one of the types exposed in this module,
//! or directly call one of the helper methods:
//!
//! - [`action::message`]
//! - [`action::room_join`]
//! - [`action::room_message`]
//! - [`action::room_private_message`]

use crate::{Agent, Error, RoomNick};
use xmpp_parsers::{BareJid, Jid};

mod room;
pub use room::{RoomJoinAction, RoomMessageAction, RoomPrivateMessageAction};

mod message;
pub use message::MessageAction;

/// Starts building a [`RoomJoinAction`]
pub fn room_join<T: Into<BareJid>, U: AsRef<str>>(room: T, nick: U) -> RoomJoinAction {
    RoomJoinAction::new(room, nick)
}

/// Starts building a [`RoomMessageAction`]
pub fn room_message<T: Into<BareJid>, U: AsRef<str>>(room: T, msg: U) -> RoomMessageAction {
    RoomMessageAction::new(room, msg)
}

/// Starts building a [`RoomPrivateMessageAction`]
pub fn room_private_message<T: Into<BareJid>, U: AsRef<str>>(
    room: T,
    nick: RoomNick,
    msg: U,
) -> RoomPrivateMessageAction {
    RoomPrivateMessageAction::new(room, nick, msg)
}

/// Starts building a [`MessageAction`]
pub fn message<T: Into<Jid>, U: AsRef<str>>(room: T, msg: U) -> MessageAction {
    MessageAction::new(room, msg)
}

/// The trait to implement for typed actions to be consumed by an [`Agent`].
/// It contains a single method for the action logic.
#[async_trait::async_trait]
pub trait Act<T> {
    /// The method called by the [`Agent`] to perform the action.
    async fn act(self, client: &mut Agent) -> Result<T, Error>;
}
