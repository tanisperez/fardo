//! Taking the files out of an archive, and testing them.
//!
//! The paths and the links come from a stranger. Every part of a path is a plain name (see
//! [`fardo_core::path`]), a file is always made new, and the links are made at the end, when nothing
//! can be written through them.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, UNIX_EPOCH};

use fardo_core::{Entry, EntryKind, Listing, path};

use crate::error::{Error, Result};
use crate::read::Sink;
use crate::unfinished::PART;
use crate::{Archive, Control, disk, unfinished};

/// What to do with a file that is already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OnConflict {
    /// Ask each time.
    #[default]
    Ask,
    /// Leave the one that is there.
    Skip,
    /// Put the one of the archive in its place.
    Replace,
    /// Give another name to the one of the archive.
    KeepBoth,
}

/// A file of the archive and the one that is already there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// The entry of the archive.
    pub entry: usize,
    /// The file of the disk.
    pub path: PathBuf,
    /// The size of the one that is there.
    pub size: u64,
    /// The date of the one that is there.
    pub modified: Option<i64>,
    /// How many more there are after this one.
    pub others: usize,
}

/// What somebody answered to a [`Conflict`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// What to do. [`OnConflict::Ask`] is the same as skipping.
    Do {
        /// With this file.
        action: OnConflict,
        /// And with the others.
        all: bool,
    },
    /// Stop everything.
    Cancel,
}

/// How an archive is extracted.
pub struct Extraction<'a> {
    /// Where each entry goes, relative to the folder; `None` for the ones that stay.
    pub targets: &'a [Option<String>],
    /// The destination. It is made when it is not there.
    pub folder: &'a Path,
    /// What to do with what is already there.
    pub on_conflict: OnConflict,
    /// Whether the files keep the dates and the permissions they have in the archive.
    pub keep_attributes: bool,
    /// Asks a person, and waits.
    pub ask: &'a (dyn Fn(Conflict) -> Answer + Sync),
}

/// An entry that could not be extracted.
#[derive(Debug)]
pub struct Failed {
    /// The entry of the archive.
    pub entry: usize,
    /// Why.
    pub error: Error,
}

/// What was extracted.
#[derive(Debug, Default)]
pub struct Extracted {
    /// The files that are on the disk.
    pub files: usize,
    /// The files that were left because there was another one.
    pub skipped: usize,
    /// What could not be extracted.
    pub failed: Vec<Failed>,
    /// Whether the archive is cut, or the sum of all of it is not right.
    pub ends_badly: bool,
    /// Where each file ended, by its entry.
    pub paths: HashMap<usize, PathBuf>,
}

/// Extracts what is wanted of an archive. What was extracted before a cancellation stays.
pub fn extract(archive: &Archive, extraction: Extraction, control: &Control) -> Result<Extracted> {
    archive.check_current()?;
    if archive.needs_password(extraction.targets) {
        return Err(Error::PasswordNeeded);
    }
    let listing = archive.listing();
    fs::create_dir_all(extraction.folder)?;
    unfinished::clean(extraction.folder);
    let mut extractor = Extractor::new(listing, archive.path(), extraction, control);
    extractor.make_folders()?;
    extractor.count_conflicts();
    archive.start(control, |index| extractor.is_wanted(index));
    archive.source().read(&mut extractor, control)?;
    extractor.finish()
}

/// Extracts one file into a folder, with its own name, and says where it is.
pub fn extract_one(
    archive: &Archive,
    entry: usize,
    folder: &Path,
    control: &Control,
) -> Result<PathBuf> {
    let mut targets = vec![None; archive.listing().entries.len()];
    let name = archive
        .listing()
        .entries
        .get(entry)
        .and_then(|entry| Some((*path::split(&entry.path).ok()?.last()?).to_string()));
    if let Some(target) = targets.get_mut(entry) {
        *target = name;
    }
    let extraction = Extraction {
        targets: &targets,
        folder,
        on_conflict: OnConflict::Replace,
        keep_attributes: true,
        ask: &|_| Answer::Cancel,
    };
    let mut extracted = extract(archive, extraction, control)?;
    match (extracted.paths.remove(&entry), extracted.failed.pop()) {
        (Some(path), _) => Ok(path),
        (None, Some(failed)) => Err(failed.error),
        (None, None) => Err(Error::Unsupported("this entry is not a file".to_string())),
    }
}

