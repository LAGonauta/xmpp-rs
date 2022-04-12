// Copyright (c) 2019 Emmanuel Gil Peyrot <linkmauve@linkmauve.fr>
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#![deny(bare_trait_objects)]

mod iq;
mod pubsub;

use futures::stream::FuturesUnordered;
use futures::stream::StreamExt;
use iq::{IqFuture, IqHandler};
use rand::Rng;
use std::cell::RefCell;
use std::convert::TryFrom;
use std::rc::Rc;
use tokio::task::JoinHandle;
use tokio_xmpp::{AsyncClient as TokioXmppClient, Event as TokioXmppEvent};
use xmpp_parsers::{
    bookmarks2::Conference,
    caps::{compute_disco, hash_caps, Caps},
    disco::{DiscoInfoQuery, DiscoInfoResult, Feature, Identity},
    hashes::Algo,
    iq::{Iq, IqType},
    message::{Body, Message, MessageType},
    muc::{
        user::{MucUser, Status},
        Muc,
    },
    ns,
    presence::{Presence, Type as PresenceType},
    pubsub::pubsub::{Items, PubSub},
    roster::{Item as RosterItem, Roster},
    stanza_error::{DefinedCondition, ErrorType, StanzaError},
    BareJid, FullJid, Jid,
};

#[macro_use]
extern crate log;

pub type Error = tokio_xmpp::Error;

#[derive(Debug)]
pub enum ClientType {
    Bot,
    Pc,
}

impl Default for ClientType {
    fn default() -> Self {
        ClientType::Bot
    }
}

impl ToString for ClientType {
    fn to_string(&self) -> String {
        String::from(match self {
            ClientType::Bot => "bot",
            ClientType::Pc => "pc",
        })
    }
}

#[derive(PartialEq)]
pub enum ClientFeature {
    #[cfg(feature = "avatars")]
    Avatars,
    ContactList,
    JoinRooms,
}

pub type RoomNick = String;

#[derive(Debug)]
pub enum Event {
    Online,
    Disconnected,
    ContactAdded(RosterItem),
    ContactRemoved(RosterItem),
    ContactChanged(RosterItem),
    #[cfg(feature = "avatars")]
    AvatarRetrieved(Jid, String),
    ChatMessage(BareJid, Body),
    JoinRoom(BareJid, Conference),
    LeaveRoom(BareJid),
    LeaveAllRooms,
    RoomJoined(BareJid),
    RoomLeft(BareJid),
    RoomMessage(BareJid, RoomNick, Body),
}

#[derive(Default)]
pub struct ClientBuilder<'a> {
    jid: &'a str,
    password: &'a str,
    website: String,
    default_nick: String,
    lang: Vec<String>,
    disco: (ClientType, String),
    features: Vec<ClientFeature>,
}

impl ClientBuilder<'_> {
    pub fn new<'a>(jid: &'a str, password: &'a str) -> ClientBuilder<'a> {
        ClientBuilder {
            jid,
            password,
            website: String::from("https://gitlab.com/xmpp-rs/tokio-xmpp"),
            default_nick: String::from("xmpp-rs"),
            lang: vec![String::from("en")],
            disco: (ClientType::default(), String::from("tokio-xmpp")),
            features: vec![],
        }
    }

    pub fn set_client(mut self, type_: ClientType, name: &str) -> Self {
        self.disco = (type_, String::from(name));
        self
    }

    pub fn set_website(mut self, url: &str) -> Self {
        self.website = String::from(url);
        self
    }

    pub fn set_default_nick(mut self, nick: &str) -> Self {
        self.default_nick = String::from(nick);
        self
    }

    pub fn set_lang(mut self, lang: Vec<String>) -> Self {
        self.lang = lang;
        self
    }

    pub fn enable_feature(mut self, feature: ClientFeature) -> Self {
        self.features.push(feature);
        self
    }

    fn make_disco(&self) -> DiscoInfoResult {
        let identities = vec![Identity::new(
            "client",
            self.disco.0.to_string(),
            "en",
            self.disco.1.to_string(),
        )];
        let mut features = vec![Feature::new(ns::DISCO_INFO)];
        #[cfg(feature = "avatars")]
        {
            if self.features.contains(&ClientFeature::Avatars) {
                features.push(Feature::new(format!("{}+notify", ns::AVATAR_METADATA)));
            }
        }
        if self.features.contains(&ClientFeature::JoinRooms) {
            features.push(Feature::new(format!("{}+notify", ns::BOOKMARKS2)));
        }
        DiscoInfoResult {
            node: None,
            identities,
            features,
            extensions: vec![],
        }
    }

    pub fn build(self) -> Result<Agent, Error> {
        let client = TokioXmppClient::new(self.jid, self.password)?;
        Ok(self.build_impl(client)?)
    }

    // This function is meant to be used for testing build
    pub(crate) fn build_impl(self, client: TokioXmppClient) -> Result<Agent, Error> {
        let disco = self.make_disco();
        let node = self.website;

        let agent = Agent {
            client,
            default_nick: Rc::new(RefCell::new(self.default_nick)),
            lang: Rc::new(self.lang),
            disco,
            node,
            iq_handler: Default::default(),
            tasks: Default::default(),
        };

        Ok(agent)
    }
}

