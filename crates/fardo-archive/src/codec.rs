//! The compression of a whole stream: what goes around a TAR, or alone.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};

use fardo_core::{Filter, Level};
use lzma_rust2::{XzOptions, XzReader, XzWriterMt};

/// The memory the encoders can take together, about. With a big dictionary there are fewer threads.
const ENCODER_MEMORY: u64 = 3 << 30;

/// How many threads an LZMA encoder gets with a dictionary: each one takes about twelve times it.
pub(crate) fn lzma_threads(dictionary: u32) -> u32 {
    let room = ENCODER_MEMORY / (u64::from(dictionary).max(1 << 20) * 12);
    let room = u32::try_from(room).unwrap_or(u32::MAX).max(1);
    threads().min(room)
}

/// How many threads somebody chose, or zero.
static CHOSEN: AtomicU32 = AtomicU32::new(0);

/// Sets how many threads every task uses. `None` is all of them but one, so that the computer
/// still answers.
pub fn set_threads(count: Option<u32>) {
    CHOSEN.store(count.unwrap_or(0), Ordering::Relaxed);
}

/// How many threads the computer runs at once.
pub fn available_threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |count| count.get() as u32)
}

/// How many threads a task uses.
pub(crate) fn threads() -> u32 {
    match CHOSEN.load(Ordering::Relaxed) {
        0 => available_threads().saturating_sub(1).max(1),
        chosen => chosen.min(available_threads()),
    }
}

/// The preset of LZMA2 for a level, for XZ and 7Z.
pub(crate) fn lzma_preset(level: Level) -> u32 {
    match level {
        Level::Fastest => 1,
        Level::Fast => 3,
        Level::Normal => 6,
        Level::High => 7,
        Level::Maximum => 9,
    }
}

/// The level of deflate, for ZIP and GZ.
pub(crate) fn deflate_level(level: Level) -> u32 {
    match level {
        Level::Fastest => 1,
        Level::Fast => 3,
        Level::Normal => 6,
        Level::High => 8,
        Level::Maximum => 9,
    }
}

fn zstd_level(level: Level) -> i32 {
    match level {
        Level::Fastest => 1,
        Level::Fast => 2,
        Level::Normal => 3,
        Level::High => 12,
        Level::Maximum => 19,
    }
}

/// What a compressed stream says, or the stream itself without a filter.
pub(crate) fn decoder<'a, R: Read + 'a>(
    filter: Option<Filter>,
    input: R,
) -> io::Result<Box<dyn Read + 'a>> {
    Ok(match filter {
        None => Box::new(input),
        Some(Filter::Gzip) => Box::new(flate2::read::MultiGzDecoder::new(input)),
        Some(Filter::Xz) => Box::new(XzReader::new(io::BufReader::new(input), true)),
        Some(Filter::Zstd) => {
            let mut decoder = zstd::Decoder::new(input)?;
            // What `zstd --long=31` makes.
            decoder.window_log_max(31)?;
            Box::new(decoder)
        }
        Some(Filter::Bzip2) => Box::new(bzip2::read::MultiBzDecoder::new(input)),
    })
}

/// Compresses a whole stream.
pub(crate) enum Encoder<W: Write> {
    Plain(W),
    Gzip(flate2::write::GzEncoder<W>),
    Xz(Box<XzWriterMt<W>>, crate::Control),
    Zstd(zstd::Encoder<'static, W>),
    Bzip2(bzip2::write::BzEncoder<W>),
}

impl<W: Write> Encoder<W> {
    pub(crate) fn new(
        filter: Option<Filter>,
        level: Level,
        control: &crate::Control,
        output: W,
    ) -> io::Result<Self> {
        Ok(match filter {
            None => Encoder::Plain(output),
            Some(Filter::Gzip) => Encoder::Gzip(flate2::write::GzEncoder::new(
                output,
                flate2::Compression::new(deflate_level(level)),
            )),
            Some(Filter::Xz) => {
                let mut options = XzOptions::with_preset(lzma_preset(level));
                let dictionary = options.lzma_options.dict_size;
                options.set_block_size(std::num::NonZeroU64::new(u64::from(dictionary) * 3));
                let mut writer = XzWriterMt::new(output, options, lzma_threads(dictionary))?;
                writer.set_cancellation(control.cancel_flag())?;
                writer.set_progress(control.encoded_counter())?;
                Encoder::Xz(Box::new(writer), control.clone())
            }
            Some(Filter::Zstd) => {
                let mut encoder = zstd::Encoder::new(output, zstd_level(level))?;
                encoder.include_checksum(true)?;
                encoder.multithread(threads())?;
                Encoder::Zstd(encoder)
            }
            Some(Filter::Bzip2) => Encoder::Bzip2(bzip2::write::BzEncoder::new(
                output,
                bzip2::Compression::new(deflate_level(level)),
            )),
        })
    }

    /// Writes what is left and gives the output back.
    pub(crate) fn finish(self) -> io::Result<W> {
        match self {
            Encoder::Plain(output) => Ok(output),
            Encoder::Gzip(encoder) => encoder.finish(),
            Encoder::Xz(encoder, _) => encoder.finish(),
            Encoder::Zstd(encoder) => encoder.finish(),
            Encoder::Bzip2(encoder) => encoder.finish(),
        }
    }
}

impl<W: Write> Write for Encoder<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Encoder::Plain(output) => output.write(buf),
            Encoder::Gzip(encoder) => encoder.write(buf),
            Encoder::Xz(encoder, control) => {
                let written = encoder.write(buf)?;
                control.feed(written);
                Ok(written)
            }
            Encoder::Zstd(encoder) => encoder.write(buf),
            Encoder::Bzip2(encoder) => encoder.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        // A flush in the middle would end a block, and compress worse.
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn what_is_compressed_comes_back() {
        let bytes: Vec<u8> = (0..300_000u32)
            .flat_map(|n| (n / 7).to_le_bytes())
            .collect();
        for filter in Filter::ALL.into_iter().map(Some).chain([None]) {
            for level in Level::ALL {
                let control = crate::Control::new();
                let mut encoder = Encoder::new(filter, level, &control, Vec::new()).unwrap();
                encoder.write_all(&bytes).unwrap();
                let packed = encoder.finish().unwrap();
                assert_eq!(packed.len() < bytes.len(), filter.is_some());
                let mut back = Vec::new();
                decoder(filter, &packed[..])
                    .unwrap()
                    .read_to_end(&mut back)
                    .unwrap();
                assert!(back == bytes, "{filter:?} {level:?}");
            }
        }
    }

    #[test]
    fn a_big_dictionary_gets_fewer_threads() {
        assert!(lzma_threads(64 << 20) <= 4);
        assert!(lzma_threads(u32::MAX) == 1);
        assert_eq!(lzma_threads(1 << 20), threads().min(256));
    }
}