/// A file that is being written.
struct Writing {
    entry: usize,
    /// Its name when it is whole.
    path: PathBuf,
    /// Its name until then, when it takes the place of another one.
    unfinished: Option<PathBuf>,
}

struct Extractor<'a> {
    listing: Arc<Listing>,
    extraction: Extraction<'a>,
    control: Control,
    on_conflict: OnConflict,
    conflicts_left: usize,
    /// The folders that are known to be there.
    folders: HashSet<PathBuf>,
    /// The files of this extraction: an archive can have the same one twice, and the last wins.
    written: HashSet<PathBuf>,
    writing: Option<Writing>,
    /// The target of a link that only its bytes say.
    link: Arc<Mutex<Vec<u8>>>,
    links: Vec<(usize, String)>,
    pending: Vec<bool>,
    /// How many of them are pending.
    left: usize,
    zone: Option<Vec<u8>>,
    report: Extracted,
}

/// The longest target of a link.
const MAX_LINK: usize = 64 * 1024;

impl<'a> Extractor<'a> {
    fn new(
        listing: &Arc<Listing>,
        archive: &Path,
        extraction: Extraction<'a>,
        control: &Control,
    ) -> Self {
        let mut extractor = Self {
            listing: listing.clone(),
            control: control.clone(),
            on_conflict: extraction.on_conflict,
            extraction,
            conflicts_left: 0,
            folders: HashSet::new(),
            written: HashSet::new(),
            writing: None,
            link: Arc::default(),
            links: Vec::new(),
            pending: Vec::new(),
            left: 0,
            zone: zone(archive),
            report: Extracted::default(),
        };
        extractor.pending = (0..listing.entries.len())
            .map(|index| extractor.is_wanted(index))
            .collect();
        extractor.left = extractor.pending.iter().filter(|pending| **pending).count();
        extractor
    }

    fn entry(&self, index: usize) -> &Entry {
        &self.listing.entries[index]
    }

    /// Whether the bytes of an entry are needed.
    fn is_wanted(&self, index: usize) -> bool {
        let target = self.extraction.targets.get(index);
        target.is_some_and(Option::is_some)
            && match &self.listing.entries[index].kind {
                EntryKind::File => true,
                EntryKind::Link(target) => target.is_empty(),
                EntryKind::Folder | EntryKind::HardLink(_) => false,
            }
    }

    fn fail(&mut self, entry: usize, error: Error) {
        self.report.failed.push(Failed { entry, error });
    }

    /// The path of an entry on the disk, with its folders made.
    fn place(&mut self, index: usize) -> Result<Option<PathBuf>> {
        let Some(Some(target)) = self.extraction.targets.get(index) else {
            return Ok(None);
        };
        let parts = path::split(target).map_err(|_| Error::Outside)?;
        let mut path = self.extraction.folder.to_path_buf();
        for (at, part) in parts.iter().enumerate() {
            if cfg!(windows) {
                path.push(path::windows_name(part));
            } else {
                path.push(part);
            }
            if at + 1 < parts.len() {
                self.make_folder(&path)?;
            }
        }
        Ok(Some(path))
    }

