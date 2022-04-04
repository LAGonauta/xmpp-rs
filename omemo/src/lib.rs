pub mod store;

use libsignal_protocol::{
    message_decrypt, message_encrypt, process_prekey_bundle, CiphertextMessage,
    IdentityKey as SignalIdentityKey, IdentityKeyStore, KeyPair, PreKeyBundle, PreKeyRecord,
    PreKeySignalMessage, PreKeyStore, ProtocolAddress, PublicKey, SessionStore, SignalMessage,
    SignalProtocolError, SignedPreKeyRecord, SignedPreKeyStore,
};
use log::info;
use xmpp_parsers::data_forms::{DataForm, DataFormType, Field, FieldType};
use xmpp_parsers::iq::Iq;
use xmpp_parsers::legacy_omemo::*;
use xmpp_parsers::message::{Body, Message, MessageType};
use xmpp_parsers::ns;
use xmpp_parsers::pubsub::pubsub::{Item, Items, PubSub, Publish, PublishOptions};
use xmpp_parsers::pubsub::{Item as PubSubItem, ItemId, NodeName};
use xmpp_parsers::{BareJid, Element, Jid};

use crate::store::SledSignalProtocolStore;
use rand::prelude::SliceRandom;
use rand::Rng;
use ring::aead;
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error as ThisError;

#[derive(ThisError, Debug)]
pub enum OmemoError {
    #[error("{0}")]
    Db(#[from] store::DbError),
    #[error("{0}")]
    Signal(#[from] SignalProtocolError),
    #[error("AES encryption")]
    Aes,
    #[error("Invalid message data")]
    InvalidMessage,
    #[error("Invalid bundle data")]
    InvalidBundle,
    #[error("Invalid device list data")]
    InvalidDeviceList,
    #[error(
        "We didn't get our own device list. Make sure your server fully supports PEP (XEP 0163)."
    )]
    NoOwnDeviceList,
}

pub type OmemoResult<T = ()> = Result<T, OmemoError>;

pub struct Omemo {
    store: SledSignalProtocolStore,
    own_jid: BareJid,
    device_lists: HashMap<BareJid, Vec<u32>>,
    queued_messages: HashMap<BareJid, Vec<String>>,
}

fn make_id() -> String {
    let mut buf = [0u8; 16];
    rand::thread_rng().fill(&mut buf);
    hex::encode(&buf)
}

fn make_publish_options() -> PublishOptions {
    PublishOptions {
        form: Some(DataForm {
            type_: DataFormType::Submit,
            form_type: Some("http://jabber.org/protocol/pubsub#publish-options".to_string()),
            title: None,
            instructions: None,
            fields: vec![Field {
                var: String::from("pubsub#access_model"),
                type_: FieldType::ListSingle,
                label: None,
                required: false,
                options: vec![],
                values: vec![String::from("open")],
                media: vec![],
            }],
        }),
    }
}

impl Omemo {
    pub async fn new<P: AsRef<Path>>(path: P, own_jid: BareJid) -> OmemoResult<Self> {
        let store = SledSignalProtocolStore::open(path).await?;
        Ok(Self {
            store,
            own_jid,
            device_lists: HashMap::new(),
            queued_messages: HashMap::new(),
        })
    }

