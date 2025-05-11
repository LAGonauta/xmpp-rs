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
    Client as TokioXmppClient, Event as TokioXmppEvent, IqFailure, IqRequest, IqResponse,
    IqResponseToken, Stanza,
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

impl From<Message> for NonTransactional {
    fn from(message: Message) -> Self {
        Self::Message(message)
    }
}

impl From<Presence> for NonTransactional {
    fn from(presence: Presence) -> Self {
        Self::Presence(presence)
    }
}

pub(crate) enum RequestAction {
    Noop,
    IqTracking {
        token: IqResponseToken,
        response: oneshot::Sender<Result<IqResponse, IqFailure>>,
    },
    Disconnect,
    LostClient,
}

pub(crate) async fn handle_requests(
    client: &mut TokioXmppClient,
    req: Option<Request>,
) -> RequestAction {
    match req {
        Some(Request::Disconnect { response }) => {
            let _ = response.send(Ok(()));
            RequestAction::Disconnect
        }
        Some(Request::SendPresence { presence, response }) => {
            let _ = client.send_stanza(presence.into()).await;
            let _ = response.send(Ok(()));
            RequestAction::Noop
        }
        Some(Request::SendMessage { message, response }) => {
            let _ = client.send_stanza(message.into()).await;
            let _ = response.send(Ok(()));
            RequestAction::Noop
        }
        Some(Request::SendIq { to, data, response }) => {
            let token = client.send_iq(to, data).await;
            RequestAction::IqTracking { token, response }
        }
        None => {
            // Lost client.
            RequestAction::LostClient
        }
    }
}

pub(crate) async fn resolve_iqs(
    pending_iqs: &mut Vec<(
        IqResponseToken,
        oneshot::Sender<Result<IqResponse, IqFailure>>,
    )>,
) -> () {
    for (token, response) in pending_iqs.drain(..) {
        let custom_err = Err(IqFailure::SendError(io::Error::new(
            io::ErrorKind::ConnectionReset,
            "Timeout",
        )));
        tokio::pin!(token);
        let result = timeout(Duration::from_secs(10), token).await;
        let result = result.unwrap_or(custom_err);
        let _ = response.send(result);
    }
}

pub(crate) async fn xml_stream_worker(
    mut client: TokioXmppClient,
    mut to_server: UnboundedReceiver<Request>,
    from_server: UnboundedSender<NonTransactional>,
    events: UnboundedSender<Event>,
) {
    let mut pending_iqs: Vec<(
        IqResponseToken,
        oneshot::Sender<Result<IqResponse, IqFailure>>,
    )> = Vec::new();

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
            _ = resolve_iqs(&mut pending_iqs) => (),
            req = to_server.recv() => match handle_requests(&mut client, req).await {
                RequestAction::Disconnect | RequestAction::LostClient => {
                    disconnect = true;
                    break;
                }
                RequestAction::IqTracking { token, response } => {
                    let _ = pending_iqs.push((token, response));
                },
                RequestAction::Noop => (),
            },
            msg = client.next() => match msg {
                Some(TokioXmppEvent::Stanza(stanza)) => {
                    debug!("Stanza: {:?}", stanza);
                    let _ = match stanza {
                        Stanza::Message(st) => from_server.send(st.into()),
                        Stanza::Presence(st) => from_server.send(st.into()),
                        _ => Ok(()),
                    };
                }
                Some(event) => debug!("TokioXmppEvent: {event:?}"),
                None => break,
            }
        }
    }

    if disconnect {
        let _ = client.send_end().await;
        return ();
    }
}
