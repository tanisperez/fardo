//! RAR, from 1.3 to 7. Fardo only reads it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use fardo_core::{Entry, EntryKind};
use rars::{
    Archive, ArchiveFamily, ArchiveMember, ArchiveMemberDetail, ArchiveReadOptions, ArchiveReader,
    ErrorKind, ExtractionDecision, ExtractionErrorAction, ReadCancellation,
};

use super::{Listed, Sink};
use crate::Control;
use crate::error::{Error, Result};

/// The biggest dictionary that is read: what RAR 7 makes when nobody asks for more.
const MAX_DICTIONARY: u64 = 4 << 30;

fn error(error: &rars::Error) -> Error {
    match error.kind() {
        ErrorKind::PasswordRequired => Error::PasswordNeeded,
        ErrorKind::BadPassword => Error::WrongPassword,
        ErrorKind::UnsupportedFeature | ErrorKind::UnsupportedFormat => {
            Error::Unsupported(error.to_string())
        }
        ErrorKind::ResourceLimit => Error::Unsupported(error.to_string()),
        ErrorKind::Cancelled => Error::Cancelled,
        ErrorKind::SourceChanged => Error::Changed,
        _ => Error::Damaged(error.to_string()),
    }
}

/// Every volume of the archive, whichever one was opened.
pub(crate) fn volumes(path: &Path) -> Vec<PathBuf> {
    rars::volume_name::find_set(path)
}

fn options<'a>(password: Option<&'a str>) -> ArchiveReadOptions<'a> {
    ArchiveReadOptions::with_optional_password(password.map(str::as_bytes))
        .with_max_rar50_dictionary_bytes(MAX_DICTIONARY)
}

fn open(paths: &[PathBuf], password: Option<&str>) -> Result<Vec<Archive>> {
    paths
        .iter()
        .map(|path| {
            ArchiveReader::read_path_with_options(path, options(password))
                .map_err(|failure| error(&failure))
        })
        .collect()
}

/// The name of the volume that follows `known` ones, from the name of any of them.
fn volume_name(known: Option<&PathBuf>, index: usize) -> String {
    let named = known.and_then(|path| match rars::volume_name::part_width(path) {
        Some(width) => rars::volume_name::part_style(path, index, width),
        None if index == 0 => Some(path.with_extension("rar")),
        None => rars::volume_name::old_style(path, index),
    });
    named.as_deref().and_then(Path::file_name).map_or_else(
        || (index + 1).to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn members(paths: &[PathBuf], archives: &[Archive]) -> Result<Vec<ArchiveMember>> {
    let last = archives.last();
    if last.is_some_and(|last| last.has_next_volume() == Some(true)) {
        return Err(Error::MissingPart(volume_name(
            paths.first(),
            archives.len(),
        )));
    }
    if archives.first().and_then(Archive::is_first_volume) == Some(false) {
        return Err(Error::MissingPart(volume_name(paths.first(), 0)));
    }
    match archives {
        [archive] => Ok(archive.members().collect()),
        archives => rars::volume_members(archives).map_err(|failure| error(&failure)),
    }
}

pub(super) fn list(paths: &[PathBuf], password: Option<&str>, control: &Control) -> Result<Listed> {
    let archives = open(paths, password)?;
    control.check()?;
    let encoding = rars::detect_volume_legacy_name_encoding(&archives);
    let entries = members(paths, &archives)?
        .iter()
        .map(|member| {
            let name = member
                .decoded_name(encoding)
                .map(|name| name.into_owned())
                .unwrap_or_else(|_| member.meta.name.clone());
            entry(member, String::from_utf8_lossy(&name).into_owned())
        })
        .collect();
    let first = archives.first();
    Ok(Listed {
        entries,
        hides_names: first.is_some_and(Archive::has_encrypted_headers),
        version: first.and_then(|archive| match archive.family() {
            ArchiveFamily::Rar13 => Some("1.3"),
            ArchiveFamily::Rar15To40 => Some("4"),
            ArchiveFamily::Rar50Plus => Some("5"),
            _ => None,
        }),
        truncated: archives
            .iter()
            .any(|archive| archive.truncation().is_some()),
    })
}

fn entry(member: &ArchiveMember, name: String) -> Entry {
    let meta = &member.meta;
    let old = meta.family != ArchiveFamily::Rar50Plus;
    // Before RAR 5, the bar was the one of Windows.
    let path = if old { name.replace('\\', "/") } else { name };
    let on_unix = matches!(meta.attr_source(), rars::AttrSource::Unix);
    let mode = on_unix.then_some(meta.file_attr as u32);
    let kind = match &member.detail {
        ArchiveMemberDetail::Rar50Plus {
            redirection: Some(link),
            ..
        } => {
            let target = String::from_utf8_lossy(&link.target_name).into_owned();
            match link.redirection_type {
                // A hard link, and a file that was stored only once.
                4 | 5 => EntryKind::HardLink(target),
                _ => EntryKind::Link(target.replace('\\', "/")),
            }
        }
        _ if meta.is_directory => EntryKind::Folder,
        _ if mode.is_some_and(|mode| mode & 0o170_000 == 0o120_000) => {
            EntryKind::Link(String::new())
        }
        _ => EntryKind::File,
    };
    let is_file = !matches!(kind, EntryKind::Folder | EntryKind::HardLink(_));
    Entry {
        size: is_file.then_some(meta.unpacked_size),
        packed: is_file.then_some(meta.packed_size),
        modified: meta.modification_time().map(|time| time.unix_seconds()),
        mode: mode.map(|mode| mode & 0o777),
        crc: member.crc32(),
        encrypted: meta.is_encrypted,
        ..Entry::new(path, kind)
    }
}

/// What the callbacks of the library share.
struct Shared<'a> {
    sink: &'a mut dyn Sink,
    /// The entry whose bytes are being written.
    open: Option<usize>,
    /// The error that stops everything, that the library only sees as "something failed".
    stopped: Option<Error>,
}

impl Shared<'_> {
    /// Opens an entry, after closing the one before it.
    fn start(&mut self, index: usize) -> rars::Result<Option<Box<dyn Write>>> {
        self.finish(Ok(()))?;
        let opened = self.sink.open(index);
        let opened = self.keep(opened)?;
        if opened.is_some() {
            self.open = Some(index);
        }
        Ok(opened)
    }

    fn finish(&mut self, outcome: Result<()>) -> rars::Result<()> {
        match self.open.take() {
            Some(index) => {
                let closed = self.sink.close(index, outcome);
                self.keep(closed)
            }
            None => Ok(()),
        }
    }

    /// Keeps an error for [`read`], and gives the library one of its own.
    fn keep<T>(&mut self, result: Result<T>) -> rars::Result<T> {
        result.map_err(|error| {
            self.stopped = Some(error);
            rars::Error::Cancelled
        })
    }
}

