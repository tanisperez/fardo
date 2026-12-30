//! TAR, alone or compressed.

use std::io::Read;

use fardo_core::{Entry, EntryKind, Filter};
use tar::{Archive, EntryType, Header};

use super::{Listed, Sink, Whole, pump, read_error};
use crate::control::Counted;
use crate::error::{Error, Result};
use crate::parts::PartsReader;
use crate::{Control, codec};

pub(super) fn list(
    input: PartsReader,
    filter: Option<Filter>,
    control: &Control,
) -> Result<Listed> {
    list_stream(
        codec::decoder(filter, Counted::archive(input, control))?,
        filter,
        "",
    )
}

/// Remembers whether the last read found nothing. A TAR ends with blocks of zeros: when its last
/// header is not one of them, but the end of the file, what was after it is missing.
struct Ending<R> {
    inner: R,
    is_over: bool,
}

impl<R> Ending<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            is_over: false,
        }
    }

    /// Whether a TAR whose last header was just read is cut. A compressed one is not: its
    /// compression would have failed, so whoever made it did not write the end.
    fn is_cut(&self, filter: Option<Filter>) -> bool {
        self.is_over && filter.is_none()
    }
}

impl<R: Read> Read for Ending<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.is_over = read == 0 && !buf.is_empty();
        Ok(read)
    }
}

/// Lists a TAR. One that is cut gives what it has before the cut.
pub(super) fn list_stream(
    input: impl Read,
    filter: Option<Filter>,
    prefix: &str,
) -> Result<Listed> {
    let mut archive = Archive::new(Ending::new(input));
    let mut listed = Listed::default();
    for file in archive.entries()? {
        let entry = file.and_then(|mut file| describe(&mut file, prefix));
        match entry {
            Ok(entry) => listed.entries.extend(entry),
            Err(error) => {
                let error = read_error(error);
                if error.is_fatal() || listed.entries.is_empty() {
                    return Err(error);
                }
                listed.truncated = true;
                break;
            }
        }
    }
    listed.truncated |= archive.into_inner().is_cut(filter);
    Ok(listed)
}

/// What an entry is, or `None` for what no file of a person is: devices, pipes, and the headers
/// some programs add. Reading and changing skip the same ones.
pub(crate) fn kind(header: &Header, path: &[u8]) -> Option<EntryType> {
    match header.entry_type() {
        // The TAR of before 1988 had no folders: only a name that ends in a bar.
        EntryType::Regular if path.ends_with(b"/") => Some(EntryType::Directory),
        EntryType::Regular | EntryType::Continuous | EntryType::GNUSparse => {
            Some(EntryType::Regular)
        }
        kind @ (EntryType::Directory | EntryType::Symlink | EntryType::Link) => Some(kind),
        _ => None,
    }
}

fn describe<R: Read>(file: &mut tar::Entry<'_, R>, prefix: &str) -> std::io::Result<Option<Entry>> {
    let path = file.path_bytes().into_owned();
    let Some(kind) = kind(file.header(), &path) else {
        return Ok(None);
    };
    let target = || {
        let target = file.link_name_bytes().unwrap_or_default();
        String::from_utf8_lossy(&target).into_owned()
    };
    let kind = match kind {
        EntryType::Directory => EntryKind::Folder,
        EntryType::Symlink => EntryKind::Link(target()),
        // The target of a hard link is a path of the archive.
        EntryType::Link => EntryKind::HardLink(format!("{prefix}{}", target())),
        _ => EntryKind::File,
    };
    let path = format!("{prefix}{}", String::from_utf8_lossy(&path));
    let header = file.header();
    Ok(Some(Entry {
        size: (kind == EntryKind::File).then_some(file.size()),
        modified: header
            .mtime()
            .ok()
            .and_then(|time| i64::try_from(time).ok()),
        mode: header.mode().ok().map(|mode| mode & 0o777),
        ..Entry::new(path, kind)
    }))
}

pub(super) fn read(
    input: PartsReader,
    filter: Option<Filter>,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<()> {
    let input = codec::decoder(filter, Counted::archive(input, control))?;
    read_stream(input, filter, 0, sink, control).map(drop)
}

/// Reads a TAR whose first entry has a number, and returns the number after the last one.
pub(super) fn read_stream(
    input: impl Read,
    filter: Option<Filter>,
    first: usize,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<usize> {
    let mut archive = Archive::new(Ending::new(input));
    let mut index = first;
    for file in archive.entries()? {
        let mut file = match file {
            Ok(_) if sink.is_done() => return Ok(index),
            Ok(file) => file,
            Err(error) => {
                let error = read_error(error);
                // What is after the cut was never opened: the sink knows that it is missing.
                return match error {
                    Error::Damaged(_) => {
                        sink.ends_badly();
                        Ok(index)
                    }
                    error => Err(error),
                };
            }
        };
        let path = file.path_bytes().into_owned();
        if kind(file.header(), &path).is_none() {
            continue;
        }
        let size = file.size();
        let mut file = Whole::new(&mut file, size);
        if sink.wants(index) && !pump(sink, control, index, &mut file)? {
            return Ok(index + 1);
        }
        index += 1;
    }
    let mut rest = archive.into_inner();
    if rest.is_cut(filter) {
        sink.ends_badly();
        return Ok(index);
    }
    // The sum of a compressed stream is at its end, after the last file.
    let mut block = vec![0; super::BLOCK];
    loop {
        control.check()?;
        match rest.read(&mut block) {
            Ok(0) => return Ok(index),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => match read_error(error) {
                Error::Damaged(_) => {
                    sink.ends_badly();
                    return Ok(index);
                }
                error => return Err(error),
            },
        }
    }
}
