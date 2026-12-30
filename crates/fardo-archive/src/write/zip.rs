//! ZIP. Each file is compressed alone, so the small ones are compressed at the same time.

use std::collections::VecDeque;
use std::io::{Seek, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;

use chrono::{Datelike, Local, TimeZone, Timelike};
use fardo_core::Level;
use zip::write::{FullFileOptions, PreparedZipFile, SimpleFileOptions, ZipFileBuilder};
use zip::{AesMode, CompressionMethod, DateTime, ZIP64_BYTES_THR, ZipWriter};

use crate::create::{DiskReader, copy};
use crate::error::Result;
use crate::read::zip::error;
use crate::source::{DiskItem, DiskKind};
use crate::{Control, codec};

/// The biggest file that is compressed in memory.
const SMALL: u64 = 16 << 20;
/// How much of the files can wait in memory for its turn.
const WAITING: u64 = 256 << 20;

fn options<'k>(
    item: &DiskItem,
    level: Level,
    password: Option<&'k str>,
) -> Result<FullFileOptions<'k, 'static>> {
    let mut options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(i64::from(codec::deflate_level(level))))
        .large_file(item.size >= ZIP64_BYTES_THR);
    if let Some(date) = item.modified.and_then(date) {
        options = options.last_modified_time(date);
    }
    if let Some(mode) = item.mode {
        options = options.unix_permissions(mode);
    }
    if let Some(password) = password {
        options = options.with_aes_encryption(AesMode::Aes256, password);
    }
    match item
        .modified
        .and_then(|modified| u32::try_from(modified).ok())
    {
        Some(modified) => options
            .with_extended_timestamp(Some(modified), None, None)
            .map_err(error),
        None => Ok(options.into_full_options()),
    }
}

/// The date as the clock of this computer shows it, like MS-DOS did.
fn date(modified: i64) -> Option<DateTime> {
    let date = Local.timestamp_opt(modified, 0).single()?;
    DateTime::from_date_and_time(
        u16::try_from(date.year()).ok()?,
        u8::try_from(date.month()).ok()?,
        u8::try_from(date.day()).ok()?,
        u8::try_from(date.hour()).ok()?,
        u8::try_from(date.minute()).ok()?,
        u8::try_from(date.second()).ok()?.min(59),
    )
    .ok()
}

/// A file to compress in another thread, and where it is sent when it is done.
struct Job<'a>(&'a DiskItem, Sender<Result<PreparedZipFile>>);

fn prepare(item: &DiskItem, level: Level, control: &Control) -> Result<PreparedZipFile> {
    let mut builder =
        ZipFileBuilder::new(&item.path, options(item, level, None)?).map_err(error)?;
    copy(DiskReader::new(item, false, control), &mut builder)?;
    builder.finish().map_err(error)
}

/// Adds files at the end of a ZIP.
pub(crate) fn add<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    items: &[DiskItem],
    level: Level,
    password: Option<&str>,
    control: &Control,
) -> Result<()> {
    // The library only encrypts what it writes itself.
    let is_small =
        |item: &DiskItem| password.is_none() && item.kind == DiskKind::File && item.size <= SMALL;
    let small = items.iter().filter(|item| is_small(item)).count();
    let threads = (codec::threads() as usize).min(small);
    thread::scope(|scope| {
        let (jobs, queue) = channel::<Job>();
        let queue = std::sync::Arc::new(Mutex::new(queue));
        for _ in 0..threads {
            let queue = queue.clone();
            scope.spawn(move || {
                loop {
                    let job = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(Job(item, done)) = job else {
                        break;
                    };
                    // Nobody listens when the archive failed.
                    let _ = done.send(prepare(item, level, control));
                }
            });
        }
        let mut waiting: VecDeque<(u64, Receiver<Result<PreparedZipFile>>)> = VecDeque::new();
        let mut waiting_size = 0;
        let mut most = WAITING;
        for item in items {
            control.check()?;
            let in_threads = is_small(item);
            // Whatever is written here goes after everything that waits.
            most = if in_threads { WAITING } else { 0 };
            while waiting_size > most || (most == 0 && !waiting.is_empty()) {
                waiting_size -= write_next(writer, &mut waiting)?;
            }
            if in_threads {
                let (done, result) = channel();
                // It can only fail when every thread is gone.
                let _ = jobs.send(Job(item, done));
                // An empty file weighs something too: a million of them would wait.
                let size = item.size + 4096;
                waiting.push_back((size, result));
                waiting_size += size;
            } else {
                write(writer, item, level, password, control)?;
            }
        }
        let _ = most;
        drop(jobs);
        while !waiting.is_empty() {
            write_next(writer, &mut waiting)?;
        }
        Ok(())
    })
}

fn write_next<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    waiting: &mut VecDeque<(u64, Receiver<Result<PreparedZipFile>>)>,
) -> Result<u64> {
    let Some((size, result)) = waiting.pop_front() else {
        return Ok(0);
    };
    let file = result
        .recv()
        .map_err(|_| std::io::Error::other("a thread that compresses is gone"))??;
    writer.add_prepared_file(file).map_err(error)?;
    Ok(size)
}

fn write<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    item: &DiskItem,
    level: Level,
    password: Option<&str>,
    control: &Control,
) -> Result<()> {
    let options = options(item, level, password)?;
    match &item.kind {
        DiskKind::Folder => writer
            .add_directory(item.path.as_str(), options)
            .map_err(error),
        DiskKind::Link(target) => writer
            .add_symlink(&item.path, target, options)
            .map_err(error),
        DiskKind::File => {
            writer.start_file(&item.path, options).map_err(error)?;
            copy(DiskReader::new(item, false, control), writer)
        }
    }
}
