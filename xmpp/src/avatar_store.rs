use crate::Jid;
use sha1::Digest;
use std::collections::HashMap;
use std::error::Error;
use std::fmt::Debug;
use std::hash::Hash;

// We're consuming the backend, so there's no need to warn about public interfaces.
#[allow(async_fn_in_trait)]

/// A datastructure that manages and stores avatars.
pub struct AvatarStore<Backend: AvatarStoreBackend> {
    /// The backend that handles the actual storage, including long-term storage.
    /// The Key type is also defined by the backend.
    pub(crate) backend: Backend,
    /// The expected hashes for avatars.
    expected_hashes: HashMap<Jid, [u8; 20]>,
}

/// The result of checking a hash.
#[derive(Debug, PartialEq)]
pub enum HashCheckResult {
    /// The hash matches the expected hash.
    Matches,
    /// The hash does not match the expected hash.
    DoesNotMatch,
    /// We don't know the expected hash.
    Unknown,
}

/// The result of trying to store an avatar.
pub enum StoreResult<Key: AvatarKey> {
    /// The avatar was stored successfully.
    Stored(Key),
    /// The avatar was not stored because the hash did not match.
    HashMismatch,
    /// The avatar was not stored because an error occurred.
    NoHashForJid,
}

impl<Backend: AvatarStoreBackend> AvatarStore<Backend> {
    /// Create a new `AvatarStore` with the given backend.
    pub fn new(backend: Backend) -> Self {
        Self {
            backend,
            expected_hashes: HashMap::new(),
        }
    }

    /// Declare that we expect the given JID to have the given avatar hash.
    ///
    /// Due to the way vCard Avatars works, we will know the hash before
    /// we ask the server to send us the avatar.
    pub fn set_expected_hash(&mut self, jid: Jid, hash: [u8; 20]) {
        self.expected_hashes.insert(jid, hash);
    }

    /// Store the avatar for the given JID, checking the hash first.
    pub async fn store_avatar_checked(
        &mut self,
        jid: &Jid,
        data: Vec<u8>,
        img_type: &str,
    ) -> Result<StoreResult<Backend::Key>, Backend::Error> {
        // Look up whether we're expecting an avatar for this JID.
        if let Some(expected_hash) = self.expected_hashes.get(jid) {
            // Compute the sha1 hash.
            let hash = sha1_hash(&data);

            // Check that the hash matches.
            if hash == *expected_hash {
                // The hash matches; this is the right file.
                Ok(StoreResult::Stored(
                    self.backend
                        .store_avatar(jid, &hash, data, img_type)
                        .await?,
                ))
            } else {
                // The hash does not match; this is not the right file or it got corrupted.
                error!(
                    "Avatar hash mismatch for JID {}: expected {:?}, got {:?}",
                    jid, expected_hash, hash
                );
                Ok(StoreResult::HashMismatch)
            }
        } else {
            // We don't know the expected hash; did the server send us an avatar we didn't ask for?
            error!(
                "Avatar hash mismatch for JID {}: we didn't expect an avatar for this JID.",
                jid
            );
            Ok(StoreResult::NoHashForJid)
        }
    }
}

/// Generate the SHA1 hash for a given photo.
/// TODO: Do we have no other alternative to SHA1? It's considered broken these days.
fn sha1_hash(data: &[u8]) -> [u8; 20] {
    let mut hasher = sha1::Sha1::new();
    hasher.update(data);
    hasher.finalize().into()
}

/// A key used to identify an avatar, in a way that is meaninful to the user.
pub trait AvatarKey: Clone + Eq + PartialEq + Hash + Debug + 'static {}

/// The status of an avatar file in the cache.
pub enum CacheStatus<Key: AvatarKey> {
    /// The avatar is not in the cache.
    NotInCache,
    /// The avatar is in the cache, the key to it is returned.
    InCache(Key),
    /// We tried to fetch the avatar in the past, but an error occurred when we did
    ErrorOnFetch,
}

pub trait AvatarStoreBackend {
    /// The key type used to identify avatars; due to the wide variety of possible
    /// ways of storage, this is a generic type.
    ///
    /// For example, for a file storage, this would be a `PathBuf`,
    /// for a database this might be some kind of primary key.
    type Key: AvatarKey;

