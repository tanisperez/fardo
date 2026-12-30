//! What an archive says it has inside.

use crate::Format;

/// What an entry is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryKind {
    /// A file with bytes.
    File,
    /// A folder.
    Folder,
    /// A symbolic link, and where it points. Empty when only its bytes say it.
    Link(String),
    /// Another name of a file that is in the archive.
    HardLink(String),
}

/// An entry of an archive, as the archive lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The path as it is written in the archive. It can be a lie: see [`crate::path::split`].
    pub path: String,
    /// What it is.
    pub kind: EntryKind,
    /// The size of the file, when the archive says it.
    pub size: Option<u64>,
    /// What it takes inside of the archive. `None` when it is compressed together with others.
    pub packed: Option<u64>,
    /// When it changed, in seconds since 1970.
    pub modified: Option<i64>,
    /// The permissions of Unix, when the archive has them.
    pub mode: Option<u32>,
    /// The CRC-32 of the file, when the archive has it.
    pub crc: Option<u32>,
    /// Whether it needs a password.
    pub encrypted: bool,
}

impl Entry {
    /// An entry without anything known but its path and kind.
    pub fn new(path: impl Into<String>, kind: EntryKind) -> Self {
        Self {
            path: path.into(),
            kind,
            size: None,
            packed: None,
            modified: None,
            mode: None,
            crc: None,
            encrypted: false,
        }
    }

    /// Whether it is a folder.
    pub fn is_folder(&self) -> bool {
        self.kind == EntryKind::Folder
    }

    /// Whether it is never extracted, because its path would leave the destination.
    pub fn is_blocked(&self) -> bool {
        crate::path::split(&self.path).is_err()
    }
}

/// Everything known about an archive after reading its index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// Its format.
    pub format: Format,
    /// Its entries, in their order.
    pub entries: Vec<Entry>,
    /// What the archive takes on the disk, with all of its parts.
    pub archive_size: u64,
    /// How many files the archive is split in. One for a normal one.
    pub parts: usize,
    /// Whether the names are encrypted too.
    pub hides_names: bool,
    /// The version of a RAR, `5`.
    pub version: Option<&'static str>,
    /// Whether the archive ends before it should: what is listed is what could be read.
    pub truncated: bool,
}

/// How much an archive can grow before Fardo warns: 100 times what it takes.
const SUSPICIOUS_RATIO: u64 = 100;

/// What an archive has to grow to, at least, to be suspicious. A small one is no danger.
const SUSPICIOUS_SIZE: u64 = 1 << 30;

impl Listing {
    /// Whether any entry needs a password.
    pub fn is_encrypted(&self) -> bool {
        self.hides_names || self.entries.iter().any(|entry| entry.encrypted)
    }

    /// The size of every file together, as far as the archive says it.
    pub fn total_size(&self) -> u64 {
        self.entries
            .iter()
            .filter_map(|entry| entry.size)
            .fold(0, u64::saturating_add)
    }

    /// How many entries are never extracted.
    pub fn blocked(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.is_blocked())
            .count()
    }

    /// How many times bigger it gets, when that looks like a trap made to fill the disk.
    pub fn suspicious_growth(&self) -> Option<u64> {
        let total = self.total_size();
        let times = total / self.archive_size.max(1);
        (total >= SUSPICIOUS_SIZE && times >= SUSPICIOUS_RATIO).then_some(times)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn listing(archive_size: u64, sizes: &[u64]) -> Listing {
        Listing {
            format: Format::Zip,
            entries: sizes
                .iter()
                .map(|size| Entry {
                    size: Some(*size),
                    ..Entry::new("a", EntryKind::File)
                })
                .collect(),
            archive_size,
            parts: 1,
            hides_names: false,
            version: None,
            truncated: false,
        }
    }

    #[test]
    fn a_small_archive_that_grows_without_measure_is_suspicious() {
        let gigabyte = 1 << 30;
        assert_eq!(
            listing(42_000, &[gigabyte; 5]).suspicious_growth(),
            Some(127_826)
        );
        assert_eq!(listing(gigabyte, &[gigabyte; 5]).suspicious_growth(), None);
        assert_eq!(listing(100, &[1_000_000]).suspicious_growth(), None);
        assert_eq!(listing(0, &[]).suspicious_growth(), None);
        assert_eq!(listing(1, &[u64::MAX; 2]).total_size(), u64::MAX);
    }

    #[test]
    fn what_leaves_the_destination_is_blocked() {
        let entry = |path: &str| Entry::new(path, EntryKind::File);
        assert!(entry("../.bashrc").is_blocked());
        assert!(!entry("a/b").is_blocked());
    }
}
