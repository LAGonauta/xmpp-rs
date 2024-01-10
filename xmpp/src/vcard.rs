use crate::avatar_store::{AvatarStoreBackend, CacheStatus, StoreResult};
use crate::parsers::iq::Iq;
use crate::parsers::vcard::VCard;
use crate::parsers::vcard_update::VCardUpdate;
use crate::Event;
use crate::{Agent, BareJid, Element, Jid};
use tokio_xmpp::connect::ServerConnector;

/// Handle an incoming vCard
pub async fn handle_vcard<AS: AvatarStoreBackend, C: ServerConnector>(
    agent: &mut Agent<AS, C>,
    from: &Jid,
    payload: Element,
) -> Vec<Event<AS::Key>> {
    let mut events = vec![];

    // Check if the user enabled the avatar store
    let store = if let Some(ref mut store) = agent.avatar_store {
        store
    } else {
        // The user didn't enable the avatar store, so we can't do anything.
        return events;
    };

    // Parse the vCard
    let vcard = if let Ok(vcard) = VCard::try_from(payload) {
        vcard
    } else {
        panic!("Received invalid vCard from {}", from);
    };

    let photo = if let Some(photo) = vcard.photo {
        photo
    } else {
        // No photo, so we can't do anything.
        return events;
    };

    let type_ = photo.type_.data;

    // Try to store the avatar; this involves checking the hash.
    match store
        .store_avatar_checked(&from, photo.binval.data, &type_)
        .await
    {
        // We got a key, so the avatar was stored.
        Ok(StoreResult::Stored(key)) => {
            // Emit an event.
            events.push(Event::AvatarUpdated(from.clone().into(), Some(key)));
        }
        // This doesn't match the hash, so we don't need to do anything.
        Ok(StoreResult::HashMismatch) => {
            error!("Avatar hash mismatch for {}", from);
        }
        // There was no hash; why did we get this data?
        Ok(StoreResult::NoHashForJid) => {
            error!("No expected hash for {}", from);
        }
        // The backend errored out; this is probably a bug so we panic.
        Err(e) => {
            panic!("Error storing avatar for {}: {}", from, e);
        }
    }

    // Return the list of events.
    events
}

/// Handle an incoming vCard update
pub async fn handle_vcard_update<AS: AvatarStoreBackend, C: ServerConnector>(
    agent: &mut Agent<AS, C>,
    events: &mut Vec<Event<AS::Key>>,
    from: &BareJid,
    payload: Element,
) {
    // Parse the vCard update
    let VCardUpdate { photo } = match VCardUpdate::try_from(payload) {
        Ok(vcard_update) => vcard_update,
        Err(e) => {
            panic!("Error parsing vcard update: {}", e);
        }
    };

    // Check if the user enabled the avatar store
    let store = match agent.avatar_store {
        Some(ref mut store) => store,
        None => return, // The user didn't enable the avatar store, so we can't do anything.
    };

    // Handle the case where the hash was unset.
    let hash = if let Some(hash) = photo.map(|p| p.data) {
        hash
    } else {
        // The avatar was unset.
        events.push(Event::AvatarUpdated(from.clone().into(), None));
        return;
    };

    // Check the cache status.
    match store
        .backend
        .avatar_in_cache(&from.clone().into(), &hash)
        .await
    {
        CacheStatus::InCache(key) => {
            events.push(Event::AvatarUpdated(from.clone().into(), Some(key)));
        }
        CacheStatus::ErrorOnFetch => {
            error!("Avater update for {} received but there was an error last time we tried to fetch it.", from);
        }
        CacheStatus::NotInCache => {
            let iq = Iq::from_get("get_vcard", VCard { photo: None })
                .with_to(from.clone().into())
                .with_from(agent.client.bound_jid().unwrap().clone());

            // TODO: we shoud validate the hash length.
            store.set_expected_hash(
                from.clone().into(),
                hash.try_into().expect("Wrong length of SHA1."),
            );

            if let Err(e) = agent.client.send_stanza(iq.into()).await {
                error!("Error while sending Iq stanza: {}", e);
            }
        }
    }
}
