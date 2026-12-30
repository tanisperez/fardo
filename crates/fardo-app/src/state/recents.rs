//! The last archives that were opened or made, in `<config dir>/fardo/recents.toml`, and the last
//! folders chosen as a destination.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "recents.toml";
/// The empty window shows them all.
const MOST: usize = 5;
const MOST_FOLDERS: usize = 4;

/// An archive that was open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    /// When, in seconds since 1970.
    pub opened: i64,
}

/// What Fardo remembers, the last one first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Recents {
    #[serde(default)]
    pub archives: Vec<Recent>,
    /// Where things were extracted.
    #[serde(default)]
    pub extracted: Vec<PathBuf>,
    /// Where archives were made.
    #[serde(default)]
    pub created: Vec<PathBuf>,
}

fn push_folder(folders: &mut Vec<PathBuf>, folder: PathBuf) {
    folders.retain(|other| *other != folder);
    folders.insert(0, folder);
    folders.truncate(MOST_FOLDERS);
}

impl Recents {
    pub fn add(&mut self, path: PathBuf, now: i64) {
        self.archives.retain(|recent| recent.path != path);
        self.archives.insert(0, Recent { path, opened: now });
        self.archives.truncate(MOST);
    }

    pub fn forget(&mut self, path: &Path) {
        self.archives.retain(|recent| recent.path != path);
    }

    pub fn extracted_in(&mut self, folder: PathBuf) {
        push_folder(&mut self.extracted, folder);
    }

    pub fn created_in(&mut self, folder: PathBuf) {
        push_folder(&mut self.created, folder);
    }
}

fn folder() -> Option<PathBuf> {
    super::config::config_dir()
}

pub fn load() -> Recents {
    folder().map_or_else(Recents::default, |base| read(&base))
}

/// Writes the list. Blocking.
pub fn save(recents: &Recents) {
    if let Some(base) = folder() {
        write(&base, recents);
    }
}

fn read(base: &Path) -> Recents {
    let Ok(text) = fs::read_to_string(base.join(FILE)) else {
        return Recents::default();
    };
    toml::from_str(&text).unwrap_or_else(|error| {
        log::warn!("ignoring {FILE}: {}", error.message());
        Recents::default()
    })
}

fn write(base: &Path, recents: &Recents) {
    let result = toml::to_string(recents)
        .map_err(|error| error.to_string())
        .and_then(|text| {
            fs::create_dir_all(base).map_err(|error| error.to_string())?;
            fs::write(base.join(FILE), text).map_err(|error| error.to_string())
        });
    if let Err(error) = result {
        log::warn!("cannot save {FILE}: {error}");
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_last_one_goes_first_and_only_once() {
        let mut recents = Recents::default();
        for (now, name) in ["a", "b", "c", "a", "d", "e", "f"].into_iter().enumerate() {
            recents.add(name.into(), now as i64);
        }
        let names = |recents: &Recents| {
            let names = recents.archives.iter().map(|recent| recent.path.clone());
            names.collect::<Vec<_>>()
        };
        assert_eq!(
            names(&recents),
            ["f", "e", "d", "a", "c"].map(PathBuf::from)
        );
        recents.forget(Path::new("d"));
        assert_eq!(names(&recents).len(), 4);
        recents.extracted_in("x".into());
        recents.extracted_in("y".into());
        recents.extracted_in("x".into());
        assert_eq!(recents.extracted, ["x", "y"].map(PathBuf::from));
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), Recents::default());
        write(dir.path(), &recents);
        assert_eq!(read(dir.path()), recents);
    }
}
