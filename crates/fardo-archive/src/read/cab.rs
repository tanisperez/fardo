//! The cabinets of Windows.

use std::io::BufReader;

use cab::Cabinet;
use fardo_core::{Entry, EntryKind};

use super::{Listed, Sink, Whole, local_seconds, pump, read_error};
use crate::Control;
use crate::error::{Error, Result};
use crate::parts::PartsReader;

fn open(input: PartsReader) -> Result<Cabinet<BufReader<PartsReader>>> {
    Cabinet::new(BufReader::new(input)).map_err(read_error)
}

pub(super) fn list(input: PartsReader) -> Result<Listed> {
    let cabinet = open(input)?;
    let entries: Vec<Entry> = cabinet
        .folder_entries()
        .flat_map(|folder| folder.file_entries())
        .map(|file| Entry {
            size: Some(u64::from(file.uncompressed_size())),
            modified: file.datetime().and_then(|date| {
                local_seconds(
                    (
                        date.year(),
                        u32::from(u8::from(date.month())),
                        u32::from(date.day()),
                    ),
                    (
                        u32::from(date.hour()),
                        u32::from(date.minute()),
                        u32::from(date.second()),
                    ),
                )
            }),
            ..Entry::new(file.name().replace('\\', "/"), EntryKind::File)
        })
        .collect();
    Ok(entries.into())
}

pub(super) fn read(input: PartsReader, sink: &mut dyn Sink, control: &Control) -> Result<()> {
    let mut cabinet = open(input)?;
    let files: Vec<(String, u64)> = cabinet
        .folder_entries()
        .flat_map(|folder| folder.file_entries())
        .map(|file| (file.name().to_string(), u64::from(file.uncompressed_size())))
        .collect();
    for (index, (name, size)) in files.iter().enumerate() {
        if !sink.wants(index) {
            continue;
        }
        control.check()?;
        match cabinet.read_file(name) {
            Ok(file) => {
                pump(sink, control, index, &mut Whole::new(file, *size))?;
            }
            Err(error) => {
                if sink.open(index)?.is_some() {
                    sink.close(index, Err(Error::Unsupported(error.to_string())))?;
                }
            }
        }
    }
    Ok(())
}