    fn make_folder(&mut self, path: &Path) -> Result<()> {
        if self.folders.contains(path) {
            return Ok(());
        }
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && path.is_dir() => {}
            Err(error) => return Err(error.into()),
        }
        self.folders.insert(path.to_path_buf());
        Ok(())
    }

    /// Makes the folders the archive has, so that the empty ones are there too.
    fn make_folders(&mut self) -> Result<()> {
        for index in 0..self.listing.entries.len() {
            if self.entry(index).kind != EntryKind::Folder {
                continue;
            }
            let made = self.place(index).and_then(|path| match path {
                Some(path) => self.make_folder(&path),
                None => Ok(()),
            });
            match made {
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => self.fail(index, error),
                Ok(()) => {}
            }
        }
        Ok(())
    }

    /// Counts what is already there, to say how many questions are left.
    fn count_conflicts(&mut self) {
        if self.on_conflict != OnConflict::Ask {
            return;
        }
        let folder = self.extraction.folder;
        self.conflicts_left = self
            .extraction
            .targets
            .iter()
            .enumerate()
            .filter(|(index, _)| self.entry(*index).kind != EntryKind::Folder)
            .filter_map(|(_, target)| target.as_deref())
            .filter(|target| {
                fs::symlink_metadata(folder.join(target)).is_ok_and(|there| !there.is_dir())
            })
            .count();
    }

    /// Where an entry is written at last, once it is known what to do with the one that is there,
    /// and whether it takes its place. `None` when it is left.
    fn settle(&mut self, index: usize, path: PathBuf) -> Result<Option<(PathBuf, bool)>> {
        let Ok(there) = fs::symlink_metadata(&path) else {
            return Ok(Some((path, false)));
        };
        if there.is_dir() {
            return Err(Error::Exists);
        }
        if self.written.contains(&path) {
            return Ok(Some((path, true)));
        }
        let mut action = self.on_conflict;
        if action == OnConflict::Ask {
            self.conflicts_left = self.conflicts_left.saturating_sub(1);
            let answer = (self.extraction.ask)(Conflict {
                entry: index,
                path: path.clone(),
                size: there.len(),
                modified: disk::modified(&there),
                others: self.conflicts_left,
            });
            match answer {
                Answer::Cancel => {
                    self.control.cancel();
                    return Err(Error::Cancelled);
                }
                Answer::Do { action: told, all } => {
                    action = told;
                    if all {
                        self.on_conflict = told;
                    }
                }
            }
        }
        match action {
            OnConflict::Ask | OnConflict::Skip => {
                self.report.skipped += 1;
                Ok(None)
            }
            OnConflict::Replace => Ok(Some((path, true))),
            OnConflict::KeepBoth => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = path::free_name(&name, |name| {
                    fs::symlink_metadata(path.with_file_name(name)).is_ok()
                });
                Ok(Some((path.with_file_name(name), false)))
            }
        }
    }

    /// Opens the file of an entry.
    fn start(&mut self, index: usize) -> Result<Option<Box<dyn Write>>> {
        let Some(path) = self.place(index)? else {
            return Ok(None);
        };
        let Some((path, replaces)) = self.settle(index, path)? else {
            return Ok(None);
        };
        let unfinished = replaces.then(|| part_name(&path));
        let writing = unfinished.as_ref().unwrap_or(&path);
        // Always a new file: whatever is there, a link included, is never written through.
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(writing)?;
        if replaces {
            unfinished::hold(&file);
        }
        self.writing = Some(Writing {
            entry: index,
            path,
            unfinished,
        });
        Ok(Some(Box::new(BufWriter::with_capacity(
            1 << 16,
            Output {
                file,
                control: self.control.clone(),
                left: self.entry(index).size,
            },
        ))))
    }

    /// Gives a whole file its name, its date and its permissions.
    fn keep(&mut self, writing: Writing) -> Result<()> {
        let entry = self.entry(writing.entry);
        let (modified, mode) = match self.extraction.keep_attributes {
            true => (entry.modified, entry.mode),
            false => (None, None),
        };
        let written = writing.unfinished.as_ref().unwrap_or(&writing.path);
        if let Some(mode) = mode {
            set_mode(written, mode);
        }
        if let Some(zone) = &self.zone {
            mark(written, zone);
        }
        set_modified(written, modified);
        if let Some(unfinished) = &writing.unfinished {
            replace(unfinished, &writing.path)?;
        }
        self.written.insert(writing.path.clone());
        self.report.files += 1;
        self.report.paths.insert(writing.entry, writing.path);
        self.control.finished(writing.entry);
        Ok(())
    }

    /// The links and the dates of the folders, once every file is there.
    fn finish(mut self) -> Result<Extracted> {
        for index in 0..self.pending.len() {
            if self.pending[index] {
                self.fail(
                    index,
                    Error::Damaged("the archive ends before this file".to_string()),
                );
            }
        }
        self.copy_hard_links()?;
        self.make_links()?;
        // From the deepest one: a date changes when something is made inside.
        for index in (0..self.listing.entries.len()).rev() {
            if !self.extraction.keep_attributes {
                break;
            }
            if self.entry(index).kind != EntryKind::Folder {
                continue;
            }
            if let Ok(Some(path)) = self.place(index) {
                let entry = self.entry(index);
                if let Some(mode) = entry.mode {
                    set_mode(&path, mode | 0o700);
                }
                set_modified(&path, entry.modified);
            }
        }
        Ok(self.report)
    }

    /// The other names of a file: each one is a copy, so changing one leaves the others alone.
    fn copy_hard_links(&mut self) -> Result<()> {
        let links: Vec<(usize, String)> = self.told_links(|kind| match kind {
            EntryKind::HardLink(target) => Some(target.clone()),
            _ => None,
        });
        if links.is_empty() {
            return Ok(());
        }
        let clean = |path: &str| path::split(path).ok().map(|parts| parts.join("/"));
        let mut places: HashMap<String, PathBuf> = HashMap::new();
        for (entry, place) in &self.report.paths {
            if let Some(path) = clean(&self.entry(*entry).path) {
                places.insert(path, place.clone());
            }
        }
        for (index, target) in links {
            self.control.check()?;
            let original = clean(&target).and_then(|target| places.get(&target).cloned());
            let copied = match original {
                Some(original) => self.copy(index, &original),
                None => Err(Error::Unsupported(
                    "the file it repeats was not extracted".to_string(),
                )),
            };
            match copied {
                Ok(()) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => self.fail(index, error),
            }
            if let (Some(path), Some(place)) = (
                clean(&self.entry(index).path),
                self.report.paths.get(&index),
            ) {
                places.insert(path, place.clone());
            }
        }
        Ok(())
    }

    fn copy(&mut self, index: usize, original: &Path) -> Result<()> {
        let Some(path) = self.place(index)? else {
            return Ok(());
        };
        let Some((path, replaces)) = self.settle(index, path)? else {
            return Ok(());
        };
        let unfinished = replaces.then(|| part_name(&path));
        fs::copy(original, unfinished.as_ref().unwrap_or(&path))?;
        self.keep(Writing {
            entry: index,
            path,
            unfinished,
        })
    }

    /// The links the listing knows, of the entries that are wanted.
    fn told_links(&self, target: impl Fn(&EntryKind) -> Option<String>) -> Vec<(usize, String)> {
        self.listing
            .entries
            .iter()
            .zip(self.extraction.targets)
            .enumerate()
            .filter(|(_, (_, wanted))| wanted.is_some())
            .filter_map(|(index, (entry, _))| Some((index, target(&entry.kind)?)))
            .collect()
    }

    fn make_links(&mut self) -> Result<()> {
        let mut links = std::mem::take(&mut self.links);
        links.extend(self.told_links(|kind| match kind {
            EntryKind::Link(target) if !target.is_empty() => Some(target.clone()),
            _ => None,
        }));
        for (index, target) in links {
            match self.make_link(index, &target) {
                Ok(()) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => self.fail(index, error),
            }
        }
        Ok(())
    }

    fn make_link(&mut self, index: usize, target: &str) -> Result<()> {
        // It is measured from where it goes, that can be less deep than where it was.
        let inside = self
            .extraction
            .targets
            .get(index)
            .and_then(Option::as_deref)
            .and_then(|path| path::split(path).ok())
            .is_some_and(|parts| path::link_stays_inside(&parts, target));
        if !inside {
            return Err(Error::Outside);
        }
        let Some(path) = self.place(index)? else {
            return Ok(());
        };
        let Some((path, replaces)) = self.settle(index, path)? else {
            return Ok(());
        };
        if replaces {
            fs::remove_file(&path)?;
        }
        link(target, &path)?;
        self.report.files += 1;
        self.control.finished(index);
        Ok(())
    }
}

