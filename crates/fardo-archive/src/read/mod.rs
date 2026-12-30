//! Reading each format. Every one gives its entries, in an order that does not change, and then
//! the bytes of the ones that somebody wants.

mod cab;
mod deb;
mod iso;
mod rar;
mod rpm;
pub(crate) mod sevenz;
mod single;
pub(crate) mod tar;
pub(crate) mod zip;

use std::io::{self, Read, Write};
use std::path::PathBuf;

use fardo_core::{Entry, Format};

pub(crate) use rar::volumes as rar_volumes;

use crate::Control;
use crate::error::{Error, Result};
use crate::parts::PartsReader;

/// What an archive says of itself.
#[derive(Debug, Default)]
pub(crate) struct Listed {
    pub entries: Vec<Entry>,
    pub hides_names: bool,
    pub version: Option<&'static str>,
    pub truncated: bool,
}

impl From<Vec<Entry>> for Listed {
    fn from(entries: Vec<Entry>) -> Self {
        Self {
            entries,
            ..Self::default()
        }
    }
}

/// Where the bytes of the entries go.
pub(crate) trait Sink: Send {
    /// Whether the bytes of an entry are of any use.
    fn wants(&self, index: usize) -> bool;

    /// The place of the bytes of an entry, or `None` when it is not extracted after all. It only
    /// fails when nothing else can be done.
    fn open(&mut self, index: usize) -> Result<Option<Box<dyn Write>>>;

    /// Every byte is there, or the reason why not. It only fails when nothing else can be done.
    fn close(&mut self, index: usize, outcome: Result<()>) -> Result<()>;

    /// Whether every entry it wants was opened, so that nothing else has to be read.
    fn is_done(&self) -> bool {
        false
    }

    /// The archive is cut, or the sum of all of it is not right.
    fn ends_badly(&mut self) {}
}

/// An archive that is read from the start each time.
pub(crate) struct Source<'a> {
    pub paths: &'a [PathBuf],
    pub format: Format,
    pub password: Option<&'a str>,
}

impl Source<'_> {
    pub(crate) fn input(&self) -> Result<PartsReader> {
        PartsReader::open(self.paths)
    }

    pub(crate) fn list(&self, control: &Control) -> Result<Listed> {
        let listed = match self.format {
            Format::Zip => zip::list(self.input()?),
            Format::SevenZ => sevenz::list(self.input()?, self.password),
            Format::Tar(filter) => tar::list(self.input()?, filter, control),
            Format::Single(filter) => single::list(&self.paths[0], filter),
            Format::Rar => rar::list(self.paths, self.password, control),
            Format::Iso => iso::list(self.input()?),
            Format::Cab => cab::list(self.input()?),
            Format::Deb => deb::list(self.input()?, control),
            Format::Rpm => rpm::list(self.input()?, control),
        };
        listed.map_err(|error| control.blame(error))
    }

    /// Reads the entries the sink wants. An entry that is damaged does not stop the others, when
    /// its format lets them be read.
    pub(crate) fn read(&self, sink: &mut dyn Sink, control: &Control) -> Result<()> {
        let read = match self.format {
            Format::Zip => zip::read(self.input()?, self.password, sink, control),
            Format::SevenZ => sevenz::read(self.input()?, self.password, sink, control),
            Format::Tar(filter) => tar::read(self.input()?, filter, sink, control),
            Format::Single(filter) => single::read(self.input()?, filter, sink, control),
            Format::Rar => rar::read(self.paths, self.password, sink, control),
            Format::Iso => iso::read(self.input()?, sink, control),
            Format::Cab => cab::read(self.input()?, sink, control),
            Format::Deb => deb::read(self.input()?, sink, control),
            Format::Rpm => rpm::read(self.input()?, sink, control),
        };
        read.map_err(|error| control.blame(error))
    }
}

/// The size of the blocks that go from the archive to the disk.
const BLOCK: usize = 128 * 1024;

/// Takes the bytes of an entry to the sink. `false` when they could not be read, so that what
/// comes after them in the same stream is not trusted.
fn pump(
    sink: &mut dyn Sink,
    control: &Control,
    index: usize,
    input: &mut (impl Read + ?Sized),
) -> Result<bool> {
    control.at_entry(index);
    let Some(mut output) = sink.open(index)? else {
        return Ok(true);
    };
    let outcome = copy(input, &mut *output).map_err(|error| control.blame(error));
    drop(output);
    let whole = outcome.is_ok();
    match outcome {
        Err(error) if error.is_fatal() => {
            sink.close(index, Err(Error::Cancelled))?;
            Err(error)
        }
        outcome => {
            sink.close(index, outcome)?;
            Ok(whole)
        }
    }
}

/// The bytes of an entry whose format has no sum: it fails when there are fewer than it says.
struct Whole<R> {
    inner: R,
    left: u64,
}

impl<R> Whole<R> {
    fn new(inner: R, size: u64) -> Self {
        Self { inner, left: size }
    }
}

impl<R: Read> Read for Whole<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.left = self.left.saturating_sub(read as u64);
        if read == 0 && self.left > 0 && !buf.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(read)
    }
}

/// Copies until the end. What fails when reading is the fault of the archive.
fn copy(input: &mut (impl Read + ?Sized), output: &mut dyn Write) -> Result<()> {
    let mut block = vec![0; BLOCK];
    loop {
        let read = match input.read(&mut block) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(read_error(error)),
        };
        output.write_all(&block[..read])?;
    }
    Ok(output.flush()?)
}

/// What an error of a decoder means. Except the ones that are known, the archive is damaged.
fn read_error(error: io::Error) -> Error {
    match error.into() {
        Error::Io(error) => match error.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound => Error::Io(error),
            _ => Error::Damaged(error.to_string()),
        },
        error => error,
    }
}

/// A date of a clock on a wall, without a zone, as seconds since 1970. The formats of MS-DOS write
/// the hour of the computer that made them, so it is read as the hour of this one.
fn local_seconds(date: (i32, u32, u32), time: (u32, u32, u32)) -> Option<i64> {
    use chrono::TimeZone;
    chrono::Local
        .with_ymd_and_hms(date.0, date.1, date.2, time.0, time.1, time.2)
        .earliest()
        .map(|date| date.timestamp())
}
