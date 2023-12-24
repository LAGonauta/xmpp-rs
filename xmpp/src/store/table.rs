#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Table {
    /// Raw avatar storage
    Avatar,
    /// Table defined by client
    Other(String),
}

impl Table {
    pub fn as_str(&self) -> &str {
        match self {
            Table::Avatar => "avatar",
            // TableID::Other(id) => AsRef::<str>::as_ref(id),
            Table::Other(id) => id.as_str(),
        }
    }
}

impl<T: AsRef<str>> From<T> for Table {
    fn from(t: T) -> Table {
        Table::Other(t.as_ref().to_string())
    }
}