impl Sink for Extractor<'_> {
    fn is_done(&self) -> bool {
        self.left == 0
    }

    fn ends_badly(&mut self) {
        self.report.ends_badly = true;
    }

    fn wants(&self, index: usize) -> bool {
        self.pending.get(index).copied().unwrap_or_default()
    }

    fn open(&mut self, index: usize) -> Result<Option<Box<dyn Write>>> {
        self.left -= usize::from(self.pending[index]);
        self.pending[index] = false;
        if matches!(self.entry(index).kind, EntryKind::Link(_)) {
            let link = self.link.clone();
            link.lock().unwrap_or_else(PoisonError::into_inner).clear();
            return Ok(Some(Box::new(LinkOutput(link))));
        }
        match self.start(index) {
            Ok(output) => Ok(output),
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => {
                self.fail(index, error);
                Ok(None)
            }
        }
    }

    fn close(&mut self, index: usize, outcome: Result<()>) -> Result<()> {
        if matches!(self.entry(index).kind, EntryKind::Link(_)) {
            let bytes =
                std::mem::take(&mut *self.link.lock().unwrap_or_else(PoisonError::into_inner));
            match outcome {
                Ok(()) => {
                    let target = String::from_utf8_lossy(&bytes).into_owned();
                    self.links.push((index, target));
                }
                Err(error) => self.fail(index, error),
            }
            return Ok(());
        }
        let Some(writing) = self.writing.take() else {
            return Ok(());
        };
        let written = writing.unfinished.as_ref().unwrap_or(&writing.path).clone();
        match outcome.and_then(|()| self.keep(writing)) {
            Ok(()) => Ok(()),
            Err(error) => {
                // Half a file is worse than none: it looks right.
                let _ = fs::remove_file(written);
                if error.is_fatal() && !matches!(error, Error::Cancelled) {
                    return Err(error);
                }
                self.fail(index, error);
                Ok(())
            }
        }
    }
}

