//! What Fardo does with the archives on the disk: read their index, extract, test, make and change
//! them. No gpui: everything here runs on another thread, and a [`Control`] follows it.

mod archive;
mod codec;
mod control;
mod create;
mod detect;
mod disk;
mod error;
mod extract;
mod modify;
mod parts;
mod read;
mod source;
mod unfinished;
mod write;

pub use archive::{Archive, every_target, is_archive};
pub use codec::{available_threads, set_threads};
pub use control::{Control, Progress};
pub use create::{Created, Recipe, convert, create};
pub use disk::{Room, room};
pub use error::{Error, Result};
pub use extract::{
    Answer, Conflict, Extracted, Extraction, Failed, OnConflict, Tested, extract, extract_one, test,
};
pub use modify::modify;
pub use parts::MAX_PARTS;
pub use source::{Measured, Skip, incoming, measure};
