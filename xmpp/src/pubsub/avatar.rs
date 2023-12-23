// Copyright (c) 2019 Emmanuel Gil Peyrot <linkmauve@linkmauve.fr>
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::{Agent, DataStoreError, Event, TableID, TableKey};
use tokio_xmpp::parsers::{
    avatar::{Data, Metadata},
    iq::Iq,
    ns,
    pubsub::{
        event::Item,
        pubsub::{Items, PubSub},
        NodeName,
    },
    sha1::{Digest, Sha1},
    Jid,
};

pub(crate) async fn handle_metadata_pubsub_event(
    from: &Jid,
    agent: &mut Agent,
    items: Vec<Item>,
) -> Vec<Event> {
    let mut events = Vec::new();
    for item in items {
        let payload = item.payload.clone().unwrap();
        if payload.is("metadata", ns::AVATAR_METADATA) {
            match Metadata::try_from(payload) {
                Ok(metadata) => {
                    for info in metadata.infos {
                        // TODO: error handling
                        let avatar_store = agent
                            .store
                            .table(&TableID::Avatar)
                            .await
                            .expect("Failed to open avatar table");
                        let avatar_id = &*info.id.to_hex();
                        // Check if entry exists
                        if let Ok(true) = avatar_store.has(&avatar_id).await {
                            if let Ok(file_length) = avatar_store.len(&avatar_id).await {
                                // Hash was checked when saving, no need to check again.
                                // But check file length for detect truncated write (poweroff)
                                // TODO: Maybe don't check length for more speed?
                                if info.bytes as u64 == file_length {
                                    let table_key =
                                        TableKey::new(TableID::Avatar, avatar_id.to_string());
                                    events.push(Event::AvatarRetrieved(from.clone(), table_key));
                                    continue;
                                }
                            }
                        }
                        let iq = download_avatar(from);
                        let _ = agent.client.send_stanza(iq.into()).await;
                    }
                }

                Err(e) => error!("Error parsing avatar metadata: {}", e),
            }
        }
    }
    events
}

fn download_avatar(from: &Jid) -> Iq {
    Iq::from_get(
        "coucou",
        PubSub::Items(Items {
            max_items: None,
            node: NodeName(String::from(ns::AVATAR_DATA)),
            subid: None,
            items: Vec::new(),
        }),
    )
    .with_to(from.clone())
}

// The return value of this function will be simply pushed to a Vec in the caller function,
// so it makes no sense to allocate a Vec here - we're lazy instead
// NOTE: This is only called on avatars namespace
pub(crate) async fn handle_data_pubsub_iq<'a>(
    from: &'a Jid,
    items: &'a Items,
    agent: &mut Agent,
) -> impl IntoIterator<Item = Event> + 'a {
    let from = from.clone();

    let mut events = vec![];
    for item in items.items.iter() {
        match (&item.id, &item.payload) {
            (Some(id), Some(payload)) => {
                let data = Data::try_from(payload.clone()).unwrap();

                // Try to save. We have None if there is a hash mismatch
                // TODO: error handling
                if let Some(table_key) = try_save_avatar(agent, &from, id.0.clone(), &data.data)
                    .await
                    .unwrap()
                {
                    events.push(Event::AvatarRetrieved(from.clone(), table_key));
                }
            }
            _ => {}
        }
    }

    events
}

/// Try save a received avatar to the DataStore
///
/// Does nothing if the hash does not match the id
pub async fn try_save_avatar(
    agent: &mut Agent,
    from: &Jid,
    id: String,
    data: &[u8],
) -> Result<Option<TableKey>, DataStoreError> {
    let mut hasher = Sha1::new();
    hasher.update(data);
    let hasher = hasher.finalize();
    // let data_hash = Digest::digest(hasher).to_string();
    let data_hash = format!("{:x}", hasher);

    if id != data_hash {
        warn!(
            "Received avatar id {} from {} with wrong SHA1 hash: {}",
            id, from, data_hash
        );
        return Ok(None);
    }

    let table_key = TableKey::new(TableID::Avatar, id.to_string());
    agent.store.set_in_table(&table_key, data).await?;

    Ok(Some(table_key))
}
