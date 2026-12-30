//! 7-Zip. The files are compressed together in blocks, the ones that look alike side by side.

use std::io::{Cursor, Read, Seek, Write};

use fardo_core::{Level, path};
use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, NtTime, Password, SourceReader};

use crate::create::DiskReader;
use crate::error::Result;
use crate::read::sevenz::error;
use crate::source::{DiskItem, DiskKind};
use crate::{Control, codec};

/// How much goes together in a block. Taking one file out reads what is before it in its block,
/// so they are not bigger.
const BLOCK: u64 = 256 << 20;

/// Bytes that go to the encoder.
pub(crate) struct Fed<R>(pub(crate) R, pub(crate) Control);

impl<R: Read> Read for Fed<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.0.read(buf)?;
        self.1.feed(read);
        Ok(read)
    }
}

/// A writer with the compression of Fardo.
pub(crate) fn writer<W: Write + Seek>(
    output: W,
    level: Level,
    password: Option<&str>,
    control: &Control,
) -> Result<ArchiveWriter<W>> {
    let mut writer = ArchiveWriter::new(output).map_err(error)?;
    let preset = codec::lzma_preset(level);
    let dictionary = lzma_rust2::Lzma2Options::with_preset(preset)
        .lzma_options
        .dict_size;
    let mut lzma = Lzma2Options::from_level_mt(
        preset,
        codec::lzma_threads(dictionary),
        u64::from(dictionary) * 3,
    );
    lzma.set_cancellation(control.cancel_flag());
    lzma.set_progress(control.encoded_counter());
    let mut methods = Vec::new();
    if let Some(password) = password {
        methods.push(AesEncoderOptions::new(Password::new(password)).into());
    }
    methods.push(lzma.into());
    writer.set_content_methods(methods);
    Ok(writer)
}

/// Seconds since 1970 in the clock of Windows.
fn ticks(modified: i64) -> Option<NtTime> {
    let seconds = u64::try_from(modified.checked_add(11_644_473_600)?).ok()?;
    seconds.checked_mul(10_000_000).map(NtTime::new)
}

fn entry(item: &DiskItem) -> ArchiveEntry {
    /// The permissions of Unix are in the high half.
    const HAS_MODE: u32 = 0x8000;
    const FOLDER: u32 = 0x10;
    const FILE: u32 = 0x20;
    let (mut entry, kind, attributes) = match &item.kind {
        DiskKind::Folder => (ArchiveEntry::new_directory(&item.path), 0o040_000, FOLDER),
        DiskKind::Link(_) => (ArchiveEntry::new_file(&item.path), 0o120_000, FILE),
        DiskKind::File => (ArchiveEntry::new_file(&item.path), 0o100_000, FILE),
    };
    let is_link = matches!(item.kind, DiskKind::Link(_));
    let mode = item.mode.or_else(|| is_link.then_some(0o777));
    entry.has_windows_attributes = true;
    entry.windows_attributes = match mode {
        Some(mode) => attributes | HAS_MODE | ((kind | (mode & 0o777)) << 16),
        None => attributes,
    };
    if let Some(modified) = item.modified.and_then(ticks) {
        entry.has_last_modified_date = true;
        entry.last_modified_date = modified;
    }
    entry
}

/// Adds files at the end of a 7Z.
pub(crate) fn add<W: Write + Seek>(
    writer: &mut ArchiveWriter<W>,
    items: &[DiskItem],
    control: &Control,
) -> Result<()> {
    // Without bytes: the folders and the empty files. They are in no block.
    let has_bytes = |item: &DiskItem| match &item.kind {
        DiskKind::Folder => false,
        DiskKind::Link(_) => true,
        DiskKind::File => item.size > 0,
    };
    let (mut full, empty): (Vec<_>, Vec<_>) = items.iter().partition(|item| has_bytes(item));
    for item in empty {
        writer
            .push_archive_entry(entry(item), None::<&[u8]>)
            .map_err(error)?;
    }
    full.sort_by_cached_key(|item| {
        let name = item.path.rsplit('/').next().unwrap_or_default();
        let (_, extension) = path::split_extension(name);
        (extension.to_lowercase(), item.path.clone())
    });
    let mut left = full.as_slice();
    while !left.is_empty() {
        control.check()?;
        let mut size = 0;
        let count = left
            .iter()
            .take_while(|item| {
                let fits = size == 0 || size + item.size <= BLOCK;
                size += item.size.max(1);
                fits
            })
            .count();
        let (block, rest) = left.split_at(count);
        left = rest;
        let entries = block.iter().map(|item| entry(item)).collect();
        let readers = block
            .iter()
            .map(|item| -> SourceReader<Box<dyn Read>> {
                SourceReader::new(match &item.kind {
                    DiskKind::Link(target) => Box::new(Cursor::new(target.clone().into_bytes())),
                    _ => Box::new(Fed(DiskReader::new(item, false, control), control.clone())),
                })
            })
            .collect();
        writer
            .push_archive_entries(entries, readers)
            .map_err(error)?;
    }
    Ok(())
}
