// Copyright (c) 2023 xmpp-rs contributors.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use env_logger;
use std::collections::HashMap;
use std::env::args;
use std::str::FromStr;
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio_xmpp::parsers::{message::MessageType, BareJid, Jid};
use xmpp::{
    store::{DataStore, DataStoreError, DataStoreTable, Table},
    ClientBuilder, ClientFeature, ClientType, Event,
};

#[derive(Clone, Debug)]
struct MemoryStore {
    tables: Arc<RwLock<HashMap<Table, MemoryTable>>>,
}

impl MemoryStore {
    pub fn new() -> MemoryStore {
        MemoryStore {
            tables: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

#[async_trait::async_trait]
impl DataStore for MemoryStore {
    async fn table(&self, table_id: &Table) -> Result<Box<dyn DataStoreTable>, DataStoreError> {
        if let Some(t) = self.tables.read().await.get(table_id) {
            Ok(Box::new(t.clone()))
        } else {
            let mut tables = self.tables.write().await;
            let t = MemoryTable::new();
            tables.insert(table_id.clone(), t.clone());
            Ok(Box::new(t))
        }
    }
}

#[derive(Clone, Debug)]
struct MemoryTable {
    entries: Arc<RwLock<HashMap<String, Vec<u8>>>>,
}

impl MemoryTable {
    pub fn new() -> MemoryTable {
        MemoryTable {
            entries: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

#[async_trait::async_trait]
impl DataStoreTable for MemoryTable {
    async fn has(&self, key: &str) -> Result<bool, DataStoreError> {
        Ok(self.entries.read().await.contains_key(key))
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>, DataStoreError> {
        // TODO: get rid of clone here
        Ok(self.entries.read().await.get(key).unwrap().clone())
    }

    async fn set(&mut self, key: &str, value: &[u8]) -> Result<(), DataStoreError> {
        self.entries
            .write()
            .await
            .insert(key.to_string(), value.to_vec());
        Ok(())
    }

    async fn len(&self, key: &str) -> Result<u64, DataStoreError> {
        Ok(self.entries.read().await.get(key).unwrap().len() as u64)
    }

    async fn delete(&mut self, key: &str) -> Result<(), DataStoreError> {
        let _ = self.entries.write().await.remove(key).unwrap();
        Ok(())
    }

    async fn delete_all(&mut self) -> Result<(), DataStoreError> {
        Ok(self.entries.write().await.clear())
    }
}

#[tokio::main]
async fn main() -> Result<(), Option<()>> {
    env_logger::init();

    let args: Vec<String> = args().collect();
    if args.len() != 3 {
        println!("Usage: {} <jid> <password>", args[0]);
        return Err(None);
    }

    let jid = BareJid::from_str(&args[1]).expect(&format!("Invalid JID: {}", &args[1]));
    let password = &args[2];

    // Client instance
    let mut client = ClientBuilder::new(jid, password)
        .set_client(ClientType::Bot, "xmpp-rs")
        .set_website("https://gitlab.com/xmpp-rs/xmpp-rs")
        .set_default_nick("bot")
        .enable_feature(ClientFeature::Avatars)
        .enable_feature(ClientFeature::ContactList)
        .enable_feature(ClientFeature::JoinRooms)
        .set_store(MemoryStore::new())
        .build()
        .await;

    while let Some(events) = client.wait_for_events().await {
        for event in events {
            match event {
                Event::Online => {
                    println!("Online.");
                }
                Event::Disconnected(e) => {
                    println!("Disconnected because of {}.", e);
                    return Err(None);
                }
                Event::ContactAdded(contact) => {
                    println!("Contact {} added.", contact.jid);
                }
                Event::ContactRemoved(contact) => {
                    println!("Contact {} removed.", contact.jid);
                }
                Event::ContactChanged(contact) => {
                    println!("Contact {} changed.", contact.jid);
                }
                Event::ChatMessage(_id, jid, body) => {
                    println!("Message from {}: {}", jid, body.0);
                }
                Event::JoinRoom(jid, conference) => {
                    println!("Joining room {} ({:?})…", jid, conference.name);
                    client
                        .join_room(
                            jid,
                            conference.nick,
                            conference.password,
                            "en",
                            "Yet another bot!",
                        )
                        .await;
                }
                Event::LeaveRoom(jid) => {
                    println!("Leaving room {}…", jid);
                }
                Event::LeaveAllRooms => {
                    println!("Leaving all rooms…");
                }
                Event::RoomJoined(jid) => {
                    println!("Joined room {}.", jid);
                    client
                        .send_message(Jid::Bare(jid), MessageType::Groupchat, "en", "Hello world!")
                        .await;
                }
                Event::RoomLeft(jid) => {
                    println!("Left room {}.", jid);
                }
                Event::RoomMessage(_id, jid, nick, body) => {
                    println!("Message in room {} from {}: {}", jid, nick, body.0);
                }
                Event::AvatarRetrieved(jid, path) => {
                    println!("Received avatar for {} in {:?}.", jid, path);
                }
                _ => (),
            }
        }
    }

    Ok(())
}
