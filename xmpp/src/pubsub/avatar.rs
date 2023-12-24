// Copyright (c) 2019 Emmanuel Gil Peyrot <linkmauve@linkmauve.fr>
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::{
    store::{DataStoreError, Table, TableKey},
    Agent, Event,
};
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

// NOTE: This function is called when:
// - in pubsub::handle_event, a PubsubEvent::PublishedItems matches ns::AVATAR_METADATA
// - called by Agent::handle_message, when a message has a payload with ns::PUBSUB_EVENT
// - called by Agent::wait_for_events when element is <message>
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
                            .table(&Table::Avatar)
                            .await
                            .expect("Failed to open avatar table");
                        let avatar_id = info.id.to_hex();
                        // Check if entry exists
                        if let Ok(true) = avatar_store.has(&avatar_id).await {
                            if let Ok(file_length) = avatar_store.len(&avatar_id).await {
                                // Hash was checked when saving, no need to check again.
                                // But check file length for detect truncated write (poweroff)
                                // TODO: Maybe don't check length for more speed?
                                if info.bytes as u64 == file_length {
                                    let table_key =
                                        TableKey::new(Table::Avatar, avatar_id.to_string());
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
// NOTE: This function is called when:
// - in pubsub::handle_iq_result, ns::AVATAR_DATA is matched
// - called by Agent::handle_iq when IqType::Result and ns::PUBSUB is matched
// - called by Agent::wait_for_events when element is <iq>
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

                // Try to save. We have Ok(Err(hash)) if hashes don't match
                // TODO: error handling
                match try_save_avatar(agent, &id.0, &data.data).await.unwrap() {
                    Ok(table_key) => {
                        events.push(Event::AvatarRetrieved(from.clone(), table_key));
                    }
                    Err(actual_hash) => {
                        // Hash mismatch
                        warn!(
                            "Received avatar id {} from {} with wrong SHA1 hash: {}",
                            &id.0, &from, actual_hash
                        );
                    }
                }
            }
            _ => {}
        }
    }

    events
}

/// Try save a received avatar to the DataStore
///
/// Returns outer DataStoreError if the store call failed
/// Returns inner String with actual hash if data does not match `sha1_hash`
/// Returns Ok(Ok(TableKey)) when successful.
pub async fn try_save_avatar(
    agent: &mut Agent,
    sha1_hash: &str,
    data: &[u8],
) -> Result<Result<TableKey, String>, DataStoreError> {
    let mut hasher = Sha1::new();
    hasher.update(data);
    let hasher = hasher.finalize();
    let data_hash = format!("{:x}", hasher);

    if sha1_hash != data_hash {
        return Ok(Err(data_hash));
    }

    let table_key = TableKey::new(Table::Avatar, sha1_hash.to_string());
    agent.store.set_in_table(&table_key, data).await?;

    Ok(Ok(table_key))
}
