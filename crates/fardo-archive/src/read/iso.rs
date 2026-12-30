//! The images of a CD or a DVD: ISO 9660, with the long names of Joliet or Rock Ridge.

use std::collections::HashSet;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

use fardo_core::{Entry, EntryKind};
use hadris_iso::directory::DirectoryRef;
use hadris_iso::file::EntryType;
use hadris_iso::read::{DirEntry, IsoImage};

use super::{Listed, Sink, Whole, pump};
use crate::Control;
use crate::error::{Error, Result};
use crate::parts::PartsReader;

const SECTOR: u64 = 2048;

/// The most entries an image can have. A folder that says it is inside of itself would never end.
const MAX_ENTRIES: usize = 2_000_000;

/// A file of the image, and where its bytes are.
struct Item {
    entry: Entry,
    extents: Vec<(u64, u64)>,
}

fn failure(error: impl std::fmt::Display) -> Error {
    Error::Damaged(error.to_string())
}

fn items(input: PartsReader) -> Result<Vec<Item>> {
    let image = IsoImage::open(BufReader::new(input)).map_err(failure)?;
    let root = image
        .root_dirs()
        .try_best_choice()
        .ok_or_else(|| failure("no root folder"))?;
    let joliet = matches!(root.entry_type(), EntryType::Joliet { .. });
    let mut items: Vec<Item> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut pending: Vec<(DirectoryRef, String)> = vec![(root.dir_ref(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        if !seen.insert(folder.extent.0) {
            continue;
        }
        for file in image.open_dir(folder).read_entries().map_err(failure)? {
            if file.is_special() || file.rrip.as_ref().is_some_and(|rrip| rrip.is_relocated) {
                continue;
            }
            if items.len() >= MAX_ENTRIES {
                return Err(failure("the image has too many files"));
            }
            let path = format!("{prefix}{}", name(&file, joliet));
            let relocated = file
                .rrip
                .as_ref()
                .is_some_and(|rrip| rrip.child_link.is_some());
            if file.is_directory() || relocated {
                let below = file.as_dir_ref(&image).map_err(failure)?;
                pending.push((below, format!("{path}/")));
            }
            items.push(item(&file, path, relocated));
        }
    }
    Ok(items)
}

fn item(file: &DirEntry, path: String, relocated: bool) -> Item {
    let rrip = file.rrip.as_ref();
    let kind = match rrip.and_then(|rrip| rrip.symlink_target.clone()) {
        Some(target) => EntryKind::Link(target),
        None if file.is_directory() || relocated => EntryKind::Folder,
        None => EntryKind::File,
    };
    let is_file = kind == EntryKind::File;
    let mode = rrip
        .and_then(|rrip| rrip.posix_attributes.as_ref())
        .map(|attributes| attributes.file_mode.read() & 0o777);
    Item {
        entry: Entry {
            size: is_file.then(|| file.total_size()),
            packed: is_file.then(|| file.total_size()),
            modified: recorded(file.header().to_bytes()),
            mode,
            ..Entry::new(path, kind)
        },
        extents: file
            .extents()
            .map(|extent| (extent.sector.0 as u64 * SECTOR, u64::from(extent.length)))
            .collect(),
    }
}

/// The name people gave to the file: the one of Rock Ridge, the one of Joliet, or the short one
/// without its version.
fn name(file: &DirEntry, joliet: bool) -> String {
    if let Some(name) = file
        .rrip
        .as_ref()
        .and_then(|rrip| rrip.alternate_name.as_ref())
    {
        return name.clone();
    }
    let raw = file.name();
    let name = if joliet {
        let units: Vec<u16> = raw
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };
    let name = match name.rsplit_once(';') {
        Some((name, version)) if version.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => &name,
    };
    // `README.` is a name without extension.
    match name.strip_suffix('.') {
        Some(short) if !joliet && !short.is_empty() => short.to_string(),
        _ => name.to_string(),
    }
}

/// The date of a folder record: seven bytes from the 18th, the last one the zone in quarters of
/// an hour.
fn recorded(header: &[u8]) -> Option<i64> {
    let date: [u8; 7] = header.get(18..25)?.try_into().ok()?;
    let [year, month, day, hour, minute, second, zone] = date;
    let zone = i64::from(zone as i8) * 15 * 60;
    chrono::NaiveDate::from_ymd_opt(1900 + i32::from(year), month.into(), day.into())?
        .and_hms_opt(hour.into(), minute.into(), second.into())
        .map(|date| date.and_utc().timestamp() - zone)
}

pub(super) fn list(input: PartsReader) -> Result<Listed> {
    let entries: Vec<Entry> = items(input)?.into_iter().map(|item| item.entry).collect();
    Ok(entries.into())
}

pub(super) fn read(input: PartsReader, sink: &mut dyn Sink, control: &Control) -> Result<()> {
    let mut bytes = input.again()?;
    for (index, item) in items(input)?.into_iter().enumerate() {
        if sink.wants(index) {
            control.check()?;
            let size = item.entry.size.unwrap_or_default();
            let reader = Extents {
                input: &mut bytes,
                extents: item.extents.into_iter(),
                left: 0,
            };
            pump(sink, control, index, &mut Whole::new(reader, size))?;
        }
    }
    Ok(())
}

/// The bytes of a file, that can be in several places of the image.
struct Extents<'a> {
    input: &'a mut PartsReader,
    extents: std::vec::IntoIter<(u64, u64)>,
    left: u64,
}

impl Read for Extents<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.left == 0 {
            let Some((offset, size)) = self.extents.next() else {
                return Ok(0);
            };
            self.input.seek(SeekFrom::Start(offset))?;
            self.left = size;
        }
        let wanted = buf
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let read = self.input.read(&mut buf[..wanted])?;
        if read == 0 && wanted > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= read as u64;
        Ok(read)
    }
}
