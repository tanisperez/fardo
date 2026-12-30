//! 7-Zip.

use std::io::{BufReader, Read};

use fardo_core::{Entry, EntryKind};
use sevenz_rust2::{Archive, ArchiveEntry, BlockDecoder, NtTime, Password};

use super::{Listed, Sink, pump};
use crate::error::{Error, Result};
use crate::parts::PartsReader;
use crate::{Control, codec};

pub(crate) fn error(error: sevenz_rust2::Error) -> Error {
    use sevenz_rust2::Error as SevenZ;
    match error {
        SevenZ::Io(error, _) | SevenZ::FileOpen(error, _) => super::read_error(error),
        SevenZ::PasswordRequired => Error::PasswordNeeded,
        SevenZ::MaybeBadPassword(error) => match error.into() {
            Error::Cancelled => Error::Cancelled,
            _ => Error::WrongPassword,
        },
        SevenZ::UnsupportedCompressionMethod(what) => Error::Unsupported(what),
        SevenZ::Unsupported(what) => Error::Unsupported(what.into_owned()),
        SevenZ::ExternalUnsupported | SevenZ::UnsupportedVersion { .. } => {
            Error::Unsupported("this version of 7Z".to_string())
        }
        error => Error::Damaged(error.to_string()),
    }
}

/// Reads the index. Without a password, an archive that hides its names asks for it.
pub(crate) fn open(
    input: &mut BufReader<PartsReader>,
    password: Option<&str>,
) -> Result<(Archive, Password)> {
    let password = password.map_or_else(Password::empty, Password::new);
    let archive = Archive::read(input, &password).map_err(|failure| {
        let wrong = !password.is_empty()
            && matches!(failure, sevenz_rust2::Error::ChecksumVerificationFailed);
        if wrong {
            Error::WrongPassword
        } else {
            error(failure)
        }
    })?;
    Ok((archive, password))
}

pub(crate) fn buffered(input: PartsReader) -> BufReader<PartsReader> {
    BufReader::with_capacity(1 << 16, input)
}

pub(super) fn list(input: PartsReader, password: Option<&str>) -> Result<Listed> {
    let mut input = buffered(input);
    // Read without a password first: only so it is known whether the names are hidden.
    let (archive, hides_names) = match open(&mut input, None) {
        Err(Error::PasswordNeeded) if password.is_some() => (open(&mut input, password)?.0, true),
        archive => (archive?.0, false),
    };
    // How many files each block has.
    let mut sharing = vec![0usize; archive.blocks.len()];
    for (file, block) in archive
        .files
        .iter()
        .zip(&archive.stream_map.file_block_index)
    {
        if let Some(count) = block.and_then(|block| sharing.get_mut(block)) {
            *count += usize::from(file.has_stream);
        }
    }
    let entries = archive
        .files
        .iter()
        .enumerate()
        .map(|(index, file)| Entry {
            packed: packed(&archive, &sharing, index, file),
            ..entry(&archive, index, file)
        })
        .collect();
    Ok(Listed {
        entries,
        hides_names,
        ..Listed::default()
    })
}

fn entry(archive: &Archive, index: usize, file: &ArchiveEntry) -> Entry {
    let attributes = file.windows_attributes;
    // 7-Zip keeps the permissions of Unix in the high half, with this bit to say it.
    let mode =
        (file.has_windows_attributes && attributes & 0x8000 != 0).then_some(attributes >> 16);
    let is_link = mode.is_some_and(|mode| mode & 0o170_000 == 0o120_000)
        || (file.has_windows_attributes && attributes & 0x400 != 0 && file.has_stream);
    let kind = if file.is_directory {
        EntryKind::Folder
    } else if is_link {
        EntryKind::Link(String::new())
    } else {
        EntryKind::File
    };
    Entry {
        size: (!file.is_directory).then_some(file.size),
        modified: file
            .has_last_modified_date
            .then(|| seconds(file.last_modified_date)),
        mode: mode.map(|mode| mode & 0o777),
        crc: file.has_crc.then_some(file.crc as u32),
        encrypted: file.has_stream && archive.is_file_encrypted(index),
        ..Entry::new(file.name.clone(), kind)
    }
}

