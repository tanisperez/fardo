//! Which format a file has, by its bytes. The name only decides what the bytes cannot say.

use std::io::{self, Read, Seek, SeekFrom};

use fardo_core::{Filter, Format};

use crate::codec;
use crate::error::Result;

/// The size of a header of a TAR.
const TAR_BLOCK: usize = 512;

/// Where the descriptor of an ISO is.
const ISO_DESCRIPTOR: u64 = 16 * 2048 + 1;

/// The format of an archive, or `None` when it is not one.
pub(crate) fn detect<R: Read + Seek>(input: &mut R, name: &str) -> Result<Option<Format>> {
    let mut start = [0; TAR_BLOCK];
    let read = read_up_to(input, &mut start)?;
    let start = &start[..read];
    if let Some(format) = by_magic(start) {
        return Ok(Some(format));
    }
    if let Some(filter) = filter_of(start) {
        input.seek(SeekFrom::Start(0))?;
        return Ok(Some(if has_tar(filter, input) {
            Format::Tar(Some(filter))
        } else {
            Format::Single(filter)
        }));
    }
    if is_tar_header(start) {
        return Ok(Some(Format::Tar(None)));
    }
    let mut descriptor = [0; 5];
    input.seek(SeekFrom::Start(ISO_DESCRIPTOR))?;
    if read_up_to(input, &mut descriptor)? == 5 && &descriptor == b"CD001" {
        return Ok(Some(Format::Iso));
    }
    // A program that extracts itself has its archive after the code. Only the name of a ZIP or a
    // RAR lets others through: looking for them in any file would open things that are not archives.
    let said = Format::of_name(name).map(|(format, _)| format);
    Ok(match said {
        Some(Format::Zip | Format::Rar) if start.starts_with(b"MZ") => said,
        _ if start.starts_with(b"MZ") => self_extracting(input)?,
        _ => None,
    })
}

/// The format of the formats with their name in the first bytes.
fn by_magic(start: &[u8]) -> Option<Format> {
    const MAGIC: [(&[u8], Format); 8] = [
        (b"PK\x03\x04", Format::Zip),
        (b"PK\x05\x06", Format::Zip),
        (b"PK\x07\x08", Format::Zip),
        (b"7z\xbc\xaf\x27\x1c", Format::SevenZ),
        (b"Rar!\x1a\x07", Format::Rar),
        (b"MSCF\0\0\0\0", Format::Cab),
        (b"!<arch>\ndebian-binary", Format::Deb),
        (b"\xed\xab\xee\xdb", Format::Rpm),
    ];
    MAGIC
        .into_iter()
        .find(|(magic, _)| start.starts_with(magic))
        .map(|(_, format)| format)
}

/// The filter of a compressed stream.
pub(crate) fn filter_of(start: &[u8]) -> Option<Filter> {
    if start.starts_with(b"\x1f\x8b") {
        Some(Filter::Gzip)
    } else if start.starts_with(b"\xfd7zXZ\0") {
        Some(Filter::Xz)
    } else if start.starts_with(b"\x28\xb5\x2f\xfd") {
        Some(Filter::Zstd)
    } else if start.starts_with(b"BZh") && start.get(4..10) == Some(b"1AY&SY") {
        Some(Filter::Bzip2)
    } else {
        None
    }
}

/// Whether there is a TAR inside of a compressed stream.
fn has_tar<R: Read>(filter: Filter, input: R) -> bool {
    let mut start = [0; TAR_BLOCK];
    codec::decoder(Some(filter), input)
        .and_then(|mut decoder| read_up_to(&mut decoder, &mut start))
        .is_ok_and(|read| is_tar_header(&start[..read]))
}

/// Whether a block is the header of a TAR: its checksum is right. An empty TAR is all zeros, and it
/// is not told from any other file of zeros.
fn is_tar_header(block: &[u8]) -> bool {
    let Some(block) = block.get(..TAR_BLOCK) else {
        return false;
    };
    let said = block[148..156]
        .iter()
        .skip_while(|byte| **byte == b' ')
        .take_while(|byte| (b'0'..=b'7').contains(byte))
        .fold(0u32, |sum, digit| (sum << 3) | u32::from(digit - b'0'));
    let sum: u32 = block
        .iter()
        .enumerate()
        .map(|(at, byte)| match at {
            148..156 => u32::from(b' '),
            _ => u32::from(*byte),
        })
        .sum();
    said == sum
}

/// The archive of a program that extracts itself.
fn self_extracting<R: Read + Seek>(input: &mut R) -> Result<Option<Format>> {
    // The end of a ZIP, with the comment it can have.
    let len = input.seek(SeekFrom::End(0))?;
    let tail = len.min(22 + 65_535);
    input.seek(SeekFrom::Start(len - tail))?;
    let mut end = Vec::new();
    input.take(tail).read_to_end(&mut end)?;
    if end.windows(4).any(|window| window == b"PK\x05\x06") {
        return Ok(Some(Format::Zip));
    }
    input.seek(SeekFrom::Start(0))?;
    let mut start = Vec::new();
    input.take(1 << 20).read_to_end(&mut start)?;
    let is_rar = start.windows(6).any(|window| window == b"Rar!\x1a\x07");
    Ok(is_rar.then_some(Format::Rar))
}

/// Reads until the buffer is full or there is nothing else.
pub(crate) fn read_up_to<R: Read + ?Sized>(input: &mut R, buf: &mut [u8]) -> io::Result<usize> {
    let mut read = 0;
    while read < buf.len() {
        match input.read(&mut buf[read..]) {
            Ok(0) => break,
            Ok(count) => read += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(read)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Cursor;

    use pretty_assertions::assert_eq;

    use super::*;

    fn detected(bytes: &[u8], name: &str) -> Option<Format> {
        detect(&mut Cursor::new(bytes), name).unwrap()
    }

    #[test]
    fn the_bytes_win_over_the_name() {
        assert_eq!(detected(b"PK\x03\x04rest", "a.rar"), Some(Format::Zip));
        assert_eq!(detected(b"Rar!\x1a\x07\x01\0", "a.zip"), Some(Format::Rar));
        assert_eq!(detected(b"plain text", "a.zip"), None);
        assert_eq!(detected(b"", "a.zip"), None);
        assert_eq!(detected(&[0; 40_000], "a.tar"), None);
    }

    #[test]
    fn a_tar_is_found_inside_of_its_compression() {
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(0o644);
        builder
            .append_data(&mut header, "a.txt", &b"hi"[..])
            .unwrap();
        let tar = builder.into_inner().unwrap();
        assert_eq!(detected(&tar, "a"), Some(Format::Tar(None)));
        for filter in Filter::ALL {
            let pack = |bytes: &[u8]| {
                let control = crate::Control::new();
                let level = fardo_core::Level::Fastest;
                let mut encoder =
                    codec::Encoder::new(Some(filter), level, &control, Vec::new()).unwrap();
                io::Write::write_all(&mut encoder, bytes).unwrap();
                encoder.finish().unwrap()
            };
            assert_eq!(
                detected(&pack(&tar), "a.gz"),
                Some(Format::Tar(Some(filter)))
            );
            assert_eq!(
                detected(&pack(b"only text"), "a.tar.gz"),
                Some(Format::Single(filter))
            );
        }
    }
}