    pub async fn process_bundle(
        &mut self,
        from: &Jid,
        node: &str,
        mut items: Vec<PubSubItem>,
    ) -> OmemoResult<Vec<Element>> {
        let device_id: u32 = node
            .strip_prefix(&format!("{}:", ns::LEGACY_OMEMO_BUNDLES))
            .ok_or(OmemoError::InvalidBundle)?
            .parse()
            .map_err(|_| OmemoError::InvalidBundle)?;
        let bundle: Bundle = items
            .pop()
            .ok_or(OmemoError::InvalidBundle)?
            .payload
            .ok_or(OmemoError::InvalidBundle)?
            .try_into()
            .map_err(|_| OmemoError::InvalidBundle)?;

        let from = BareJid::from(from.clone());
        let own_device_id = self.own_device_id().await?;
        if from == self.own_jid && device_id == own_device_id {
            let mut responses = vec![];
            if let Some(changed) = self.make_bundle(Some(bundle)).await? {
                info!("publishing changed bundle");
                let node = NodeName(format!("{}:{}", ns::LEGACY_OMEMO_BUNDLES, own_device_id));
                let items = vec![Item(PubSubItem {
                    id: Some(ItemId("current".to_string())),
                    publisher: None,
                    payload: Some(changed.into()),
                })];
                let pubsub = PubSub::Publish {
                    publish: Publish { node, items },
                    publish_options: Some(make_publish_options()),
                };
                let resp = Iq::from_set(make_id(), pubsub).with_from(self.own_jid.clone().into());
                responses.push(resp.into());
            }
            return Ok(responses);
        }

        println!("process bundle {} {} {:?}", from, node, items);

        let prekeys = bundle.prekeys.ok_or(OmemoError::InvalidBundle)?;
        let identity_key = bundle.identity_key.ok_or(OmemoError::InvalidBundle)?;
        let signed_pre_key_public = bundle
            .signed_pre_key_public
            .ok_or(OmemoError::InvalidBundle)?;
        let signed_pre_key_signature = bundle
            .signed_pre_key_signature
            .ok_or(OmemoError::InvalidBundle)?;
        let signed_pre_key_id = signed_pre_key_public
            .signed_pre_key_id
            .ok_or(OmemoError::InvalidBundle)?;

        let mut rng = rand::rngs::OsRng;
        let pre_key = prekeys
            .keys
            .choose(&mut rng)
            .ok_or(OmemoError::InvalidBundle)?;

        let pre_key_bundle = PreKeyBundle::new(
            0,
            device_id,
            Some((pre_key.pre_key_id, PublicKey::deserialize(&pre_key.data)?)),
            signed_pre_key_id,
            PublicKey::deserialize(&signed_pre_key_public.data)?,
            signed_pre_key_signature.data.clone(),
            SignalIdentityKey::decode(&identity_key.data)?,
        )?;

        let address = ProtocolAddress::new(from.to_string(), device_id);
        process_prekey_bundle(
            &address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            &pre_key_bundle,
            &mut rng,
            None,
        )
        .await?;

        let mut requests = vec![];
        if self.request_missing_bundles(&from).await?.len() == 0 {
            if let Some(queued_messages) = self.queued_messages.remove(&from) {
                for message in queued_messages {
                    requests.push(self.send_now(message, from.clone()).await?);
                }
            }
        }
        Ok(requests)
    }

    async fn request_missing_bundles(&mut self, to: &BareJid) -> OmemoResult<Vec<Element>> {
        let mut requests = vec![];

        let own_device_id = self.own_device_id().await?;
        let own_devices = self
            .device_lists
            .get(&self.own_jid)
            .ok_or(OmemoError::NoOwnDeviceList)?;
        let contact_devices = match self.device_lists.get(to) {
            Some(devices) => devices,
            None => {
                let pubsub = PubSub::Items(Items::new(ns::LEGACY_OMEMO_DEVICELIST));
                let get_device_list = Iq::from_get(make_id(), pubsub).with_to(to.clone().into());
                return Ok(vec![get_device_list.into()]);
            }
        };
        for device in own_devices {
            if *device == own_device_id {
                continue;
            }
            let address = ProtocolAddress::new(self.own_jid.to_string(), *device);
            if self
                .store
                .session_store
                .load_session(&address, None)
                .await?
                .is_none()
            {
                let node = format!("{}:{}", ns::LEGACY_OMEMO_BUNDLES, device);
                let pubsub = PubSub::Items(Items::new(&node));
                let get_device_bundle =
                    Iq::from_get(make_id(), pubsub).with_to(self.own_jid.clone().into());
                requests.push(get_device_bundle.into());
            }
        }
        for device in contact_devices {
            let address = ProtocolAddress::new(to.to_string(), *device);
            if self
                .store
                .session_store
                .load_session(&address, None)
                .await?
                .is_none()
            {
                let node = format!("{}:{}", ns::LEGACY_OMEMO_BUNDLES, device);
                let pubsub = PubSub::Items(Items::new(&node));
                let get_device_bundle = Iq::from_get(make_id(), pubsub).with_to(to.clone().into());
                requests.push(get_device_bundle.into());
            }
        }
        Ok(requests)
    }

