//! What Fardo knows about an archive without touching the disk: the formats and what each one can
//! do, the entries, the tree they make, its order, and the changes that wait to be saved.

pub mod entry;
pub mod format;
pub mod level;
pub mod path;
pub mod plan;
pub mod tree;

pub use entry::{Entry, EntryKind, Listing};
pub use format::{Filter, Format};
pub use level::Level;
pub use plan::{Addition, EntryChange, Plan};
pub use tree::{ArchiveTree, Changes, NodeId, SortColumn, SortOrder, Tag};
