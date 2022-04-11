use async_trait::async_trait;
use libsignal_protocol::{
    Context, Direction, IdentityKey, IdentityKeyPair, IdentityKeyStore, PreKeyRecord, PreKeyStore,
    ProtocolAddress, ProtocolStore, SenderKeyRecord, SenderKeyStore, SessionRecord, SessionStore,
    SignalProtocolError, SignedPreKeyRecord, SignedPreKeyStore,
};
use log::debug;
use rand::Rng;
use std::path::Path;
use thiserror::Error as ThisError;
use uuid::Uuid;

#[derive(ThisError, Debug)]
pub enum DbError {
    #[error("{0}")]
    Db(String),
    #[error("{0}")]
    CompareAndSwap(#[from] sled::CompareAndSwapError),
    #[error("{0}")]
    Signal(#[from] SignalProtocolError),
    #[error("Database is corrupted")]
    CorruptedDb,
    #[error("Database thread panicked")]
    Panicked,
}
pub type DbResult<T = ()> = std::result::Result<T, DbError>;
pub type SignalResult<T = ()> = std::result::Result<T, SignalProtocolError>;

impl Into<SignalProtocolError> for DbError {
    fn into(self) -> SignalProtocolError {
        SignalProtocolError::ApplicationCallbackError("database", Box::new(self))
    }
}

impl From<tokio::task::JoinError> for DbError {
    fn from(_: tokio::task::JoinError) -> DbError {
        DbError::Panicked
    }
}

impl From<sled::Error> for DbError {
    fn from(e: sled::Error) -> DbError {
        DbError::Db(e.to_string())
    }
}

fn to_signal_error<E: Into<DbError>>(e: E) -> SignalProtocolError {
    e.into().into()
}

#[derive(Clone)]
pub struct SledIdentityKeyStore(sled::Tree); // ProtocolAddress -> IdentityKey

impl SledIdentityKeyStore {
    /// If this is the first time opening the store, it will generate a new key
    pub async fn open(tree: sled::Tree) -> DbResult<Self> {
        {
            let tree = tree.clone();
            tokio::task::spawn_blocking(move || {
                if !tree.contains_key(b"self")? {
                    let mut rng = rand::rngs::OsRng;
                    let key_pair = IdentityKeyPair::generate(&mut rng);
                    let id = rng.gen_range(1, i32::MAX as u32);
                    tree.compare_and_swap(
                        b"self",
                        None as Option<&[u8]>,
                        Some(Self::key_and_id_to_ivec(&key_pair, id)),
                    )??;
                    tree.flush()?;
                    debug!("generated new keypair");
                }
                Ok::<_, DbError>(())
            })
            .await??;
        }
        Ok(Self(tree))
    }

    pub async fn reset(&mut self) -> DbResult {
        let tree = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let keep = tree.get(b"self")?.ok_or(DbError::CorruptedDb)?;
            tree.clear()?;
            tree.insert(b"self", keep)?;
            tree.flush()?;
            Ok::<_, DbError>(())
        })
        .await??;
        Ok(())
    }

    fn key_and_id_from_ivec(ivec: &sled::IVec) -> SignalResult<(IdentityKeyPair, u32)> {
        if ivec.len() < 4 {
            return Err(DbError::CorruptedDb.into());
        }
        let id = u32::from_be_bytes(ivec.subslice(0, 4).as_ref().try_into().unwrap());
        let key_pair = IdentityKeyPair::try_from(ivec.subslice(4, ivec.len() - 4).as_ref())?;
        Ok((key_pair, id))
    }

    fn key_and_id_to_ivec(key_pair: &IdentityKeyPair, registration_id: u32) -> sled::IVec {
        let mut buf = registration_id.to_be_bytes().to_vec();
        buf.extend_from_slice(&key_pair.serialize());
        sled::IVec::from(buf)
    }

    fn to_key(address: &ProtocolAddress) -> String {
        format!("{}::{}", address.name(), address.device_id())
    }
}

#[async_trait(?Send)]
impl IdentityKeyStore for SledIdentityKeyStore {
    async fn get_identity_key_pair(&self, _ctx: Context) -> SignalResult<IdentityKeyPair> {
        let tree = self.0.clone();
        let ivec =
            tokio::task::spawn_blocking(move || tree.get(b"self")?.ok_or(DbError::CorruptedDb))
                .await
                .map_err(to_signal_error)?
                .map_err(to_signal_error)?;
        Ok(Self::key_and_id_from_ivec(&ivec)?.0)
    }

