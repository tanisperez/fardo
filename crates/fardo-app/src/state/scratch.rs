//! The files that leave an archive to be opened, seen or copied: a folder of its own for each one,
//! in the cache. Other applications can have them open after Fardo closes, so they are deleted a
//! day later, when Fardo starts.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// How long a file stays.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

fn base() -> Option<PathBuf> {
    Some(
        dirs::cache_dir()?
            .join(fardo_cli::IDENTITY.slug)
            .join("open"),
    )
}

/// A new folder, that nobody else can read. Blocking.
pub fn new_folder() -> io::Result<PathBuf> {
    new_folder_in(&base().ok_or(io::ErrorKind::NotFound)?)
}

fn new_folder_in(base: &Path) -> io::Result<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    fs::create_dir_all(base)?;
    make_private(base)?;
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = base.join(format!("{}-{number}", std::process::id()));
        match fs::create_dir(&folder) {
            // The number of the process of another day.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            created => return created.map(|()| folder),
        }
    }
}

#[cfg(unix)]
fn make_private(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))
}

/// The cache of Windows is already of the user alone.
#[cfg(not(unix))]
fn make_private(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Deletes what is old. Blocking.
pub fn clean() {
    if let Some(base) = base() {
        clean_in(&base, SystemTime::now());
    }
}

fn clean_in(base: &Path, now: SystemTime) {
    let Ok(folders) = fs::read_dir(base) else {
        return;
    };
    for folder in folders.flatten() {
        let old = folder
            .metadata()
            .and_then(|data| data.modified())
            .is_ok_and(|time| now.duration_since(time).is_ok_and(|age| age > KEPT));
        // Windows keeps the ones that are open, and they go another day.
        if old && let Err(error) = fs::remove_dir_all(folder.path()) {
            log::debug!("an old folder stays: {:?}", error.kind());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_new_and_old_ones_go() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("open");
        let (one, two) = (new_folder_in(&base).unwrap(), new_folder_in(&base).unwrap());
        assert_ne!(one, two);
        fs::write(one.join("a.txt"), "a").unwrap();
        clean_in(&base, SystemTime::now());
        assert!(one.exists() && two.exists());
        clean_in(&base, SystemTime::now() + KEPT + KEPT);
        assert!(!one.exists() && !two.exists());
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_reads_them() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("open");
        new_folder_in(&base).unwrap();
        let mode = fs::metadata(&base).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
