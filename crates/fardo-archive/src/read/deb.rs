//! The packages of Debian: an `ar` with two TAR inside. The files it installs are shown as they
//! are, and the ones about the package in `DEBIAN`, as `dpkg-deb -R` does.

use std::io::{Read, Seek, SeekFrom, Take};

use fardo_core::Filter;

use super::{Listed, Sink, tar};
use crate::error::{Error, Result};
use crate::parts::PartsReader;
use crate::{Control, codec, detect};

/// Where the files about the package go.
const CONTROL: &str = "DEBIAN/";

const MAGIC: &[u8] = b"!<arch>\n";
const HEADER: usize = 60;

/// One of the TAR of the package.
struct Section {
    prefix: &'static str,
    offset: u64,
    size: u64,
    filter: Option<Filter>,
}

impl Section {
    fn open<'a>(&self, input: &'a mut PartsReader) -> Result<Box<dyn Read + 'a>> {
        input.seek(SeekFrom::Start(self.offset))?;
        let bytes: Take<&mut PartsReader> = input.take(self.size);
        Ok(codec::decoder(self.filter, bytes)?)
    }
}

/// The TAR of a package, the one about it first.
fn sections(input: &mut PartsReader) -> Result<Vec<Section>> {
    let len = input.len();
    let mut at = MAGIC.len() as u64;
    let mut sections = Vec::new();
    while at + HEADER as u64 <= len {
        input.seek(SeekFrom::Start(at))?;
        let mut header = [0; HEADER];
        input.read_exact(&mut header)?;
        let text = |range: std::ops::Range<usize>| {
            String::from_utf8_lossy(&header[range]).trim().to_string()
        };
        let size: u64 = text(48..58)
            .parse()
            .map_err(|_| Error::Damaged("a size of the package is not a number".to_string()))?;
        let name = text(0..16);
        let name = name.trim_end_matches('/');
        let offset = at + HEADER as u64;
        let prefix = if name.starts_with("control.tar") {
            Some(CONTROL)
        } else if name.starts_with("data.tar") {
            Some("")
        } else {
            None
        };
        if let Some(prefix) = prefix {
            let mut start = [0; 16];
            let read = detect::read_up_to(input, &mut start)?;
            sections.push(Section {
                prefix,
                offset,
                size,
                filter: detect::filter_of(&start[..read]),
            });
        }
        at = offset.saturating_add(size).saturating_add(size % 2);
    }
    if sections.is_empty() {
        return Err(Error::Damaged("the package has nothing inside".to_string()));
    }
    Ok(sections)
}

pub(super) fn list(mut input: PartsReader, _control: &Control) -> Result<Listed> {
    let mut listed = Listed::default();
    for section in sections(&mut input)? {
        let part = tar::list_stream(section.open(&mut input)?, section.filter, section.prefix)?;
        listed.entries.extend(part.entries);
        listed.truncated |= part.truncated;
    }
    // `./` is the root of the package, not a folder of it.
    Ok(listed)
}

pub(super) fn read(mut input: PartsReader, sink: &mut dyn Sink, control: &Control) -> Result<()> {
    let mut first = 0;
    for section in sections(&mut input)? {
        first = tar::read_stream(
            section.open(&mut input)?,
            section.filter,
            first,
            sink,
            control,
        )?;
    }
    Ok(())
}