    async fn get_local_registration_id(&self, _ctx: Context) -> SignalResult<u32> {
        let tree = self.0.clone();
        let ivec =
            tokio::task::spawn_blocking(move || tree.get(b"self")?.ok_or(DbError::CorruptedDb))
                .await
                .map_err(to_signal_error)?
                .map_err(to_signal_error)?;
        Ok(Self::key_and_id_from_ivec(&ivec)?.1)
    }

    async fn save_identity(
        &mut self,
        address: &ProtocolAddress,
        identity: &IdentityKey,
        _ctx: Context,
    ) -> SignalResult<bool> {
        let tree = self.0.clone();
        let key = Self::to_key(address);
        let identity = identity.serialize();
        let previous_value = {
            let identity = identity.clone();
            tokio::task::spawn_blocking(move || {
                let res = tree.insert(key, identity)?;
                tree.flush()?;
                Ok::<_, DbError>(res)
            })
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?
        };

        match previous_value {
            None => {
                Ok(false) // new key
            }
            Some(k) if k == identity => {
                Ok(false) // same key
            }
            Some(_k) => {
                Ok(true) // overwrite
            }
        }
    }

    async fn is_trusted_identity(
        &self,
        address: &ProtocolAddress,
        identity: &IdentityKey,
        _direction: Direction,
        _ctx: Context,
    ) -> SignalResult<bool> {
        let tree = self.0.clone();
        let key = Self::to_key(address);
        let identity = identity.serialize();
        let stored = tokio::task::spawn_blocking(move || tree.get(key))
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?;

        match stored {
            None => {
                Ok(true) // first use
            }
            Some(k) => Ok(k == identity),
        }
    }

    async fn get_identity(
        &self,
        address: &ProtocolAddress,
        _ctx: Context,
    ) -> SignalResult<Option<IdentityKey>> {
        let tree = self.0.clone();
        let key = Self::to_key(address);
        let stored = tokio::task::spawn_blocking(move || tree.get(key))
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?;

        stored
            .map(|x| IdentityKey::try_from(x.as_ref()))
            .transpose()
    }
}

#[derive(Clone)]
pub struct SledPreKeyStore(sled::Tree); // PreKeyId -> PreKeyRecord

impl SledPreKeyStore {
    pub fn open(tree: sled::Tree) -> Self {
        Self(tree)
    }
}

#[async_trait(?Send)]
impl PreKeyStore for SledPreKeyStore {
    async fn get_pre_key(&self, id: u32, _ctx: Context) -> SignalResult<PreKeyRecord> {
        let tree = self.0.clone();
        let stored = tokio::task::spawn_blocking(move || tree.get(id.to_be_bytes()))
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?;
        PreKeyRecord::deserialize(&stored.ok_or(SignalProtocolError::InvalidPreKeyId)?)
    }

    async fn save_pre_key(
        &mut self,
        id: u32,
        record: &PreKeyRecord,
        _ctx: Context,
    ) -> SignalResult<()> {
        // This overwrites old values, which matches Java behavior, but is it correct?
        let tree = self.0.clone();
        let record = record.serialize()?;
        tokio::task::spawn_blocking(move || {
            tree.insert(id.to_be_bytes(), record)?;
            tree.flush()?;
            Ok::<_, DbError>(())
        })
        .await
        .map_err(to_signal_error)?
        .map_err(to_signal_error)
    }

    async fn remove_pre_key(&mut self, id: u32, _ctx: Context) -> SignalResult<()> {
        let tree = self.0.clone();
        tokio::task::spawn_blocking(move || {
            tree.remove(id.to_be_bytes())?;
            tree.flush()?;
            Ok::<_, DbError>(())
        })
        .await
        .map_err(to_signal_error)?
        .map_err(to_signal_error)
    }
}

#[derive(Clone)]
pub struct SledSignedPreKeyStore(sled::Tree); // SignedPreKeyId -> SignedPreKeyRecord

impl SledSignedPreKeyStore {
    pub fn open(tree: sled::Tree) -> Self {
        Self(tree)
    }
}

#[async_trait(?Send)]
impl SignedPreKeyStore for SledSignedPreKeyStore {
    async fn get_signed_pre_key(&self, id: u32, _ctx: Context) -> SignalResult<SignedPreKeyRecord> {
        let tree = self.0.clone();
        let stored = tokio::task::spawn_blocking(move || tree.get(id.to_be_bytes()))
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?;
        SignedPreKeyRecord::deserialize(&stored.ok_or(SignalProtocolError::InvalidSignedPreKeyId)?)
    }

