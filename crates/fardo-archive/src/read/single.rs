//! One compressed file, without a TAR: `backup.sql.gz`.

use std::path::Path;

use fardo_core::{Entry, EntryKind, Filter, Format};

use super::{Listed, Sink, pump};
use crate::control::Counted;
use crate::error::Result;
use crate::parts::PartsReader;
use crate::{Control, codec};

pub(super) fn list(path: &Path, _filter: Filter) -> Result<Listed> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let stem = Format::stem(&name);
    let entry = Entry {
        modified: crate::disk::modified(&path.metadata()?),
        ..Entry::new(stem, EntryKind::File)
    };
    Ok(vec![entry].into())
}

pub(super) fn read(
    input: PartsReader,
    filter: Filter,
    sink: &mut dyn Sink,
    control: &Control,
) -> Result<()> {
    if sink.wants(0) {
        let mut input = codec::decoder(Some(filter), Counted::archive(input, control))?;
        pump(sink, control, 0, &mut input)?;
    }
    Ok(())
}
