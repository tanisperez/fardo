//! What Fardo has on the disk while a task runs, and what is left of it when somebody kills it.
//!
//! Whoever writes one of these files keeps it locked. The system drops the lock when the process
//! ends, whatever the reason, so one that nobody locks belongs to nobody.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How the name of a file that is being written ends.
pub(crate) const PART: &str = ".fardo-part";

/// How the name of a [`WorkFolder`] ends, before its number.
const WORK: &str = ".fardo-work";

/// Its file that is locked, and its folder for everything else.
const LOCK: &str = "lock";
const FILES: &str = "files";

/// How long nobody has written in a file before it can be an old one. It is made first and locked
/// after, and this is much more than what there is between the two.
const QUIET: Duration = Duration::from_secs(60);

/// Whether a name is one that only Fardo gives.
fn is_part(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(PART)
}

fn is_work(name: &str) -> bool {
    name.starts_with('.')
        && name.rsplit_once(WORK).is_some_and(|(_, number)| {
            !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
        })
}

/// Whether a path is something that a task has half done, or left like that.
pub(crate) fn is_unfinished(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    is_part(&name) || is_work(&name)
}

/// Says that a file is in use while it is open. Some disks of the network cannot, and there
/// [`clean`] cannot lock it either, and leaves it.
pub(crate) fn hold(file: &File) {
    let _ = file.try_lock();
}

/// The lock of a file that nobody uses, or `None`.
fn take(path: &Path) -> Option<File> {
    let metadata = fs::symlink_metadata(path).ok()?;
    let quiet = SystemTime::now().duration_since(metadata.modified().ok()?);
    if !metadata.is_file() || quiet.ok()? < QUIET {
        return None;
    }
    let file = OpenOptions::new().read(true).write(true).open(path).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Deletes what the tasks that were killed left in a folder. What cannot be deleted stays.
pub(crate) fn clean(folder: &Path) {
    // The folder of `a.zip` is the one where the process is.
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    let Ok(children) = fs::read_dir(folder) else {
        return;
    };
    let mut deleted = 0;
    for child in children.flatten() {
        let path = child.path();
        let name = child.file_name();
        let name = name.to_string_lossy();
        let done = if is_part(&name) {
            take(&path).is_some_and(|_lock| fs::remove_file(&path).is_ok())
        } else if is_work(&name) && child.file_type().is_ok_and(|kind| kind.is_dir()) {
            take(&path.join(LOCK)).is_some_and(|lock| {
                WorkFolder {
                    path,
                    lock: Some(lock),
                }
                .remove()
            })
        } else {
            false
        };
        deleted += usize::from(done);
    }
    if deleted > 0 {
        log::info!("deleted {deleted} things that a killed task left");
    }
}

/// A folder that goes away with everything it has.
pub(crate) struct WorkFolder {
    path: PathBuf,
    lock: Option<File>,
}

impl WorkFolder {
    /// In the same disk as the archive: the temporary one can be small, or be memory.
    pub(crate) fn beside(target: &Path) -> io::Result<Self> {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
        for number in 1..100 {
            let path = target.with_file_name(format!(".{name}{WORK}{number}"));
            match fs::create_dir(&path) {
                Ok(()) => {
                    let mut folder = Self { path, lock: None };
                    let lock = File::create_new(folder.path.join(LOCK))?;
                    hold(&lock);
                    folder.lock = Some(lock);
                    fs::create_dir(folder.files())?;
                    return Ok(folder);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = error,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }

    /// Where the files go.
    pub(crate) fn files(&self) -> PathBuf {
        self.path.join(FILES)
    }

    /// Deletes it, the lock at the end: until then it is in use.
    fn remove(&mut self) -> bool {
        let _ = fs::remove_dir_all(self.files());
        // Windows does not delete a folder with a file that is open.
        self.lock = None;
        fs::remove_dir_all(&self.path).is_ok()
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        if self.path.exists() {
            self.remove();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    /// A file that was written an hour ago.
    fn old(path: &Path) -> File {
        let file = File::create_new(path).unwrap();
        let hour = Duration::from_secs(3600);
        file.set_modified(SystemTime::now() - hour).unwrap();
        file
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|child| child.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn only_what_nobody_uses_is_deleted() {
        let root = tempfile::tempdir().unwrap();
        let at = |name: &str| root.path().join(name);
        drop(old(&at(".killed.zip.001.fardo-part")));
        drop(old(&at(".killed.zip.002.fardo-part")));
        drop(old(&at(".photo.jpg.fardo-part")));
        drop(old(&at("mine.fardo-part")));
        drop(old(&at(".mine.zip")));
        File::create_new(at(".new.zip.001.fardo-part")).unwrap();
        fs::create_dir(at(".folder.fardo-part")).unwrap();
        let used = old(&at(".used.zip.001.fardo-part"));
        hold(&used);

        clean(root.path());
        assert_eq!(
            names(root.path()),
            [
                ".folder.fardo-part",
                ".mine.zip",
                ".new.zip.001.fardo-part",
                ".used.zip.001.fardo-part",
                "mine.fardo-part",
            ]
        );
        // The process that used it is not there any more.
        drop(used);
        clean(root.path());
        assert!(!at(".used.zip.001.fardo-part").exists());
    }

    #[test]
    fn the_folder_of_a_killed_task_is_deleted_whole() {
        let root = tempfile::tempdir().unwrap();
        let killed = root.path().join(".a.7z.fardo-work1");
        fs::create_dir_all(killed.join("files/Obra")).unwrap();
        fs::write(killed.join("files/Obra/a.txt"), "a").unwrap();
        drop(old(&killed.join(LOCK)));
        // Without a lock nobody knows whose it is.
        fs::create_dir(root.path().join(".b.7z.fardo-work1")).unwrap();

        let used = WorkFolder::beside(&root.path().join("a.7z")).unwrap();
        let hour = Duration::from_secs(3600);
        let lock = used.lock.as_ref().unwrap();
        lock.set_modified(SystemTime::now() - hour).unwrap();
        clean(root.path());
        assert_eq!(
            names(root.path()),
            [".a.7z.fardo-work2", ".b.7z.fardo-work1"]
        );
        drop(used);
        assert_eq!(names(root.path()), [".b.7z.fardo-work1"]);
    }
}
