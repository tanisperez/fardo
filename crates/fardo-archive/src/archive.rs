//! An archive that is open: its index, and how to read it again.

use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::SystemTime;

use fardo_core::{Entry, EntryKind, Format, Listing};

use crate::control::Measure;
use crate::error::{Error, Result};
use crate::parts::{PartsReader, find_parts};
use crate::read::{Sink, Source};
use crate::{Control, detect, read};

/// An archive whose index was read. Nothing of it stays open on the disk.
#[derive(Debug, Clone)]
pub struct Archive {
    paths: Vec<PathBuf>,
    /// The size and the date of each file, to know whether they are still the same.
    stamps: Vec<Stamp>,
    listing: Arc<Listing>,
    password: Option<String>,
    /// A program that extracts itself: changing it would lose the program.
    is_program: bool,
}

/// What tells a file from the one it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stamp(u64, Option<SystemTime>);

impl Stamp {
    pub(crate) fn of(path: &Path) -> io::Result<Self> {
        let metadata = path.metadata()?;
        Ok(Self(metadata.len(), metadata.modified().ok()))
    }
}

/// How much is read to know that a password is right.
const PROBE: u64 = 1 << 20;

impl Archive {
    /// Reads the index of an archive. Any part of a split one opens all of it. An archive that
    /// hides its names fails with [`Error::PasswordNeeded`] without a password.
    pub fn open(path: &Path, password: Option<&str>, control: &Control) -> Result<Self> {
        let mut paths = find_parts(path)?;
        let mut input = PartsReader::open(&paths)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let format = detect::detect(&mut input, &name)?.ok_or(Error::NotAnArchive)?;
        let mut magic = [0; 2];
        input.seek(SeekFrom::Start(0))?;
        input.read_exact(&mut magic)?;
        drop(input);
        if format == Format::Rar {
            paths = read::rar_volumes(path);
        }
        let stamps = paths
            .iter()
            .map(|path| Stamp::of(path))
            .collect::<io::Result<Vec<_>>>()?;
        let archive_size = stamps.iter().map(|stamp| stamp.0).sum();
        control.start(Measure::Archive, archive_size);
        let source = Source {
            paths: &paths,
            format,
            password,
        };
        let listed = source.list(control)?;
        let archive = Self {
            stamps,
            listing: Arc::new(Listing {
                format,
                entries: listed.entries,
                archive_size,
                parts: paths.len(),
                hides_names: listed.hides_names,
                version: listed.version,
                truncated: listed.truncated,
            }),
            password: None,
            is_program: &magic == b"MZ",
            paths,
        };
        match password {
            Some(password) if archive.listing.is_encrypted() => {
                archive.with_password(password, control)
            }
            _ => Ok(archive),
        }
    }

