use crate::store::BlobEntry;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum BlobTable {
    /// Raw avatar storage
    Avatar,
}

impl BlobTable {
    pub fn entry(&self, key: &str) -> BlobEntry {
        BlobEntry::new(self.to_owned(), key.to_string())
    }

    pub fn as_str(&self) -> &str {
        match self {
            BlobTable::Avatar => "avatar",
        }
    }
}

impl std::fmt::Display for BlobTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                Self::Avatar => "avatar".to_string(),
            }
        )
    }
}