    pub async fn process_devicelist(
        &mut self,
        from: &Jid,
        mut items: Vec<PubSubItem>,
    ) -> OmemoResult<Vec<Element>> {
        let from = BareJid::from(from.clone()); // maybe this should error if it was a FullJid?
        let mut device_list = DeviceList::try_from(
            items
                .pop()
                .ok_or(OmemoError::InvalidDeviceList)?
                .payload
                .ok_or(OmemoError::InvalidDeviceList)?,
        )
        .map_err(|_| OmemoError::InvalidDeviceList)?;
        self.device_lists.insert(
            from.clone(),
            device_list.devices.iter().map(|x| x.id).collect(),
        );

        let mut requests = vec![];

        if from == self.own_jid {
            let own_device_id = self.own_device_id().await?;
            if !device_list.devices.iter().any(|x| x.id == own_device_id) {
                if let Some(bundle) = self.make_bundle(None).await? {
                    info!("publishing initial bundle");
                    let node = NodeName(format!("{}:{}", ns::LEGACY_OMEMO_BUNDLES, own_device_id));
                    let items = vec![Item(PubSubItem {
                        id: Some(ItemId("current".to_string())),
                        publisher: None,
                        payload: Some(bundle.into()),
                    })];
                    let pubsub = PubSub::Publish {
                        publish: Publish { node, items },
                        publish_options: Some(make_publish_options()),
                    };
                    let resp =
                        Iq::from_set(make_id(), pubsub).with_from(self.own_jid.clone().into());
                    requests.push(resp.into());
                }
                {
                    device_list.devices.push(Device { id: own_device_id });
                    let node = NodeName(ns::LEGACY_OMEMO_DEVICELIST.to_string());
                    let items = vec![Item(PubSubItem {
                        id: Some(ItemId("current".to_string())),
                        publisher: None,
                        payload: Some(device_list.into()),
                    })];
                    let pubsub = PubSub::Publish {
                        publish: Publish { node, items },
                        publish_options: Some(make_publish_options()),
                    };
                    let resp =
                        Iq::from_set(make_id(), pubsub).with_from(self.own_jid.clone().into());
                    requests.push(resp.into());
                }
            } else {
                let node = format!("{}:{}", ns::LEGACY_OMEMO_BUNDLES, own_device_id);
                let pubsub = PubSub::Items(Items::new(&node));
                let get_device_bundle = Iq::from_get(make_id(), pubsub)
                    .with_from(self.own_jid.clone().into())
                    .with_to(from.clone().into());
                requests.push(get_device_bundle.into());
            }
        }

        let device_bundle_requests = self.request_missing_bundles(&from).await?;
        if device_bundle_requests.len() == 0 {
            // now we know that all sessions are already established, send any queued messages
            if let Some(queued_messages) = self.queued_messages.remove(&from) {
                for message in queued_messages {
                    requests.push(self.send_now(message, from.clone()).await?);
                }
            }
        } else {
            // only request the device bundles and establish a sessions if we have messages queued
            if self.queued_messages.contains_key(&from) {
                for req in device_bundle_requests {
                    requests.push(req);
                }
            }
        }

        Ok(requests)
    }