    /// The same archive with its password, when it is the right one.
    pub fn with_password(mut self, password: &str, control: &Control) -> Result<Self> {
        self.password = Some(password.to_string());
        let mut encrypted = self
            .listing
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.encrypted && entry.size.is_none_or(|size| size > 0));
        // In a ZIP each file is alone, so the smallest one is the quickest. In the others, what is
        // at the start needs nothing before it.
        let probe = match self.listing.format {
            Format::Zip => encrypted.min_by_key(|(_, entry)| entry.size),
            _ => encrypted.next(),
        };
        if let Some((entry, _)) = probe {
            let mut sink = Probe::new(entry);
            let read = self.source().read(&mut sink, control);
            if !sink.enough.load(Ordering::Relaxed) {
                match read.and(sink.outcome) {
                    Ok(()) => {}
                    Err(Error::Damaged(_)) => return Err(Error::WrongPassword),
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(self)
    }

    /// Its index.
    pub fn listing(&self) -> &Arc<Listing> {
        &self.listing
    }

    /// Its file, the first one of a split archive.
    pub fn path(&self) -> &Path {
        self.paths.first().map_or(Path::new(""), PathBuf::as_path)
    }

    /// All of its files.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// The name of its file.
    pub fn name(&self) -> String {
        let name = self.path().file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// The password it was opened with.
    pub fn password(&self) -> Option<&str> {
        self.password.as_deref()
    }

    /// Whether some of the entries that somebody wants need a password that nobody gave.
    pub fn needs_password(&self, targets: &[Option<String>]) -> bool {
        self.password.is_none()
            && self
                .listing
                .entries
                .iter()
                .zip(targets)
                .any(|(entry, target)| entry.encrypted && target.is_some())
    }

    /// Whether its content can be changed.
    pub fn can_modify(&self) -> bool {
        self.listing.format.can_modify()
            && self.paths.len() == 1
            && !self.listing.truncated
            && !self.is_program
    }

    /// Whether its files are still the ones that were opened.
    pub fn is_current(&self) -> bool {
        self.paths
            .iter()
            .zip(&self.stamps)
            .all(|(path, stamp)| Stamp::of(path).is_ok_and(|now| now == *stamp))
    }

    pub(crate) fn check_current(&self) -> Result<()> {
        if self.is_current() {
            Ok(())
        } else {
            Err(Error::Changed)
        }
    }

    pub(crate) fn source(&self) -> Source<'_> {
        Source {
            paths: &self.paths,
            format: self.listing.format,
            password: self.password.as_deref(),
        }
    }

    /// Starts the progress of reading some entries.
    pub(crate) fn start(&self, control: &Control, wanted: impl Fn(usize) -> bool) {
        let sizes: Option<u64> = self
            .listing
            .entries
            .iter()
            .enumerate()
            .filter(|(index, entry)| wanted(*index) && entry.kind == EntryKind::File)
            .map(|(_, entry)| entry.size)
            .sum();
        // A TAR is read from the start whatever is wanted of it, and one file alone does not say
        // its size.
        match (self.listing.format, sizes) {
            (Format::Tar(_), _) | (_, None) => {
                control.start(Measure::Archive, self.listing.archive_size);
            }
            (_, Some(total)) => control.start(Measure::Files, total),
        }
    }

    /// Moves the archive to the trash, with all of its parts.
    pub fn trash(&self) -> Result<()> {
        trash::delete_all(&self.paths).map_err(|error| Error::Io(io::Error::other(error)))
    }
}

/// Every entry of an archive to its own path, without the ones that would leave the destination.
pub fn every_target(entries: &[Entry]) -> Vec<Option<String>> {
    entries
        .iter()
        .map(|entry| {
            fardo_core::path::split(&entry.path)
                .ok()
                .map(|parts| parts.join("/"))
        })
        .collect()
}

/// Reads one entry to nowhere, only to know whether the password opens it.
struct Probe {
    entry: usize,
    read: Arc<AtomicU64>,
    enough: Arc<AtomicBool>,
    outcome: Result<()>,
}

impl Probe {
    fn new(entry: usize) -> Self {
        Self {
            entry,
            read: Arc::default(),
            enough: Arc::default(),
            outcome: Ok(()),
        }
    }
}

struct ProbeWriter {
    read: Arc<AtomicU64>,
    enough: Arc<AtomicBool>,
}

impl Write for ProbeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let before = self.read.fetch_add(buf.len() as u64, Ordering::Relaxed);
        if before >= PROBE {
            self.enough.store(true, Ordering::Relaxed);
            return Err(crate::error::CancelledMark::error());
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sink for Probe {
    fn wants(&self, index: usize) -> bool {
        index == self.entry
    }

    fn open(&mut self, _: usize) -> Result<Option<Box<dyn Write>>> {
        Ok(Some(Box::new(ProbeWriter {
            read: self.read.clone(),
            enough: self.enough.clone(),
        })))
    }

    fn close(&mut self, _: usize, outcome: Result<()>) -> Result<()> {
        self.outcome = outcome;
        Ok(())
    }
}

/// Whether a file is an archive that Fardo opens, by its first bytes.
pub fn is_archive(path: &Path) -> bool {
    if !fs::metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return false;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    find_parts(path)
        .and_then(|paths| PartsReader::open(&paths))
        .and_then(|mut input| detect::detect(&mut input, &name))
        .is_ok_and(|format| format.is_some())
}
