// Copyright (c) 2024-2099 xmpp-rs contributors.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use std::io;

use crate::jid::Jid;
use futures::stream::StreamExt;
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender},
    sync::oneshot,
    time::{timeout, Duration},
};
use tokio_xmpp::{
    parsers::{message::Message, presence::Presence},
    Client as TokioXmppClient, Event as TokioXmppEvent, IqFailure, IqRequest, IqResponse, Stanza,
};

use crate::Event;

#[derive(Debug)]
pub enum Request {
    SendMessage {
        message: Message,
        response: oneshot::Sender<io::Result<()>>,
    },
    SendPresence {
        presence: Presence,
        response: oneshot::Sender<io::Result<()>>,
    },
    SendIq {
        to: Option<Jid>,
        data: IqRequest,
        response: oneshot::Sender<Result<IqResponse, IqFailure>>,
    },
    Disconnect {
        response: oneshot::Sender<io::Result<()>>,
    },
}

#[derive(Debug)]
pub enum NonTransactional {
    Presence(Presence),
    Message(Message),
}

pub(crate) async fn xml_stream_worker(
    mut client: TokioXmppClient,
    mut to_server: UnboundedReceiver<Request>,
    mut _from_server: UnboundedSender<NonTransactional>,
    events: UnboundedSender<Event>,
) {
    // Get the client online, then continue to normal handling
    // TODO: Isn't that the first event we should get in any case? No need for a loop.
    while let Some(event) = client.next().await {
        match event {
            TokioXmppEvent::Online { resumed: false, .. } => break,
            _ => (),
        }
    }

    debug!("Sending Event::Online");
    let _ = events.send(Event::Online);

    let mut disconnect = false;
    loop {
        tokio::select! {
            req = to_server.recv() => match req {
                Some(Request::Disconnect { response }) => {
                    disconnect = true;
                    let _ = response.send(Ok(()));
                    break
                },
                Some(Request::SendPresence {
                    presence,
                    response,
                }) => {
                    let _ = client.send_stanza(presence.into()).await;
                    let _ = response.send(Ok(()));
                },
                Some(Request::SendMessage {
                    message,
                    response,
                }) => {
                    let _ = client.send_stanza(message.into()).await;
                    let _ = response.send(Ok(()));
                },
                Some(Request::SendIq { to, data, response }) => {
                    let token = client.send_iq(to, data).await;
                    tokio::pin!(token);
                    let custom_err = Err(IqFailure::SendError(
                        io::Error::new(io::ErrorKind::ConnectionReset, "Timeout")
                    ));
                    let result = timeout(Duration::from_secs(10), token).await;
                    debug!("BAR000: {result:?}");
                    let result2 = result.unwrap_or(custom_err);
                    let _ = response.send(result2);
                }
                None => {
                    // Lost client.
                }
            },
            msg = client.next() => match msg {
                Some(st) => println!("Stanza: {:?}", st),
                None => break,
            }
        }
    }

    if disconnect {
        let _ = client.send_end().await;
        return ();
    }
}
