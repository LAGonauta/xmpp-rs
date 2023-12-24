mod file_store;
pub use file_store::FileDataStore;

mod table;
pub use table::Table;

/// A unique entry in the data store, in a specific [`Table`].
#[derive(Clone, Debug)]
pub struct TableKey {
    /// The [`Table`] where the entry is stored.
    pub table: Table,
    /// The key for the entry, inside the table.
    pub key: String,
}

impl TableKey {
    pub fn new(table: Table, key: String) -> TableKey {
        TableKey { table, key }
    }
}

/// Any error when loading/saving data with the data store.
#[derive(Debug)]
pub struct DataStoreError(Box<dyn std::error::Error + Send>);

impl<E: std::error::Error + 'static + Send> From<E> for DataStoreError {
    fn from(e: E) -> DataStoreError {
        DataStoreError(Box::new(e))
    }
}

/// The trait for data stores to implement. Allows accessing tables using a unique [`Table`] identifier.
#[async_trait::async_trait]
pub trait DataStore: Send {
    /// Gets a specific [`TableKey`] from the data store.
    async fn get_in_table(&self, table_key: &TableKey) -> Result<Vec<u8>, DataStoreError> {
        self.table(&table_key.table)
            .await?
            .get(&table_key.key)
            .await
    }

    /// Sets a specific [`TableKey`] in the data store.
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

    /// Retrieve a specific [`Table`], that implements [`DataStoreTable`], inside the data store.
    async fn table(&self, table: &Table) -> Result<Box<dyn DataStoreTable>, DataStoreError>;
}

/// The trait for data store tables where key/values are stored. Entry keys are string typed.
#[async_trait::async_trait]
pub trait DataStoreTable: Send {
    async fn has(&self, key: &str) -> Result<bool, DataStoreError>;
    async fn get(&self, key: &str) -> Result<Vec<u8>, DataStoreError>;
    async fn set(&mut self, key: &str, value: &[u8]) -> Result<(), DataStoreError>;
    async fn len(&self, key: &str) -> Result<u64, DataStoreError>;
    async fn delete(&mut self, key: &str) -> Result<(), DataStoreError>;
    async fn delete_all(&mut self) -> Result<(), DataStoreError>;
}