/// What a file takes, when it is alone in its block. Several of them share what they take, and
/// nobody knows how much each one has.
fn packed(archive: &Archive, sharing: &[usize], index: usize, file: &ArchiveEntry) -> Option<u64> {
    if file.is_directory {
        return None;
    }
    if !file.has_stream {
        return Some(0);
    }
    let map = &archive.stream_map;
    let block = (*map.file_block_index.get(index)?)?;
    let first = *map.block_first_pack_stream_index().get(block)?;
    if *sharing.get(block)? != 1 {
        return None;
    }
    let block = archive.blocks.get(block)?;
    let sizes = archive
        .pack_sizes()
        .get(first..first + block.packed_streams().len())?;
    Some(sizes.iter().sum())
}

/// The date of Windows, in ticks since 1601, as seconds since 1970.
pub(crate) fn seconds(time: NtTime) -> i64 {
    const TICKS: u64 = 10_000_000;
    const UNIX_EPOCH: i64 = 11_644_473_600;
    (u64::from(time) / TICKS) as i64 - UNIX_EPOCH
}

pub(super) fn read(
    input: PartsReader,
    password: Option<&str>,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<()> {
    let mut input = buffered(input);
    let (archive, password) = open(&mut input, password)?;
    for block in 0..archive.blocks.len() {
        control.check()?;
        read_block(&archive, &password, block, &mut input, sink, control)?;
    }
    // The empty files are in no block.
    for (index, file) in archive.files.iter().enumerate() {
        let alone = archive.stream_map.file_block_index[index].is_none();
        if alone && !file.is_directory && sink.wants(index) {
            pump(sink, control, index, &mut std::io::empty())?;
        }
    }
    Ok(())
}

/// Reads the files of a block that somebody wants. They are one stream: what is after a file that
/// is damaged is lost too.
fn read_block(
    archive: &Archive,
    password: &Password,
    block: usize,
    input: &mut BufReader<PartsReader>,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<()> {
    let first = archive.stream_map.block_first_file_index[block];
    let decoder = BlockDecoder::new(codec::threads(), block, archive, password, input);
    let count = decoder.entry_count();
    let wanted: Vec<usize> = (first..first + count)
        .filter(|index| sink.wants(*index))
        .collect();
    let (Some(last), Some(encrypted)) = (
        wanted.last().copied(),
        wanted
            .first()
            .map(|index| archive.is_file_encrypted(*index)),
    ) else {
        return Ok(());
    };
    if encrypted && password.is_empty() {
        return Err(Error::PasswordNeeded);
    }

    let mut at = first;
    let mut stopped: Option<Error> = None;
    let outcome = decoder.for_each_entries(&mut |_, reader| {
        let index = at;
        at += 1;
        if !sink.wants(index) {
            // What nobody wants is decoded all the same, to get to the next one.
            let skipped = copy_checked(reader, control);
            return skipped.map(|()| index < last).map_err(Into::into);
        }
        match pump(sink, control, index, reader) {
            // The library reads what is left and fails when it cannot go on.
            Ok(_) => Ok(index < last),
            Err(error) => {
                stopped = Some(error);
                Ok(false)
            }
        }
    });
    if let Some(error) = stopped {
        return Err(error);
    }
    if let Err(failure) = outcome {
        let failure = control.blame(error(failure));
        if failure.is_fatal() {
            return Err(failure);
        }
        let reason = failure.to_string();
        for index in wanted.into_iter().filter(|index| *index >= at) {
            if sink.open(index)?.is_some() {
                sink.close(index, Err(Error::Damaged(reason.clone())))?;
            }
        }
    }
    Ok(())
}

/// Reads to nowhere, and stops when somebody asks.
fn copy_checked(reader: &mut dyn Read, control: &Control) -> std::io::Result<()> {
    let mut block = vec![0; super::BLOCK];
    while reader.read(&mut block)? > 0 {
        if control.is_cancelled() {
            return Err(crate::error::CancelledMark::error());
        }
    }
    Ok(())
}
