//! The packages of Red Hat: some headers and a compressed `cpio`. Only the files are read; nothing
//! here runs the scripts of the package.

use std::collections::HashMap;
use std::io::{self, BufReader, Read, Seek, SeekFrom};

use fardo_core::{Entry, EntryKind};

use super::{Listed, Sink, Whole, pump, read_error};
use crate::error::{Error, Result};
use crate::parts::PartsReader;
use crate::{Control, codec, detect};

const LEAD: u64 = 96;
const HEADER_MAGIC: &[u8] = b"\x8e\xad\xe8";

/// The longest path of a package.
const MAX_NAME: u64 = 64 * 1024;

fn damaged(what: &str) -> Error {
    Error::Damaged(what.to_string())
}

/// Goes over a header, and returns where it ends.
fn after_header(input: &mut PartsReader, at: u64) -> Result<u64> {
    input.seek(SeekFrom::Start(at))?;
    let mut header = [0; 16];
    input.read_exact(&mut header)?;
    if !header.starts_with(HEADER_MAGIC) {
        return Err(damaged("a header of the package is not right"));
    }
    let number = |at: usize| {
        u64::from(u32::from_be_bytes([
            header[at],
            header[at + 1],
            header[at + 2],
            header[at + 3],
        ]))
    };
    Ok(at + 16 + number(8) * 16 + number(12))
}

/// The files of the package, not compressed.
fn payload(input: &mut PartsReader) -> Result<Cpio<Box<dyn Read + '_>>> {
    let signature = after_header(input, LEAD)?;
    let start = after_header(input, signature.next_multiple_of(8))?;
    input.seek(SeekFrom::Start(start))?;
    let mut magic = [0; 16];
    let read = detect::read_up_to(input, &mut magic)?;
    let filter = detect::filter_of(&magic[..read]);
    if filter.is_none() && !magic.starts_with(b"0707") {
        return Err(Error::Unsupported(
            "the compression of the package".to_string(),
        ));
    }
    input.seek(SeekFrom::Start(start))?;
    Ok(Cpio {
        input: BufReader::new(codec::decoder(filter, input)?),
        left: 0,
    })
}

/// A file of a `cpio` of the "new" kind.
struct Item {
    path: String,
    inode: (u32, u32, u32),
    mode: u32,
    links: u32,
    modified: i64,
    size: u64,
}

struct Cpio<R> {
    input: BufReader<R>,
    /// The bytes of the last file that nobody read, with the ones that fill it.
    left: u64,
}

impl<R: Read> Cpio<R> {
    fn next(&mut self) -> io::Result<Option<Item>> {
        let left = std::mem::take(&mut self.left);
        skip(&mut self.input, left)?;
        let mut header = [0; 110];
        self.input.read_exact(&mut header)?;
        if &header[..6] != b"070701" && &header[..6] != b"070702" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a file of the package has no header",
            ));
        }
        let mut fields = [0u32; 13];
        for (field, digits) in fields.iter_mut().zip(header[6..].as_chunks::<8>().0) {
            *field = std::str::from_utf8(digits)
                .ok()
                .and_then(|digits| u32::from_str_radix(digits, 16).ok())
                .ok_or(io::ErrorKind::InvalidData)?;
        }
        let [
            inode,
            mode,
            _,
            _,
            links,
            modified,
            size,
            major,
            minor,
            _,
            _,
            name_size,
            _,
        ] = fields;
        let name_size = u64::from(name_size);
        if name_size > MAX_NAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut name = vec![0; name_size as usize];
        self.input.read_exact(&mut name)?;
        skip(&mut self.input, fill(110 + name_size))?;
        while name.last() == Some(&0) {
            name.pop();
        }
        if name == b"TRAILER!!!" {
            return Ok(None);
        }
        self.left = u64::from(size) + fill(u64::from(size));
        Ok(Some(Item {
            path: String::from_utf8_lossy(&name).into_owned(),
            inode: (major, minor, inode),
            mode,
            links,
            modified: i64::from(modified),
            size: u64::from(size),
        }))
    }

    /// The bytes of the last file.
    fn bytes(&mut self, size: u64) -> Limited<'_, R> {
        Limited {
            cpio: self,
            left: size,
        }
    }
}

/// The bytes of one file, that count what is left of it.
struct Limited<'a, R> {
    cpio: &'a mut Cpio<R>,
    left: u64,
}

impl<R: Read> Read for Limited<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        let wanted = buf
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let read = self.cpio.input.read(&mut buf[..wanted])?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= read as u64;
        self.cpio.left -= read as u64;
        Ok(read)
    }
}

/// How many bytes are left until the next multiple of four.
fn fill(size: u64) -> u64 {
    size.next_multiple_of(4) - size
}

fn skip(input: &mut impl Read, bytes: u64) -> io::Result<()> {
    if io::copy(&mut input.take(bytes), &mut io::sink())? < bytes {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

/// The kinds of a file that a package can have; the others are skipped here and in [`read`].
fn kind(item: &Item) -> Option<EntryKind> {
    match item.mode & 0o170_000 {
        0o040_000 => Some(EntryKind::Folder),
        0o100_000 => Some(EntryKind::File),
        0o120_000 => Some(EntryKind::Link(String::new())),
        _ => None,
    }
}

pub(super) fn list(mut input: PartsReader, control: &Control) -> Result<Listed> {
    let mut listed = Listed::default();
    // Of the names of one file, only the last one has its bytes. The others point to it.
    let mut names: HashMap<(u32, u32, u32), Vec<usize>> = HashMap::new();
    let mut cpio = payload(&mut input)?;
    loop {
        control.check()?;
        let item = match cpio.next() {
            Ok(Some(item)) => item,
            Ok(None) => break,
            Err(error) => {
                if listed.entries.is_empty() {
                    return Err(read_error(error));
                }
                listed.truncated = true;
                break;
            }
        };
        let Some(mut kind) = kind(&item) else {
            continue;
        };
        if let EntryKind::Link(target) = &mut kind {
            let mut bytes = Vec::new();
            let size = item.size.min(MAX_NAME);
            cpio.bytes(size)
                .read_to_end(&mut bytes)
                .map_err(read_error)?;
            *target = String::from_utf8_lossy(&bytes).into_owned();
        }
        if kind == EntryKind::File && item.links > 1 {
            let same = names.entry(item.inode).or_default();
            if item.size == 0 {
                same.push(listed.entries.len());
            } else {
                for index in same.drain(..) {
                    listed.entries[index].kind = EntryKind::HardLink(item.path.clone());
                    listed.entries[index].size = None;
                }
            }
        }
        listed.entries.push(Entry {
            size: (kind == EntryKind::File).then_some(item.size),
            modified: Some(item.modified),
            mode: Some(item.mode & 0o777),
            ..Entry::new(item.path, kind)
        });
    }
    Ok(listed)
}

pub(super) fn read(mut input: PartsReader, sink: &mut dyn Sink, control: &Control) -> Result<()> {
    let mut cpio = payload(&mut input)?;
    let mut index = 0;
    // What is after a cut was never opened: the sink knows that it is missing.
    while let Ok(Some(item)) = cpio.next() {
        control.check()?;
        if kind(&item).is_none() {
            continue;
        }
        if sink.wants(index)
            && !pump(
                sink,
                control,
                index,
                &mut Whole::new(cpio.bytes(item.size), item.size),
            )?
        {
            break;
        }
        index += 1;
    }
    Ok(())
}