pub struct Agent {
    client: TokioXmppClient,
    default_nick: Rc<RefCell<String>>,
    lang: Rc<Vec<String>>,
    disco: DiscoInfoResult,
    node: String,
    iq_handler: IqHandler,
    tasks: FuturesUnordered<JoinHandle<Vec<Event>>>,
}

fn make_id() -> String {
    let id: u64 = rand::thread_rng().gen();
    format!("{}", id)
}

impl Agent {
    pub async fn join_room(
        &mut self,
        room: BareJid,
        nick: Option<String>,
        password: Option<String>,
        lang: &str,
        status: &str,
    ) {
        let mut muc = Muc::new();
        if let Some(password) = password {
            muc = muc.with_password(password);
        }

        let nick = nick.unwrap_or_else(|| self.default_nick.borrow().clone());
        let room_jid = room.with_resource(nick);
        let mut presence = Presence::new(PresenceType::None).with_to(Jid::Full(room_jid));
        presence.add_payload(muc);
        presence.set_status(String::from(lang), String::from(status));
        let _ = self.client.send_stanza(presence.into()).await;
    }

    pub async fn send_message(
        &mut self,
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
        let _ = self.client.send_stanza(message.into()).await;
    }

    fn make_initial_presence(disco: &DiscoInfoResult, node: &str) -> Presence {
        let caps_data = compute_disco(disco);
        let hash = hash_caps(&caps_data, Algo::Sha_1).unwrap();
        let caps = Caps::new(node, hash);

        let mut presence = Presence::new(PresenceType::None);
        presence.add_payload(caps);
        presence
    }

    async fn handle_iq(&mut self, iq: Iq) {
        if let IqType::Get(payload) = iq.payload {
            if payload.is("query", ns::DISCO_INFO) {
                let query = DiscoInfoQuery::try_from(payload);
                match query {
                    Ok(query) => {
                        let mut disco_info = self.disco.clone();
                        disco_info.node = query.node;
                        let iq = Iq::from_result(iq.id, Some(disco_info))
                            .with_to(iq.from.unwrap())
                            .into();
                        let _ = self.client.send_stanza(iq).await;
                    }
                    Err(err) => {
                        let error = StanzaError::new(
                            ErrorType::Modify,
                            DefinedCondition::BadRequest,
                            "en",
                            &format!("{}", err),
                        );
                        let iq = Iq::from_error(iq.id, error)
                            .with_to(iq.from.unwrap())
                            .into();
                        let _ = self.client.send_stanza(iq).await;
                    }
                }
            } else {
                // We MUST answer unhandled get iqs with a service-unavailable error.
                let error = StanzaError::new(
                    ErrorType::Cancel,
                    DefinedCondition::ServiceUnavailable,
                    "en",
                    "No handler defined for this kind of iq.",
                );
                let iq = Iq::from_error(iq.id, error)
                    .with_to(iq.from.unwrap())
                    .into();
                let _ = self.client.send_stanza(iq).await;
            }
        } else if let IqType::Result(_) = iq.payload {
            self.iq_handler.received_result(iq);
        } else if let IqType::Error(_) = iq.payload {
            self.iq_handler.received_result(iq);
        } else if let IqType::Set(_) = iq.payload {
            // We MUST answer unhandled set iqs with a service-unavailable error.
            let error = StanzaError::new(
                ErrorType::Cancel,
                DefinedCondition::ServiceUnavailable,
                "en",
                "No handler defined for this kind of iq.",
            );
            let iq = Iq::from_error(iq.id, error)
                .with_to(iq.from.unwrap())
                .into();
            let _ = self.client.send_stanza(iq).await;
        }
    }

    async fn handle_message(&mut self, message: Message) -> Vec<Event> {
        let mut events = vec![];
        let from = message.from.clone().unwrap();
        let langs: Vec<&str> = self.lang.iter().map(String::as_str).collect();
        match message.get_best_body(langs) {
            Some((_lang, body)) => match message.type_ {
                MessageType::Groupchat => {
                    let event = Event::RoomMessage(
                        from.clone().into(),
                        FullJid::try_from(from.clone()).unwrap().resource,
                        body.clone(),
                    );
                    events.push(event)
                }
                MessageType::Chat | MessageType::Normal => {
                    let event = Event::ChatMessage(from.clone().into(), body.clone());
                    events.push(event)
                }
                _ => (),
            },
            None => (),
        }
        for child in message.payloads {
            if child.is("event", ns::PUBSUB_EVENT) {
                let new_events = pubsub::handle_event(&from, child, self).await;
                events.extend(new_events);
            }
        }

        events
    }

