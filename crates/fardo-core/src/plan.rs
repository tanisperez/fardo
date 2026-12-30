//! What saving the changes of an archive does with each entry.

use std::path::PathBuf;

/// What happens with an entry that was already in the archive.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum EntryChange {
    /// It stays as it is.
    #[default]
    Keep,
    /// It stays with another path.
    Rename(String),
    /// It goes away.
    Remove,
    /// Its bytes come from a file of the disk, under this path.
    Replace {
        /// The path inside of the archive.
        path: String,
        /// The file of the disk.
        source: PathBuf,
    },
}

/// Something that was not in the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addition {
    /// The path inside of the archive.
    pub path: String,
    /// The file or the folder of the disk. `None` for a new empty folder.
    pub source: Option<PathBuf>,
    /// Whether it is a folder.
    pub folder: bool,
}

/// Every change of an archive, ready to be written.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// One change for each entry, in the order of the archive.
    pub entries: Vec<EntryChange>,
    /// What is added at the end.
    pub additions: Vec<Addition>,
}