    /// The kind of error that may occur when storing avatars.
    type Error: std::error::Error;

    /// Query the cache whether the avatar for the given JID and hash is available.
    async fn avatar_in_cache(&self, jid: &Jid, hash: &[u8]) -> CacheStatus<Self::Key>;

    /// Store the avatar for the given JID and hash.
    ///
    /// # Arguments
    ///
    /// - `jid`: The JID of the entity whose avatar is being stored.
    /// - `hash`: The SHA-1 hash of the avatar (already verified).
    /// - `data`: The avatar data as bytes.
    ///
    /// # Returns
    ///
    /// - `Ok(key)`: The key that can be used to retrieve the avatar.
    /// - `Err(error)`: The error that occurred while storing the avatar.
    async fn store_avatar(
        &self,
        jid: &Jid,
        hash: &[u8],
        data: Vec<u8>,
        _type: &str,
    ) -> Result<Self::Key, Self::Error>;

    /// Store the fact that an error has occurred while trying to retrieve the avatar for the given JID and hash.
    ///
    /// This way, we can avoid trying to retrieve the avatar again and again.
    ///
    /// # Arguments
    ///
    /// - `jid`: The JID of the entity whose avatar is being stored.
    /// - `hash`: The SHA-1 hash of the avatar.
    /// - `error`: The error message.
    async fn store_avatar_error(
        &self,
        jid: &Jid,
        hash: &[u8],
        error: &str,
    ) -> Result<(), Self::Error>;
}

/// A file-based avatar store.
pub mod file_store {

    // xmpp-rs consumes the backend, so there's no need to warn about public interfaces.
    #[allow(async_fn_in_trait)]
    use super::*;
    use directories;
    use std::fmt::Display;
    use std::fmt::Formatter;
    use std::path::PathBuf;
    use tokio::io;

    /// A storage key that wraps a file path.
    #[derive(Clone, Eq, PartialEq, Hash, Debug)]
    pub struct FilePathKey {
        path: PathBuf,
    }
    impl AvatarKey for FilePathKey {}

    /// An AvatarStore that stores avatars in files.
    struct FileAvatarStore {
        /// The base path where avatar files are stored.
        base_path: PathBuf,
    }

    impl FileAvatarStore {
        /// Create a new `FileAvatarStore` with the given base path; avatar files
        /// will be written to this path; it will be created if it does not exist.
        pub async fn new(base_path: PathBuf) -> Result<Self, io::Error> {
            // Make the base path if it does not exist.
            if !base_path.exists() {
                tokio::fs::create_dir_all(&base_path).await?;
            }

            Ok(Self { base_path })
        }

        /// Create a new `FileAvatarStore`, using the `dirctori` crate to
        /// get a path in the default cache directory.
        ///
        /// - `app_name`: The name of the application, used to generate the path.
        pub async fn new_in_default_cache(&self, app_name: &str) -> Result<Self, io::Error> {
            let base_path = directories::ProjectDirs::from(app_name, app_name, app_name)
                .expect("Failed to get project dirs")
                .cache_dir()
                .into();

            Self::new(base_path).await
        }

        /// Generate the base file name for the avatar file.
        ///
        /// # Arguments
        /// - `jid`: The JID of the entity whose avatar is being stored.
        /// - `hash`: The SHA-1 hash of the avatar.
        pub fn file_name_notype(&self, jid: &Jid, hash: &[u8]) -> String {
            // We only want alphanumeric characters in the JID.
            let jid = jid
                .to_string()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>();

            let hex_string: String = hash.iter().map(|byte| format!("{:02X}", byte)).collect();

            format!("{}-{}", jid, hex_string)
        }

        /// Convert an image type to a file extension.
        ///
        /// Valid inputs SHOULD include "image/png", "image/jpeg", "image/gif"
        /// Source: (https://xmpp.org/extensions/xep-0153.html#bizrules-image)
        ///
        /// # Arguments
        /// - `type`: The image type (e.g. "image/png").
        /// - `extension`: The file extension (e.g. "png"), or an error if the type is unknown.
        fn type_to_extension(_type: &str) -> Result<&str, StoreError> {
            // The type must be something well-known, such as "image/png", "image/jpeg", etc...
            let _type = match _type {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/gif" => "gif",
                "image/svg" => "svg",
                _ => return Err(StoreError::UnknownImageType(_type.to_string())),
            };
            Ok(_type)
        }
    }

