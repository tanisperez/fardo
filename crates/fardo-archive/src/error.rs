//! What can go wrong with an archive.

use std::io;
use std::path::{Path, PathBuf};

use crate::create::Unreadable;

/// Why something could not be done with an archive.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The disk said no.
    #[error("the disk failed: {0}")]
    Io(#[source] io::Error),
    /// The file is not an archive Fardo knows.
    #[error("it is not an archive that Fardo knows")]
    NotAnArchive,
    /// The archive uses something Fardo cannot read.
    #[error("the archive uses something that is not supported: {0}")]
    Unsupported(String),
    /// The entry would be written, or would point, out of the folder.
    #[error("it leaves the folder where it is extracted")]
    Outside,
    /// It needs a password.
    #[error("the archive needs a password")]
    PasswordNeeded,
    /// The password is not the right one.
    #[error("the password is not the right one")]
    WrongPassword,
    /// The archive is broken.
    #[error("the archive is damaged: {0}")]
    Damaged(String),
    /// A part of a split archive is not there.
    #[error("a part of the archive is missing: {0}")]
    MissingPart(String),
    /// The archive is not the one that was opened.
    #[error("the archive has changed since it was opened")]
    Changed,
    /// The disk is full.
    #[error("there is no room left on the disk")]
    NoSpace,
    /// Something with that name is already there.
    #[error("the file already exists")]
    Exists,
    /// A file that goes into an archive cannot be read.
    #[error("a file that goes into the archive cannot be read")]
    Unreadable(PathBuf),
    /// Somebody asked to stop.
    #[error("cancelled")]
    Cancelled,
}

/// The result of what this crate does.
pub type Result<T> = std::result::Result<T, Error>;

/// What [`crate::Control`] puts in an [`io::Error`] to go through the codecs.
#[derive(Debug)]
pub(crate) struct CancelledMark;

impl std::fmt::Display for CancelledMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for CancelledMark {}

impl CancelledMark {
    pub(crate) fn error() -> io::Error {
        io::Error::other(CancelledMark)
    }

    pub(crate) fn is_in(error: &io::Error) -> bool {
        error
            .get_ref()
            .is_some_and(|inner| inner.is::<CancelledMark>())
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if CancelledMark::is_in(&error) {
            return Error::Cancelled;
        }
        let unreadable = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<Unreadable>());
        if let Some(unreadable) = unreadable {
            return Error::Unreadable(unreadable.path.to_path_buf());
        }
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::NoSpace,
            io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => {
                Error::Damaged(error.to_string())
            }
            io::ErrorKind::AlreadyExists => Error::Exists,
            _ => Error::Io(error),
        }
    }
}

impl Error {
    pub(crate) fn unreadable(path: &Path) -> Self {
        Error::Unreadable(path.to_path_buf())
    }

    /// Whether nothing else can be done after it, whatever the other entries are.
    pub(crate) fn is_fatal(&self) -> bool {
        matches!(
            self,
            Error::Cancelled | Error::NoSpace | Error::PasswordNeeded | Error::WrongPassword
        )
    }
}