/// A file that never gets more bytes than its entry says.
struct Output {
    file: File,
    control: Control,
    left: Option<u64>,
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(left) = &mut self.left {
            *left = left.checked_sub(buf.len() as u64).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the file is bigger than the archive says",
                )
            })?;
        }
        self.file.write_all(buf)?;
        self.control.files(buf.len())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

struct LinkOutput(Arc<Mutex<Vec<u8>>>);

impl Write for LinkOutput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut target = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if target.len() + buf.len() > MAX_LINK {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the target of a link is too long",
            ));
        }
        target.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The name of a file until it takes the place of another one.
fn part_name(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = path::free_name(&format!(".{name}{PART}"), |name| {
        fs::symlink_metadata(path.with_file_name(name)).is_ok()
    });
    path.with_file_name(name)
}

/// Puts a file in the place of another one.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    // Windows does not replace a file that is only for reading.
    #[cfg(windows)]
    if let Ok(metadata) = fs::metadata(to)
        && metadata.permissions().readonly()
    {
        let mut permissions = metadata.permissions();
        #[expect(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(to, permissions);
    }
    fs::rename(from, to)
}

fn set_modified(path: &Path, modified: Option<i64>) {
    let since = modified.map(|modified| (modified, Duration::from_secs(modified.unsigned_abs())));
    let modified = match since {
        Some((0.., since)) => UNIX_EPOCH.checked_add(since),
        Some((_, before)) => UNIX_EPOCH.checked_sub(before),
        None => None,
    };
    if let Some(modified) = modified {
        let _ = fs::set_times(path, fs::FileTimes::new().set_modified(modified));
    }
}