    async fn handle_presence(&mut self, presence: Presence) -> Vec<Event> {
        let mut events = vec![];
        let from: BareJid = match presence.from.clone().unwrap() {
            Jid::Full(FullJid { node, domain, .. }) => BareJid { node, domain },
            Jid::Bare(bare) => bare,
        };
        for payload in presence.payloads.into_iter() {
            let muc_user = match MucUser::try_from(payload) {
                Ok(muc_user) => muc_user,
                _ => continue,
            };
            for status in muc_user.status.into_iter() {
                if status == Status::SelfPresence {
                    events.push(Event::RoomJoined(from.clone()));
                    break;
                }
            }
        }

        events
    }

    pub async fn iq_request(&mut self, iq: Iq) -> IqFuture {
        let fut = self.iq_handler.request(iq.id.clone());
        let _ = self.client.send_stanza(iq.into()).await;
        fut
    }

    pub async fn wait_for_events(&mut self) -> Option<Vec<Event>> {
        tokio::select! {
            next_res = self.tasks.next(), if !self.tasks.is_empty() => {
                Some(next_res.unwrap().unwrap())
            }
            next_res = self.client.next() => {
                let event = match next_res {
                    None => return None,
                    Some(event) => event,
                };

                let mut events = Vec::new();
                match event {
                    TokioXmppEvent::Online { resumed: false, .. } => {
                        let presence = Self::make_initial_presence(&self.disco, &self.node).into();
                        let _ = self.client.send_stanza(presence).await;
                        events.push(Event::Online);
                        // TODO: only send this when the ContactList feature is enabled.
                        {
                            let req = Iq::from_get(make_id(), Roster { ver: None, items: vec![] });
                            let resp_fut = self.iq_request(req).await;
                            self.tasks.push(tokio::task::spawn(async {
                                let mut events = Vec::new();
                                let iq = resp_fut.await;
                                match iq.payload {
                                    IqType::Result(Some(payload)) if payload.is("query", ns::ROSTER) && iq.from.is_none() => {
                                        let roster = Roster::try_from(payload).unwrap();
                                        for item in roster.items.into_iter() {
                                            events.push(Event::ContactAdded(item));
                                        }
                                    },
                                    _ => warn!("invalid response to roster request")
                                }
                                events
                            }));
                        }

                        // TODO: only send this when the JoinRooms feature is enabled.
                        {
                            let req = Iq::from_get(make_id(), PubSub::Items(Items::new(ns::BOOKMARKS2)));
                            let resp_fut = self.iq_request(req).await;
                            self.tasks.push(tokio::task::spawn(async {
                                let iq = resp_fut.await;
                                pubsub::handle_bookmarks_result(iq)
                            }));
                        }
                    }
                    TokioXmppEvent::Online { resumed: true, .. } => {}
                    TokioXmppEvent::Disconnected(_) => {
                        events.push(Event::Disconnected);
                    }
                    TokioXmppEvent::Stanza(elem) => {
                        if elem.is("iq", "jabber:client") {
                            let iq = Iq::try_from(elem).unwrap();
                            self.handle_iq(iq).await;
                        } else if elem.is("message", "jabber:client") {
                            let message = Message::try_from(elem).unwrap();
                            let new_events = self.handle_message(message).await;
                            events.extend(new_events);
                        } else if elem.is("presence", "jabber:client") {
                            let presence = Presence::try_from(elem).unwrap();
                            let new_events = self.handle_presence(presence).await;
                            events.extend(new_events);
                        } else if elem.is("error", "http://etherx.jabber.org/streams") {
                            println!("Received a fatal stream error: {}", String::from(&elem));
                        } else {
                            panic!("Unknown stanza: {}", String::from(&elem));
                        }
                    }
                }

                Some(events)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Agent, ClientBuilder, ClientFeature, ClientType, Event};
    use tokio_xmpp::AsyncClient as TokioXmppClient;

    #[tokio::test]
    async fn test_simple() {
        let client = TokioXmppClient::new("foo@bar", "meh").unwrap();

        // Client instance
        let client_builder = ClientBuilder::new("foo@bar", "meh")
            .set_client(ClientType::Bot, "xmpp-rs")
            .set_website("https://gitlab.com/xmpp-rs/xmpp-rs")
            .set_default_nick("bot")
            .enable_feature(ClientFeature::Avatars)
            .enable_feature(ClientFeature::ContactList);

        let mut agent: Agent = client_builder.build_impl(client).unwrap();

        while let Some(events) = agent.wait_for_events().await {
            assert!(match events[0] {
                Event::Disconnected => true,
                _ => false,
            });
            assert_eq!(events.len(), 1);
            break;
        }
    }
}