    #[derive(Debug)]
    enum StoreError {
        IoError(io::Error),
        UnknownImageType(String),
    }

    impl Display for StoreError {
        fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::IoError(e) => write!(f, "IO error: {}", e),
                Self::UnknownImageType(t) => write!(f, "Unknown image type: {}", t),
            }
        }
    }

    impl Error for StoreError {}

    impl AvatarStoreBackend for FileAvatarStore {
        type Key = FilePathKey;
        type Error = StoreError;

        async fn avatar_in_cache(&self, jid: &Jid, hash: &[u8]) -> CacheStatus<Self::Key> {
            // Check that the file exists.

            let filename = self.file_name_notype(jid, hash);

            // For each type, check that the file exists.
            const TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/gif"];

            for _type in TYPES.iter() {
                let path = self.base_path.join(format!(
                    "{}.{}",
                    filename,
                    Self::type_to_extension(_type).unwrap()
                ));

                if path.exists() {
                    return CacheStatus::InCache(FilePathKey { path });
                }
            }

            // Check for an error entry:

            let path = self.base_path.join(format!("{}.error", filename));

            if path.exists() {
                return CacheStatus::ErrorOnFetch;
            }

            // Not in cache.
            CacheStatus::NotInCache
        }

        async fn store_avatar(
            &self,
            jid: &Jid,
            hash: &[u8],
            data: Vec<u8>,
            _type: &str,
        ) -> Result<Self::Key, StoreError> {
            // Check that the type is valid.
            let _type = Self::type_to_extension(_type)?;

            // Write the file.
            let filename = self.file_name_notype(jid, hash);
            let path = self.base_path.join(format!("{}.{}", filename, _type));

            tokio::fs::write(&path, data)
                .await
                .map_err(StoreError::IoError)?;

            Ok(FilePathKey { path })
        }

        async fn store_avatar_error(
            &self,
            jid: &Jid,
            hash: &[u8],
            error: &str,
        ) -> Result<(), StoreError> {
            // Write the file.
            let filename = self.file_name_notype(jid, hash);
            let path = self.base_path.join(format!("{}.error", filename));

            tokio::fs::write(&path, error)
                .await
                .map_err(StoreError::IoError)?;

            Ok(())
        }
    }
}

/// A dummy implementation of `AvatarStore` that does not store anything,
/// allowing us to plug the gap in Agent when avatars are disabled.
pub mod no_store {

    use super::*;
    use std::fmt::Display;
    use std::fmt::Formatter;

    pub struct NoAvatarStore {}

    impl NoAvatarStore {
        pub async fn new() -> Self {
            Self {}
        }
    }

    #[derive(Clone, Eq, PartialEq, Hash, Debug)]
    pub struct NoKey;

    impl AvatarKey for NoKey {}

    #[derive(Debug)]
    pub struct NoError;

    impl Display for NoError {
        fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
            write!(f, "NoError")
        }
    }

    impl Error for NoError {}

    impl AvatarStoreBackend for NoAvatarStore {
        type Key = NoKey;
        type Error = NoError;

        async fn avatar_in_cache(&self, _jid: &Jid, _hash: &[u8]) -> CacheStatus<Self::Key> {
            panic!("NoAvatarStore should not be called; it's to provide a type when avatars are disabled.")
        }

        async fn store_avatar(
            &self,
            _jid: &Jid,
            _hash: &[u8],
            _data: Vec<u8>,
            _type: &str,
        ) -> Result<Self::Key, Self::Error> {
            panic!("NoAvatarStore should not be called; it's to provide a type when avatars are disabled.")
        }

        async fn store_avatar_error(
            &self,
            _jid: &Jid,
            _hash: &[u8],
            _error: &str,
        ) -> Result<(), Self::Error> {
            panic!("NoAvatarStore should not be called; it's to provide a type when avatars are disabled.")
        }
    }
}