    async fn save_signed_pre_key(
        &mut self,
        id: u32,
        record: &SignedPreKeyRecord,
        _ctx: Context,
    ) -> SignalResult<()> {
        // This overwrites old values, which matches Java behavior, but is it correct?
        let tree = self.0.clone();
        let record = record.serialize()?;
        tokio::task::spawn_blocking(move || {
            tree.insert(id.to_be_bytes(), record)?;
            tree.flush()?;
            Ok::<_, DbError>(())
        })
        .await
        .map_err(to_signal_error)?
        .map_err(to_signal_error)
    }
}

#[derive(Clone)]
pub struct SledSessionStore(sled::Tree); // ProtocolAddress -> SessionRecord

impl SledSessionStore {
    pub fn open(tree: sled::Tree) -> Self {
        Self(tree)
    }

    /*
    /// Bulk version of [`SessionStore::load_session`].
    ///
    /// Useful for [crate::sealed_sender_multi_recipient_encrypt].
    ///
    /// [`SessionStore::load_session`]: crate::SessionStore::load_session
    pub fn load_existing_sessions(
        &self,
        addresses: &[&ProtocolAddress],
    ) -> SignalResult<Vec<&SessionRecord>> {
        addresses
            .iter()
            .map(|&address| {
                self.sessions
                    .get(address)
                    .ok_or_else(|| SignalProtocolError::SessionNotFound(address.clone()))
            })
            .collect()
    }*/

    fn to_key(address: &ProtocolAddress) -> String {
        format!("{}::{}", address.name(), address.device_id())
    }
}

#[async_trait(?Send)]
impl SessionStore for SledSessionStore {
    async fn load_session(
        &self,
        address: &ProtocolAddress,
        _ctx: Context,
    ) -> SignalResult<Option<SessionRecord>> {
        let tree = self.0.clone();
        let key = Self::to_key(address);
        let stored = tokio::task::spawn_blocking(move || tree.get(key))
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?;
        stored
            .map(|x| SessionRecord::deserialize(x.as_ref()))
            .transpose()
    }

    async fn store_session(
        &mut self,
        address: &ProtocolAddress,
        record: &SessionRecord,
        _ctx: Context,
    ) -> SignalResult<()> {
        let tree = self.0.clone();
        let key = Self::to_key(address);
        let record = record.serialize()?;
        tokio::task::spawn_blocking(move || {
            tree.insert(key, record)?;
            tree.flush()?;
            Ok::<_, DbError>(())
        })
        .await
        .map_err(to_signal_error)?
        .map_err(to_signal_error)
    }
}

#[derive(Clone)]
pub struct SledSenderKeyStore(sled::Tree); // (ProtocolAddress, Uuid) -> SenderKeyRecord

impl SledSenderKeyStore {
    pub fn open(tree: sled::Tree) -> Self {
        Self(tree)
    }

    fn to_key(sender: &ProtocolAddress, distribution_id: Uuid) -> String {
        format!(
            "{}::{}::{}",
            distribution_id,
            sender.name(),
            sender.device_id()
        )
    }
}

#[async_trait(?Send)]
impl SenderKeyStore for SledSenderKeyStore {
    async fn store_sender_key(
        &mut self,
        sender: &ProtocolAddress,
        distribution_id: Uuid,
        record: &SenderKeyRecord,
        _ctx: Context,
    ) -> SignalResult<()> {
        let tree = self.0.clone();
        let key = Self::to_key(sender, distribution_id);
        let record = record.serialize()?;
        tokio::task::spawn_blocking(move || {
            tree.insert(key, record)?;
            tree.flush()?;
            Ok::<_, DbError>(())
        })
        .await
        .map_err(to_signal_error)?
        .map_err(to_signal_error)
    }

    async fn load_sender_key(
        &mut self,
        sender: &ProtocolAddress,
        distribution_id: Uuid,
        _ctx: Context,
    ) -> SignalResult<Option<SenderKeyRecord>> {
        let tree = self.0.clone();
        let key = Self::to_key(sender, distribution_id);
        let stored = tokio::task::spawn_blocking(move || tree.get(key))
            .await
            .map_err(to_signal_error)?
            .map_err(to_signal_error)?;
        stored
            .map(|x| SenderKeyRecord::deserialize(x.as_ref()))
            .transpose()
    }
}

#[derive(Clone)]
pub struct SledSignalProtocolStore {
    pub session_store: SledSessionStore,
    pub pre_key_store: SledPreKeyStore,
    pub signed_pre_key_store: SledSignedPreKeyStore,
    pub identity_store: SledIdentityKeyStore,
    pub sender_key_store: SledSenderKeyStore,
}

