//! How a task on another thread is followed, paused and stopped.

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::error::{CancelledMark, Error, Result};

/// What the bytes of the progress are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Measure {
    /// The bytes of the files, out of the archive.
    Files,
    /// The bytes of the archive, when nobody knows how much it has.
    Archive,
}

#[derive(Debug, Default)]
struct State {
    paused: bool,
    /// The entry of the archive that is being read, or the path that is being compressed.
    entry: Option<usize>,
    path: Option<String>,
    finished: Vec<usize>,
}

#[derive(Debug, Default)]
struct Shared {
    done: AtomicU64,
    total: AtomicU64,
    cancelled: Arc<AtomicBool>,
    /// What an encoder with threads took, and what it has compressed. It reads far ahead, and
    /// without this the progress would be at the end long before the work.
    fed: AtomicU64,
    encoded: Arc<AtomicU64>,
    /// [`Measure::Archive`], and not the usual one.
    by_archive: AtomicBool,
    /// So that the bytes are counted without the lock while nobody pauses.
    paused: AtomicBool,
    state: Mutex<State>,
    resumed: Condvar,
}

/// The handle of a task: the window keeps a clone of it.
#[derive(Debug, Clone, Default)]
pub struct Control(Arc<Shared>);

/// How a task goes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Progress {
    /// The bytes that are done.
    pub done: u64,
    /// All of them.
    pub total: u64,
    /// The entry of the archive that is being read.
    pub entry: Option<usize>,
    /// The path that is being compressed.
    pub path: Option<String>,
}

impl Control {
    /// A task that has not started.
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the task to stop. It does at its next block of bytes.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
        self.set_paused(false);
    }

    /// Whether somebody asked it to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    /// The flag of the cancellation, for the codecs that look at one.
    pub(crate) fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.0.cancelled.clone()
    }

    /// Stops the task for a while, or lets it go on.
    pub fn set_paused(&self, paused: bool) {
        self.state().paused = paused;
        self.0.paused.store(paused, Ordering::Relaxed);
        self.0.resumed.notify_all();
    }

    /// Whether it waits.
    pub fn is_paused(&self) -> bool {
        self.0.paused.load(Ordering::Relaxed)
    }

    /// How it goes.
    pub fn progress(&self) -> Progress {
        let state = self.state();
        let encoded = self.0.encoded.load(Ordering::Relaxed);
        let waiting = self.0.fed.load(Ordering::Relaxed).saturating_sub(encoded);
        Progress {
            done: self.0.done.load(Ordering::Relaxed).saturating_sub(waiting),
            total: self.0.total.load(Ordering::Relaxed),
            entry: state.entry,
            path: state.path.clone(),
        }
    }

    /// The entries that are done since the last time somebody asked.
    pub fn take_finished(&self) -> Vec<usize> {
        std::mem::take(&mut self.state().finished)
    }

    pub(crate) fn start(&self, measure: Measure, total: u64) {
        self.0
            .by_archive
            .store(measure == Measure::Archive, Ordering::Relaxed);
        self.0.done.store(0, Ordering::Relaxed);
        self.0.fed.store(0, Ordering::Relaxed);
        self.0.encoded.store(0, Ordering::Relaxed);
        self.0.total.store(total, Ordering::Relaxed);
    }

    pub(crate) fn at_entry(&self, entry: usize) {
        self.state().entry = Some(entry);
    }

    pub(crate) fn at_path(&self, path: &str) {
        self.state().path = Some(path.to_string());
    }

    pub(crate) fn finished(&self, entry: usize) {
        self.state().finished.push(entry);
    }

    /// Fails when somebody asked to stop, and waits while it is paused.
    pub(crate) fn check(&self) -> Result<()> {
        Ok(self.wait()?)
    }

    fn wait(&self) -> io::Result<()> {
        if self.0.paused.load(Ordering::Relaxed) {
            let mut state = self.state();
            while state.paused && !self.is_cancelled() {
                state = self
                    .0
                    .resumed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
        if self.is_cancelled() {
            return Err(CancelledMark::error());
        }
        Ok(())
    }

    fn count(&self, measure: Measure, bytes: usize) -> io::Result<()> {
        if self.0.by_archive.load(Ordering::Relaxed) == (measure == Measure::Archive) {
            self.0.done.fetch_add(bytes as u64, Ordering::Relaxed);
        }
        self.wait()
    }

    /// Counts bytes of the files.
    pub(crate) fn files(&self, bytes: usize) -> io::Result<()> {
        self.count(Measure::Files, bytes)
    }

    /// The counter of an encoder that says how much it has compressed.
    pub(crate) fn encoded_counter(&self) -> Arc<AtomicU64> {
        self.0.encoded.clone()
    }

    /// Counts bytes that go into an encoder with [`Self::encoded_counter`].
    pub(crate) fn feed(&self, bytes: usize) {
        self.0.fed.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// Whether an error came from the cancellation, whatever a codec made of it.
    pub(crate) fn blame(&self, error: Error) -> Error {
        if self.is_cancelled() {
            Error::Cancelled
        } else {
            error
        }
    }
}

/// A reader that counts what goes through it.
pub(crate) struct Counted<R> {
    inner: R,
    control: Control,
    measure: Measure,
}

impl<R> Counted<R> {
    /// Counts the bytes of the archive.
    pub(crate) fn archive(inner: R, control: &Control) -> Self {
        Self {
            inner,
            control: control.clone(),
            measure: Measure::Archive,
        }
    }

    /// Counts the bytes of the files.
    pub(crate) fn files(inner: R, control: &Control) -> Self {
        Self {
            inner,
            control: control.clone(),
            measure: Measure::Files,
        }
    }
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.control.count(self.measure, read)?;
        Ok(read)
    }
}

impl<R: io::Seek> io::Seek for Counted<R> {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

impl<R: Write> Write for Counted<R> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.control.count(self.measure, written)?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn it_counts_only_what_it_measures() {
        let control = Control::new();
        control.start(Measure::Files, 10);
        io::copy(
            &mut Counted::files(&[0u8; 7][..], &control),
            &mut io::sink(),
        )
        .unwrap();
        io::copy(
            &mut Counted::archive(&[0u8; 3][..], &control),
            &mut io::sink(),
        )
        .unwrap();
        assert_eq!(control.progress().done, 7);
        assert_eq!(control.progress().total, 10);

        // Three of the bytes that were read wait for the encoder.
        control.feed(5);
        control.encoded_counter().fetch_add(2, Ordering::Relaxed);
        assert_eq!(control.progress().done, 4);
        control.encoded_counter().fetch_add(3, Ordering::Relaxed);
        assert_eq!(control.progress().done, 7);
    }

    #[test]
    fn a_cancelled_task_stops_even_when_it_was_paused() {
        let control = Control::new();
        control.set_paused(true);
        let task = control.clone();
        let thread = std::thread::spawn(move || task.check());
        control.cancel();
        assert!(matches!(thread.join().unwrap(), Err(Error::Cancelled)));
        let read = Counted::files(&[0u8; 9][..], &control).read(&mut [0; 9]);
        assert!(matches!(read.map_err(Error::from), Err(Error::Cancelled)));
    }

    #[test]
    fn a_paused_task_goes_on() {
        let control = Control::new();
        control.set_paused(true);
        let task = control.clone();
        let thread = std::thread::spawn(move || task.check());
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!thread.is_finished());
        control.set_paused(false);
        assert!(thread.join().unwrap().is_ok());
    }
}