/// The permissions of the archive, without what the ones of a new file here do not allow.
fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(metadata) = fs::metadata(path) else {
            return;
        };
        // Whoever can read a new file here can run it.
        let new = metadata.permissions().mode() & 0o777;
        let allowed = new | ((new & 0o444) >> 2);
        let _ = fs::set_permissions(path, fs::Permissions::from_mode((mode & allowed) | 0o400));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

#[cfg(unix)]
fn link(target: &str, path: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

#[cfg(windows)]
fn link(target: &str, path: &Path) -> io::Result<()> {
    let target = target.replace('/', "\\");
    let is_folder = path
        .parent()
        .is_some_and(|folder| folder.join(&target).is_dir());
    if is_folder {
        std::os::windows::fs::symlink_dir(target, path)
    } else {
        std::os::windows::fs::symlink_file(target, path)
    }
}

/// The mark Windows puts on what comes from the Internet, so that what is extracted has it too.
fn zone(archive: &Path) -> Option<Vec<u8>> {
    if !cfg!(windows) {
        return None;
    }
    let mut name = archive.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    fs::read(name).ok()
}

fn mark(path: &Path, zone: &[u8]) {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    let _ = fs::write(name, zone);
}

/// What testing an archive found.
#[derive(Debug, Default)]
pub struct Tested {
    /// The files that are right.
    pub good: usize,
    /// The files that are not.
    pub failed: Vec<Failed>,
    /// Whether the archive is cut, or the sum of all of it is not right.
    pub ends_badly: bool,
}

/// Reads every file of an archive to nowhere, and checks its sums.
pub fn test(archive: &Archive, control: &Control) -> Result<Tested> {
    archive.check_current()?;
    let listing = archive.listing();
    let pending: Vec<bool> = listing
        .entries
        .iter()
        .map(|entry| matches!(entry.kind, EntryKind::File | EntryKind::Link(_)))
        .collect();
    if archive.password().is_none() && listing.is_encrypted() {
        return Err(Error::PasswordNeeded);
    }
    let mut tester = Tester {
        // A TAR or an ISO says where a link points in its index: there is nothing else to read.
        pending: pending
            .iter()
            .zip(&listing.entries)
            .map(|(pending, entry)| {
                *pending && !matches!(&entry.kind, EntryKind::Link(target) if !target.is_empty())
            })
            .collect(),
        listing: listing.clone(),
        control: control.clone(),
        report: Tested {
            ends_badly: listing.truncated,
            ..Tested::default()
        },
    };
    archive.start(control, |index| tester.wants(index));
    archive.source().read(&mut tester, control)?;
    for entry in 0..tester.pending.len() {
        if tester.pending[entry] {
            tester.report.failed.push(Failed {
                entry,
                error: Error::Damaged("the archive ends before this file".to_string()),
            });
        }
    }
    Ok(tester.report)
}

struct Tester {
    pending: Vec<bool>,
    listing: Arc<Listing>,
    control: Control,
    report: Tested,
}

struct Nowhere(Control);

impl Write for Nowhere {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.files(buf.len())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sink for Tester {
    fn ends_badly(&mut self) {
        self.report.ends_badly = true;
    }

    fn wants(&self, index: usize) -> bool {
        self.pending.get(index).copied().unwrap_or_default()
    }

    fn open(&mut self, index: usize) -> Result<Option<Box<dyn Write>>> {
        self.pending[index] = false;
        Ok(Some(Box::new(Nowhere(self.control.clone()))))
    }

    fn close(&mut self, index: usize, outcome: Result<()>) -> Result<()> {
        match outcome {
            Ok(()) => {
                if self.listing.entries[index].kind == EntryKind::File {
                    self.report.good += 1;
                }
                self.control.finished(index);
            }
            Err(error) => self.report.failed.push(Failed {
                entry: index,
                error,
            }),
        }
        Ok(())
    }
}
