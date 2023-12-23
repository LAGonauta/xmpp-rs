use std::path::PathBuf;

use directories::ProjectDirs;
use log::*;
use tokio::fs;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableID {
    /// Raw avatar storage
    Avatar,
    /// Table defined by client
    Other(String),
}

impl TableID {
    fn as_str(&self) -> &str {
        match self {
            TableID::Avatar => "avatar",
            // TableID::Other(id) => AsRef::<str>::as_ref(id),
            TableID::Other(id) => id.as_str(),
        }
    }
}

impl<T: AsRef<str>> From<T> for TableID {
    fn from(t: T) -> TableID {
        TableID::Other(t.as_ref().to_string())
    }
}

#[derive(Clone, Debug)]
pub struct TableKey {
    pub table: TableID,
    pub key: String,
}

impl TableKey {
    pub fn new(table: TableID, key: String) -> TableKey {
        TableKey { table, key }
    }
}

#[derive(Debug)]
pub struct DataStoreError(Box<dyn std::error::Error + Send>);

impl<E: std::error::Error + 'static + Send> From<E> for DataStoreError {
    fn from(e: E) -> DataStoreError {
        DataStoreError(Box::new(e))
    }
}

#[async_trait::async_trait]
pub trait DataStore: Send {
    async fn get_in_table(&mut self, table_key: &TableKey) -> Result<Vec<u8>, DataStoreError> {
        self.table(&table_key.table)
            .await?
            .get(&table_key.key)
            .await
    }
    async fn set_in_table(
        &mut self,
        table_key: &TableKey,
        value: &[u8],
    ) -> Result<(), DataStoreError> {
        self.table(&table_key.table)
            .await?
            .set(&table_key.key, value)
            .await
    }
    async fn table(&mut self, table: &TableID) -> Result<Box<dyn Table>, DataStoreError>;
}

#[async_trait::async_trait]
pub trait Table: Send {
    async fn has(&self, key: &str) -> Result<bool, DataStoreError>;
    async fn get(&self, key: &str) -> Result<Vec<u8>, DataStoreError>;
    async fn set(&mut self, key: &str, value: &[u8]) -> Result<(), DataStoreError>;
    async fn len(&self, key: &str) -> Result<u64, DataStoreError>;
    async fn delete(&mut self, key: &str) -> Result<(), DataStoreError>;
    async fn delete_all(&mut self) -> Result<(), DataStoreError>;
}

#[derive(Clone, Debug)]
pub struct FileDataStore {
    basedir: PathBuf,
}

impl FileDataStore {
    pub async fn new(basedir: PathBuf) -> Result<FileDataStore, DataStoreError> {
        if !fs::try_exists(&basedir).await? {
            fs::create_dir_all(&basedir).await?;
        }

        Ok(FileDataStore { basedir })
    }

    pub async fn from_standards(dirname: &str) -> Result<FileDataStore, DataStoreError> {
        let standards_dir =
            ProjectDirs::from("rs.xmpp", "", dirname).expect("Failed to create project directory");

        let basedir = standards_dir.data_dir();

        info!("Using {} for data store.", basedir.display());
        Self::new(basedir.to_path_buf()).await
    }
}

#[async_trait::async_trait]
impl DataStore for FileDataStore {
    async fn table(&mut self, table: &TableID) -> Result<Box<dyn Table>, DataStoreError> {
        let store = FileDataStore::new(self.basedir.join(table.as_str())).await?;
        Ok(Box::new(store))
    }
}

#[async_trait::async_trait]
impl Table for FileDataStore {
    async fn has(&self, key: &str) -> Result<bool, DataStoreError> {
        let path = self.basedir.join(key);
        fs::try_exists(path)
            .await
            .map_err(|e| DataStoreError::from(e))
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>, DataStoreError> {
        let path = self.basedir.join(key);
        debug!("Reading data from {}", path.display());
        fs::read(path).await.map_err(|e| DataStoreError::from(e))
    }

    async fn set(&mut self, key: &str, value: &[u8]) -> Result<(), DataStoreError> {
        let path = self.basedir.join(key);
        debug!("Saving data to {}", path.display());
        fs::write(path, value)
            .await
            .map_err(|e| DataStoreError::from(e))
    }

    async fn len(&self, key: &str) -> Result<u64, DataStoreError> {
        let path = self.basedir.join(key);
        let metadata = fs::metadata(path).await?;
        Ok(metadata.len())
    }

    async fn delete(&mut self, key: &str) -> Result<(), DataStoreError> {
        let path = self.basedir.join(key);
        fs::remove_file(path).await?;
        Ok(())
    }

    async fn delete_all(&mut self) -> Result<(), DataStoreError> {
        fs::remove_dir_all(&self.basedir).await?;
        fs::create_dir_all(&self.basedir).await?;
        Ok(())
    }
}
