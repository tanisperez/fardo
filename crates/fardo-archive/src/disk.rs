//! What is asked to the disk.

use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// When a file changed, in seconds since 1970.
pub(crate) fn modified(metadata: &Metadata) -> Option<i64> {
    let time = metadata.modified().ok()?;
    Some(match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs() as i64,
        Err(before) => -(before.duration().as_secs() as i64),
    })
}

/// The permissions of Unix.
pub(crate) fn mode(metadata: &Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(metadata.permissions().mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

/// The room of the disk where a folder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    /// The bytes that are free.
    pub free: u64,
    /// The folder where the disk is mounted, or its letter.
    pub mount: PathBuf,
}

/// How much room there is for a folder, that may not be there yet. `None` when nobody knows.
pub fn room(folder: &Path) -> Option<Room> {
    let there = folder.ancestors().find(|folder| folder.exists())?;
    let there = there.canonicalize().ok()?;
    // Windows gives `\\?\C:\Users`, and the disk is `C:\`.
    let text = there.to_string_lossy().into_owned();
    let there = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
    let disks = sysinfo::Disks::new_with_refreshed_list()
        .inspect_err(|error| log::warn!("cannot list the disks: {error}"))
        .ok()?;
    disks
        .iter()
        .filter(|disk| there.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().as_os_str().len())
        .map(|disk| Room {
            free: disk.available_space(),
            mount: disk.mount_point().to_path_buf(),
        })
}
