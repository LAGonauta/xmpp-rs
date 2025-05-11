// Copyright (c) 2023 xmpp-rs contributors.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use alloc::sync::Arc;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::{
    io,
    sync::{mpsc, oneshot, RwLock},
};

use crate::{
    jid::{BareJid, Jid},
    message, muc,
    parsers::{disco::DiscoInfoResult, message::Message, presence::Presence, roster::Roster},
    presence::send::make_initial_presence,
    stream::{xml_stream_worker, NonTransactional, Request},
    upload, Error, Event, RoomNick,
};
use tokio_xmpp::{Client as TokioXmppClient, IqFailure, IqRequest, IqResponse, Stanza};

fn error_foo() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionReset, "lost xml stream worker")
}

pub struct Agent {
    pub(crate) default_nick: Arc<RwLock<RoomNick>>,
    pub(crate) lang: Arc<Vec<String>>,
    pub(crate) disco: DiscoInfoResult,
    pub(crate) node: String,
    pub(crate) uploads: Vec<(String, Jid, PathBuf)>,
    pub(crate) awaiting_disco_bookmarks_type: bool,
    // Mapping of room->nick
    pub(crate) rooms_joined: HashMap<BareJid, RoomNick>,
    pub(crate) rooms_joining: HashMap<BareJid, RoomNick>,
    pub(crate) rooms_leaving: HashMap<BareJid, RoomNick>,
    // Communication with the xml stream worker
    pub(crate) cmdq: Arc<RwLock<mpsc::UnboundedSender<Request>>>,
    pub(crate) miscq: Arc<RwLock<mpsc::UnboundedReceiver<NonTransactional>>>,
    pub(crate) eventq: Arc<RwLock<mpsc::UnboundedReceiver<Event>>>,
}

impl Agent {
    pub async fn new(
        client: TokioXmppClient,
        default_nick: RoomNick,
        lang: Vec<String>,
        disco: DiscoInfoResult,
        node: String,
    ) -> Agent {
        let (cmdtx, cmdrx) = mpsc::unbounded_channel();
        let (misctx, miscrx) = mpsc::unbounded_channel();
        let (eventtx, eventrx) = mpsc::unbounded_channel();
        let agent = Agent {
            default_nick: Arc::new(RwLock::new(default_nick)),
            lang: Arc::new(lang),
            disco: disco.clone(),
            node: node.clone(),
            uploads: Vec::new(),
            awaiting_disco_bookmarks_type: false,
            rooms_joined: HashMap::new(),
            rooms_joining: HashMap::new(),
            rooms_leaving: HashMap::new(),
            cmdq: Arc::new(RwLock::new(cmdtx)),
            miscq: Arc::new(RwLock::new(miscrx)),
            eventq: Arc::new(RwLock::new(eventrx)),
        };
        let _ = tokio::spawn(xml_stream_worker(client, cmdrx, misctx, eventtx));
        let presence = make_initial_presence(&agent.disco, &agent.node).into();
        let _ = agent.send_presence(presence).await;
        let req = IqRequest::Get(
            Roster {
                ver: None,
                items: vec![],
            }
            .into(),
        );
        let _ = agent.send_iq(None::<Jid>, req).await;
        agent
    }

    pub async fn disconnect(&self) -> io::Result<()> {
        let (tx, rx) = oneshot::channel();
        let req = Request::Disconnect { response: tx };

        match self.cmdq.write().await.send(req) {
            Ok(()) => (),
            Err(_) => return Err(error_foo()),
        };
        match rx.await {
            Ok(v) => v,
            Err(_) => return Err(error_foo()),
        }
    }

    pub async fn send_iq(&self, to: Option<Jid>, data: IqRequest) -> Result<IqResponse, IqFailure> {
        let (tx, rx) = oneshot::channel();
        let req = Request::SendIq {
            to,
            data,
            response: tx,
        };

        match self.cmdq.write().await.send(req) {
            Ok(_) => (),
            Err(_) => return Err(IqFailure::SendError(error_foo())),
        };
        match rx.await {
            Ok(v) => v,
            Err(_) => return Err(IqFailure::SendError(error_foo())),
        }
    }

    pub async fn send_message(&mut self, message: Message) -> io::Result<()> {
        let (tx, rx) = oneshot::channel();
        let req = Request::SendMessage {
            message,
            response: tx,
        };

        match self.cmdq.write().await.send(req) {
            Ok(()) => (),
            Err(_) => return Err(error_foo()),
        };
        match rx.await {
            Ok(v) => v,
            Err(_) => return Err(error_foo()),
        }
    }

    pub async fn send_presence(&self, presence: Presence) -> io::Result<()> {
        let (tx, rx) = oneshot::channel();
        let req = Request::SendPresence {
            presence,
            response: tx,
        };

        match self.cmdq.write().await.send(req) {
            Ok(()) => (),
            Err(_) => return Err(error_foo()),
        };
        match rx.await {
            Ok(v) => v,
            Err(_) => return Err(error_foo()),
        }
    }

    pub fn misc_receiver(&mut self) -> Arc<RwLock<mpsc::UnboundedReceiver<NonTransactional>>> {
        Arc::clone(&self.miscq)
    }

    pub fn events(&mut self) -> Arc<RwLock<mpsc::UnboundedReceiver<Event>>> {
        Arc::clone(&self.eventq)
    }

    // TODO: Old API, remove? Readapt?
    pub async fn join_room<'a>(&mut self, settings: muc::room::JoinRoomSettings<'a>) {
        muc::room::join_room(self, settings).await
    }

    /// Request to leave a chatroom.
    ///
    /// If successful, an [Event::RoomLeft] event will be produced. This method does not remove the room
    /// from bookmarks nor remove the autojoin flag. See [muc::room::leave_room] for more information.
    pub async fn leave_room<'a>(&mut self, settings: muc::room::LeaveRoomSettings<'a>) {
        muc::room::leave_room(self, settings).await
    }

    pub async fn send_stanza(&self, _stanza: Stanza) -> Result<(), Error> {
        Ok(())
    }

    pub async fn send_raw_message<'a>(&mut self, settings: message::send::RawMessageSettings<'a>) {
        message::send::send_raw_message(self, settings).await
    }

    pub async fn send_room_message<'a>(&mut self, settings: muc::room::RoomMessageSettings<'a>) {
        muc::room::send_room_message(self, settings).await
    }

    pub async fn send_room_private_message<'a>(
        &mut self,
        settings: muc::private_message::RoomPrivateMessageSettings<'a>,
    ) {
        muc::private_message::send_room_private_message(self, settings).await
    }

    pub async fn upload_file_with(&mut self, service: &str, path: &Path) {
        upload::send::upload_file_with(self, service, path).await
    }

    /// Get the bound jid of the client.
    ///
    /// If the client is not connected, this will be None.
    pub fn bound_jid(&self) -> Option<&Jid> {
        // self.client.bound_jid()
        None
    }
}
