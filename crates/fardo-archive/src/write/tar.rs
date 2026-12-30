//! TAR, whatever is around it.

use std::io::Write;

use tar::{Builder, EntryType, Header};

use crate::Control;
use crate::create::DiskReader;
use crate::error::Result;
use crate::source::{DiskItem, DiskKind};

/// Adds files at the end of a TAR. It does not say who their owner is: that name means nothing in
/// another computer.
pub(crate) fn add<W: Write>(
    builder: &mut Builder<W>,
    items: &[DiskItem],
    control: &Control,
) -> Result<()> {
    for item in items {
        control.check()?;
        let is_file = item.kind == DiskKind::File;
        let mut header = Header::new_gnu();
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(item.modified.map_or(0, |time| time.max(0) as u64));
        header.set_mode(item.mode.unwrap_or(if is_file { 0o644 } else { 0o755 }));
        header.set_size(item.size);
        match &item.kind {
            DiskKind::File => {
                header.set_entry_type(EntryType::Regular);
                let input = DiskReader::new(item, true, control);
                let input = std::io::BufReader::with_capacity(128 * 1024, input);
                builder.append_data(&mut header, &item.path, input)?;
            }
            DiskKind::Folder => {
                header.set_entry_type(EntryType::Directory);
                let path = format!("{}/", item.path);
                builder.append_data(&mut header, path, std::io::empty())?;
            }
            DiskKind::Link(target) => {
                header.set_entry_type(EntryType::Symlink);
                builder.append_link(&mut header, &item.path, target)?;
            }
        }
    }
    Ok(())
}