impl SledSignalProtocolStore {
    pub async fn open<P: AsRef<Path>>(path: P) -> DbResult<Self> {
        let path = path.as_ref().to_owned();
        let db = tokio::task::spawn_blocking(|| {
            sled::Config::default()
                .path(path)
                .cache_capacity(10_000_000)
                .flush_every_ms(None)
                .open()
        })
        .await??;

        let store = Self {
            session_store: SledSessionStore::open(db.open_tree(b"session_store")?),
            pre_key_store: SledPreKeyStore::open(db.open_tree(b"pre_key_store")?),
            signed_pre_key_store: SledSignedPreKeyStore::open(
                db.open_tree(b"signed_pre_key_store")?,
            ),
            identity_store: SledIdentityKeyStore::open(db.open_tree(b"identity_key_store")?)
                .await?,
            sender_key_store: SledSenderKeyStore::open(db.open_tree(b"sender_key_store")?),
        };
        /*{
            let db = db.clone();
            tokio::task::spawn_blocking(move || {
                db.flush()
            }).await??;
        }*/
        Ok(store)
    }
}

#[async_trait(?Send)]
impl IdentityKeyStore for SledSignalProtocolStore {
    async fn get_identity_key_pair(&self, ctx: Context) -> SignalResult<IdentityKeyPair> {
        self.identity_store.get_identity_key_pair(ctx).await
    }

    async fn get_local_registration_id(&self, ctx: Context) -> SignalResult<u32> {
        self.identity_store.get_local_registration_id(ctx).await
    }

    async fn save_identity(
        &mut self,
        address: &ProtocolAddress,
        identity: &IdentityKey,
        ctx: Context,
    ) -> SignalResult<bool> {
        self.identity_store
            .save_identity(address, identity, ctx)
            .await
    }

    async fn is_trusted_identity(
        &self,
        address: &ProtocolAddress,
        identity: &IdentityKey,
        direction: Direction,
        ctx: Context,
    ) -> SignalResult<bool> {
        self.identity_store
            .is_trusted_identity(address, identity, direction, ctx)
            .await
    }

    async fn get_identity(
        &self,
        address: &ProtocolAddress,
        ctx: Context,
    ) -> SignalResult<Option<IdentityKey>> {
        self.identity_store.get_identity(address, ctx).await
    }
}

#[async_trait(?Send)]
impl PreKeyStore for SledSignalProtocolStore {
    async fn get_pre_key(&self, id: u32, ctx: Context) -> SignalResult<PreKeyRecord> {
        self.pre_key_store.get_pre_key(id, ctx).await
    }

    async fn save_pre_key(
        &mut self,
        id: u32,
        record: &PreKeyRecord,
        ctx: Context,
    ) -> SignalResult<()> {
        self.pre_key_store.save_pre_key(id, record, ctx).await
    }

    async fn remove_pre_key(&mut self, id: u32, ctx: Context) -> SignalResult<()> {
        self.pre_key_store.remove_pre_key(id, ctx).await
    }
}

#[async_trait(?Send)]
impl SignedPreKeyStore for SledSignalProtocolStore {
    async fn get_signed_pre_key(&self, id: u32, ctx: Context) -> SignalResult<SignedPreKeyRecord> {
        self.signed_pre_key_store.get_signed_pre_key(id, ctx).await
    }

    async fn save_signed_pre_key(
        &mut self,
        id: u32,
        record: &SignedPreKeyRecord,
        ctx: Context,
    ) -> SignalResult<()> {
        self.signed_pre_key_store
            .save_signed_pre_key(id, record, ctx)
            .await
    }
}

#[async_trait(?Send)]
impl SessionStore for SledSignalProtocolStore {
    async fn load_session(
        &self,
        address: &ProtocolAddress,
        ctx: Context,
    ) -> SignalResult<Option<SessionRecord>> {
        self.session_store.load_session(address, ctx).await
    }

    async fn store_session(
        &mut self,
        address: &ProtocolAddress,
        record: &SessionRecord,
        ctx: Context,
    ) -> SignalResult<()> {
        self.session_store.store_session(address, record, ctx).await
    }
}

#[async_trait(?Send)]
impl SenderKeyStore for SledSignalProtocolStore {
    async fn store_sender_key(
        &mut self,
        sender: &ProtocolAddress,
        distribution_id: Uuid,
        record: &SenderKeyRecord,
        ctx: Context,
    ) -> SignalResult<()> {
        self.sender_key_store
            .store_sender_key(sender, distribution_id, record, ctx)
            .await
    }

    async fn load_sender_key(
        &mut self,
        sender: &ProtocolAddress,
        distribution_id: Uuid,
        ctx: Context,
    ) -> SignalResult<Option<SenderKeyRecord>> {
        self.sender_key_store
            .load_sender_key(sender, distribution_id, ctx)
            .await
    }
}

impl ProtocolStore for SledSignalProtocolStore {}
