//! ZIP, and everything that is one inside.

use std::io::{BufReader, Read, Seek};

use fardo_core::{Entry, EntryKind};
use zip::ZipArchive;
use zip::extra_fields::ExtraField;
use zip::read::ZipReadOptions;
use zip::result::ZipError;

use super::{Listed, Sink, local_seconds, pump};
use crate::Control;
use crate::error::{Error, Result};
use crate::parts::PartsReader;

pub(crate) type Zip = ZipArchive<BufReader<PartsReader>>;

pub(crate) fn error(error: ZipError) -> Error {
    match error {
        ZipError::Io(error) => error.into(),
        ZipError::InvalidPassword => Error::WrongPassword,
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Error::PasswordNeeded,
        ZipError::UnsupportedArchive(what) => Error::Unsupported(what.to_string()),
        ZipError::CompressionMethodNotSupported(method) => {
            Error::Unsupported(format!("compression method {method}"))
        }
        error => Error::Damaged(error.to_string()),
    }
}

pub(crate) fn open(input: PartsReader) -> Result<Zip> {
    ZipArchive::new(BufReader::with_capacity(1 << 16, input)).map_err(error)
}

/// The most entries whose exact date is read. It takes going to the place of each one in the file;
/// the others show the date of the index, that has no zone.
const EXACT_DATES: usize = 50_000;

pub(super) fn list(input: PartsReader) -> Result<Listed> {
    let mut archive = ZipArchive::new(BufReader::new(input)).map_err(error)?;
    let mut entries = entries(&archive)?;
    if entries.len() <= EXACT_DATES {
        for (index, entry) in entries.iter_mut().enumerate() {
            if let Some(exact) = exact_date(&mut archive, index) {
                entry.modified = Some(exact);
            }
        }
    }
    Ok(entries.into())
}

/// The date in seconds since 1970, that the programs of Unix write apart.
fn exact_date<R: Read + Seek>(archive: &mut ZipArchive<R>, index: usize) -> Option<i64> {
    let file = archive.by_index_raw(index).ok()?;
    file.extra_data_fields().find_map(|field| match field {
        ExtraField::ExtendedTimestamp(times) => times.mod_time().map(i64::from),
        _ => None,
    })
}

/// The type of a file in the permissions of Unix.
const FILE_TYPE: u32 = 0o170_000;
const FOLDER: u32 = 0o040_000;
const LINK: u32 = 0o120_000;

fn entries<R: Read + Seek>(archive: &ZipArchive<R>) -> Result<Vec<Entry>> {
    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let file = archive.by_index_data(index).map_err(error)?;
        let path = match file.name() {
            Ok(name) => name.into_owned(),
            Err(_) => String::from_utf8_lossy(file.name_raw()).into_owned(),
        };
        // The format says `/`, and some programs of Windows write their own bar.
        let path = path.replace('\\', "/");
        let mode = file.unix_mode();
        let kind = match mode.map(|mode| mode & FILE_TYPE) {
            _ if path.ends_with('/') => EntryKind::Folder,
            Some(FOLDER) => EntryKind::Folder,
            // Its bytes say where it points.
            Some(LINK) => EntryKind::Link(String::new()),
            _ => EntryKind::File,
        };
        let is_file = kind != EntryKind::Folder;
        entries.push(Entry {
            size: is_file.then_some(file.size()),
            packed: is_file.then_some(file.compressed_size()),
            modified: modified(&file),
            mode: mode.map(|mode| mode & 0o777).filter(|mode| *mode != 0),
            crc: is_file.then_some(file.crc32()),
            encrypted: file.encrypted(),
            ..Entry::new(path, kind)
        });
    }
    Ok(entries)
}

/// The date of MS-DOS that every entry has.
fn modified(file: &zip::read::ZipFileEntry<'_>) -> Option<i64> {
    let date = file.last_modified()?;
    local_seconds(
        (
            i32::from(date.year()),
            u32::from(date.month()),
            u32::from(date.day()),
        ),
        (
            u32::from(date.hour()),
            u32::from(date.minute()),
            u32::from(date.second()),
        ),
    )
}

pub(super) fn read(
    input: PartsReader,
    password: Option<&str>,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<()> {
    let mut archive = open(input)?;
    for index in (0..archive.len())
        .filter(|index| sink.wants(*index))
        .collect::<Vec<_>>()
    {
        control.check()?;
        let options = ZipReadOptions::new().password(password.map(str::as_bytes));
        match archive.by_index_with_options(index, options) {
            Ok(mut file) => {
                pump(sink, control, index, &mut file)?;
            }
            Err(failure) => {
                let failure = error(failure);
                if failure.is_fatal() {
                    return Err(failure);
                }
                if sink.open(index)?.is_some() {
                    sink.close(index, Err(failure))?;
                }
            }
        }
    }
    Ok(())
}
