use std::path::PathBuf;

use crate::store::{DataStore, DataStoreError, DataStoreTable, Table};
use directories::ProjectDirs;
use log::*;
use tokio::fs;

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
    async fn table(&self, table: &Table) -> Result<Box<dyn DataStoreTable>, DataStoreError> {
        let store = FileDataStore::new(self.basedir.join(table.as_str())).await?;
        Ok(Box::new(store))
    }
}

#[async_trait::async_trait]
impl DataStoreTable for FileDataStore {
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