fn lock<'a, 'b>(shared: &'a Mutex<Shared<'b>>) -> MutexGuard<'a, Shared<'b>> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn read(
    paths: &[PathBuf],
    password: Option<&str>,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<()> {
    let archives = open(paths, password)?;
    let members = members(paths, &archives)?;
    let wanted: Vec<bool> = (0..members.len()).map(|index| sink.wants(index)).collect();
    let needs_password =
        |(member, wanted): (&ArchiveMember, &bool)| *wanted && member.meta.is_encrypted;
    if password.is_none() && members.iter().zip(&wanted).any(needs_password) {
        return Err(Error::PasswordNeeded);
    }

    let shared = Mutex::new(Shared {
        sink,
        open: None,
        stopped: None,
    });
    let cancellation = ReadCancellation::new();
    let on_error = |_: &ArchiveMember, failure: &rars::Error| {
        let failure = control.blame(error(failure));
        let fatal = failure.is_fatal();
        let mut shared = lock(&shared);
        if fatal && shared.stopped.is_none() {
            shared.stopped = Some(failure);
            return Ok(ExtractionErrorAction::Abort);
        }
        shared.finish(Err(failure))?;
        Ok(ExtractionErrorAction::Continue)
    };
    let verified = || lock(&shared).finish(Ok(()));
    let options = options(password)
        .with_cancellation(&cancellation)
        // What nobody wants of a solid archive is decoded to get to the next one.
        .with_solid_skip_budget(u64::MAX)
        .with_member_error_handler(&on_error)
        .with_member_verified(&verified);

    let mut at = 0;
    let outcome = if let [archive] = archives.as_slice() {
        archive
            .extract_with_control(options, |_| {
                let index = at;
                at += 1;
                if control.is_cancelled() {
                    cancellation.cancel();
                }
                if !wanted.get(index).copied().unwrap_or_default() {
                    return Ok(ExtractionDecision::Skip);
                }
                control.at_entry(index);
                Ok(match lock(&shared).start(index)? {
                    Some(output) => ExtractionDecision::Extract(output),
                    None => ExtractionDecision::Skip,
                })
            })
            .map(drop)
    } else {
        // A set only calls for what is not a link, in order.
        let mut files = members
            .iter()
            .enumerate()
            .filter(|(_, member)| !is_left_out(member))
            .map(|(index, _)| index);
        rars::extract_volumes_to_with_options(&archives, options, |_| {
            let index = files.next().unwrap_or(usize::MAX);
            if control.is_cancelled() {
                cancellation.cancel();
            }
            if !wanted.get(index).copied().unwrap_or_default() {
                return Ok(Box::new(std::io::sink()));
            }
            control.at_entry(index);
            let output = lock(&shared).start(index)?;
            Ok(output.unwrap_or_else(|| Box::new(std::io::sink())))
        })
    };

    let mut shared = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
    if let Some(error) = shared.stopped.take() {
        let _ = shared.finish(Err(Error::Cancelled));
        return Err(error);
    }
    let outcome = outcome.map_err(|failure| control.blame(error(&failure)));
    match outcome {
        Err(failure) if failure.is_fatal() => {
            let _ = shared.finish(Err(Error::Cancelled));
            Err(failure)
        }
        // What is after a member that nobody could pass was never opened.
        outcome => {
            let _ = shared.finish(outcome);
            shared.stopped.take().map_or(Ok(()), Err)
        }
    }
}

/// Whether the library does not ask where to put a member of a set: the links.
fn is_left_out(member: &ArchiveMember) -> bool {
    let entry = entry(member, String::new());
    matches!(entry.kind, EntryKind::Link(_) | EntryKind::HardLink(_))
}
