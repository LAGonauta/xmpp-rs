// Copyright (c) 2023 xmpp-rs contributors.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use tokio_xmpp::connect::ServerConnector;
use tokio_xmpp::{
    jid::Jid,
    parsers::message::{Body, Message, MessageType},
};

use crate::agent::TokioXmppClient;

/// Send a text message to a recipient.
///
/// # Arguments
/// - `client`: The XMPP client to use to send the message.
/// - `recipient`: The JID of the recipient.
/// - `type_`: The type of the message.
/// - `lang`: The language of the message.
pub async fn send_message<C: ServerConnector>(
    client: &mut TokioXmppClient<C>,
    recipient: Jid,
    type_: MessageType,
    lang: &str,
    text: &str,
) {
    let mut message = Message::new(Some(recipient));
    message.type_ = type_;
    message
        .bodies
        .insert(String::from(lang), Body(String::from(text)));
    let _ = client.send_stanza(message.into()).await;
}