    pub async fn decrypt_message(
        &mut self,
        encrypted: Encrypted,
        from: BareJid,
    ) -> OmemoResult<(Vec<Element>, Option<String>)> {
        let own_device_id = self.own_device_id().await?;
        let key = match encrypted
            .header
            .keys
            .into_iter()
            .find(|x| x.rid == own_device_id)
        {
            Some(key) => key,
            None => return Ok((vec![], None)),
        };

        let remote_address = ProtocolAddress::new(from.to_string(), encrypted.header.sid);
        let ciphertext_message = match key.prekey {
            IsPreKey::False => {
                CiphertextMessage::SignalMessage(SignalMessage::try_from(key.data.as_slice())?)
            }
            IsPreKey::True => CiphertextMessage::PreKeySignalMessage(
                PreKeySignalMessage::try_from(key.data.as_slice())?,
            ),
        };
        let decrypted_key_and_tag = message_decrypt(
            &ciphertext_message,
            &remote_address,
            &mut self.store.session_store,
            &mut self.store.identity_store,
            &mut self.store.pre_key_store,
            &mut self.store.signed_pre_key_store,
            &mut rand::rngs::OsRng,
            None,
        )
        .await?;

        if let Some(payload) = encrypted.payload {
            if decrypted_key_and_tag.len() != 32 {
                return Err(OmemoError::InvalidMessage);
            }
            let split = decrypted_key_and_tag.split_at(16);
            let aes_key: [u8; 16] = split.0.try_into().unwrap();
            let tag: [u8; 16] = split.1.try_into().unwrap();
            let aes_iv: [u8; 12] = encrypted.header.iv.data[..]
                .try_into()
                .map_err(|_| OmemoError::InvalidMessage)?;

            let payload_len = payload.data.len();
            let mut data = payload.data;
            data.extend_from_slice(&tag[..]);

            {
                let key = aead::UnboundKey::new(&aead::AES_128_GCM, &aes_key)
                    .map_err(|_| OmemoError::Aes)?;
                let key = aead::LessSafeKey::new(key);
                key.open_in_place(
                    aead::Nonce::assume_unique_for_key(aes_iv),
                    aead::Aad::empty(),
                    &mut data,
                )
                .map_err(|_| OmemoError::Aes)?;
            }

            data.truncate(payload_len);

            Ok((
                vec![],
                Some(String::from_utf8(data).map_err(|_| OmemoError::InvalidMessage)?),
            ))
        } else {
            Ok((vec![], None))
        }

        // TODO check if we should send an empty message to keep the session alive
    }

    pub async fn send_encrypted_message(
        &mut self,
        payload_text: String,
        to: BareJid,
    ) -> OmemoResult<Vec<Element>> {
        let requests = self.request_missing_bundles(&to).await?;
        if requests.len() == 0 {
            Ok(vec![self.send_now(payload_text, to).await?])
        } else {
            let mut queued = self.queued_messages.remove(&to).unwrap_or(vec![]);
            queued.push(payload_text);
            self.queued_messages.insert(to, queued);
            Ok(requests)
        }
    }

    async fn send_now(&mut self, payload_text: String, to: BareJid) -> OmemoResult<Element> {
        let mut rng = rand::rngs::OsRng;
        let mut payload = payload_text.into_bytes();
        let aes_key: [u8; 16] = rng.gen();
        let aes_iv: [u8; 12] = rng.gen();

        let tag = {
            let key =
                aead::UnboundKey::new(&aead::AES_128_GCM, &aes_key).map_err(|_| OmemoError::Aes)?;
            let key = aead::LessSafeKey::new(key);
            key.seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(aes_iv.clone()),
                aead::Aad::empty(),
                &mut payload,
            )
            .map_err(|_| OmemoError::Aes)?
        };

        let key_and_tag = {
            let mut buf = Vec::from(aes_key);
            buf.extend_from_slice(tag.as_ref());
            buf
        };

        let mut keys = vec![];
        let mut recipients = vec![];
        let own_device_id = self.own_device_id().await?;
        for device_id in self.device_lists.get(&to).unwrap_or(&vec![]) {
            recipients.push((*device_id, ProtocolAddress::new(to.to_string(), *device_id)));
        }
        for device_id in self
            .device_lists
            .get(&self.own_jid)
            .ok_or(OmemoError::NoOwnDeviceList)?
        {
            if *device_id == own_device_id {
                continue;
            }
            recipients.push((
                *device_id,
                ProtocolAddress::new(self.own_jid.to_string(), *device_id),
            ));
        }
        for (device_id, address) in recipients {
            let encrypted_key = message_encrypt(
                &key_and_tag,
                &address,
                &mut self.store.session_store,
                &mut self.store.identity_store,
                None,
            )
            .await?;
            keys.push(match encrypted_key {
                CiphertextMessage::SignalMessage(m) => Key {
                    data: m.serialized().to_vec(),
                    rid: device_id,
                    prekey: IsPreKey::False,
                },
                CiphertextMessage::PreKeySignalMessage(m) => Key {
                    data: m.serialized().to_vec(),
                    rid: device_id,
                    prekey: IsPreKey::True,
                },
                _ => todo!(), // FIXME
            });
        }

        let encrypted = Encrypted {
            header: Header {
                sid: own_device_id,
                keys,
                iv: IV {
                    data: aes_iv.to_vec(),
                },
            },
            payload: Some(Payload {
                data: payload.to_vec(),
            }),
        };

        let mut message = Message::new(Some(to.into()));
        message.type_ = MessageType::Chat;
        message.bodies.insert(
            "en".to_string(),
            Body("This message is OMEMO encrypted".to_string()),
        );
        message.payloads.push(encrypted.into());
        Ok(message.into())
    }

    async fn own_device_id(&self) -> OmemoResult<u32> {
        Ok(self
            .store
            .identity_store
            .get_local_registration_id(None)
            .await?)
    }

    async fn make_bundle(&mut self, old_bundle: Option<Bundle>) -> OmemoResult<Option<Bundle>> {
        let mut rng = rand::rngs::OsRng;
        let mut bundle = match old_bundle.clone() {
            Some(bundle) => bundle,
            None => Bundle {
                identity_key: None,
                signed_pre_key_public: None,
                signed_pre_key_signature: None,
                prekeys: None,
            },
        };

        {
            let identity_key_pair = self.store.get_identity_key_pair(None).await?;
            let identity_key = identity_key_pair.identity_key();
            bundle.identity_key = Some(IdentityKey {
                data: identity_key.serialize().to_vec(),
            });
        }

        let mut signed_pre_key_valid = false;
        if let Some(signed_pre_key_public) = bundle.signed_pre_key_public.clone() {
            if let Some(signed_pre_key_id) = signed_pre_key_public.signed_pre_key_id {
                if let Some(signed_pre_key_signature) = bundle.signed_pre_key_signature.clone() {
                    if let Ok(record_from_db) = self
                        .store
                        .signed_pre_key_store
                        .get_signed_pre_key(signed_pre_key_id, None)
                        .await
                    {
                        if signed_pre_key_public.data
                            == record_from_db.public_key()?.serialize().to_vec()
                        {
                            if signed_pre_key_signature.data == record_from_db.signature()?.to_vec()
                            {
                                signed_pre_key_valid = true;
                            }
                        }
                    }
                }
            }
        }
        if !signed_pre_key_valid {
            let signed_pre_key_pair = KeyPair::generate(&mut rng);
            let signed_pre_key_id = rng.gen_range(1, i32::MAX as u32);
            let signed_pre_key_public = signed_pre_key_pair.public_key.serialize();
            let signed_pre_key_signature = self
                .store
                .get_identity_key_pair(None)
                .await?
                .private_key()
                .calculate_signature(&signed_pre_key_public, &mut rng)?;
            self.store
                .save_signed_pre_key(
                    signed_pre_key_id,
                    &SignedPreKeyRecord::new(
                        signed_pre_key_id,
                        /*timestamp*/ 42,
                        &signed_pre_key_pair,
                        &signed_pre_key_signature,
                    ),
                    None,
                )
                .await?;
            bundle.signed_pre_key_public = Some(SignedPreKeyPublic {
                data: signed_pre_key_public.to_vec(),
                signed_pre_key_id: Some(signed_pre_key_id),
            });
            bundle.signed_pre_key_signature = Some(SignedPreKeySignature {
                data: signed_pre_key_signature.to_vec(),
            });
        }

        let old_prekeys = bundle.prekeys.map(|x| x.keys).unwrap_or(vec![]);
        let mut prekeys = vec![];
        for prekey in old_prekeys {
            if let Ok(prekey_from_db) = self
                .store
                .pre_key_store
                .get_pre_key(prekey.pre_key_id, None)
                .await
            {
                if prekey_from_db.public_key()?.serialize().to_vec() == prekey.data {
                    prekeys.push(prekey);
                }
            }
        }
        while prekeys.len() < 100 {
            let pre_key_pair = KeyPair::generate(&mut rng);
            let pre_key_id = rng.gen_range(1, i32::MAX as u32);
            self.store
                .save_pre_key(
                    pre_key_id,
                    &PreKeyRecord::new(pre_key_id, &pre_key_pair),
                    None,
                )
                .await?;
            prekeys.push(PreKeyPublic {
                data: pre_key_pair.public_key.serialize().to_vec(),
                pre_key_id: pre_key_id,
            });
        }
        bundle.prekeys = Some(Prekeys { keys: prekeys });

        if Some(&bundle) == old_bundle.as_ref() {
            Ok(None)
        } else {
            Ok(Some(bundle))
        }
    }
}
