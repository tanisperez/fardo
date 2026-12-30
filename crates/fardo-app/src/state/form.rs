//! The archive that is being prepared: what goes in and how it is made.

use std::path::{Path, PathBuf};

use fardo_archive::{Measured, Recipe, Skip};
use fardo_core::{Format, Level};

use super::launch::name_of;
use super::settings::Choice;

/// The size of the parts of an archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Split {
    #[default]
    None,
    /// What most mail takes.
    Mail,
    Hundred,
    /// A compact disc.
    Disc,
    /// The largest file of FAT32.
    Fat,
}

impl Split {
    /// The bytes of each part, `None` for one file.
    pub fn size(self) -> Option<u64> {
        const MB: u64 = 1_000_000;
        match self {
            Split::None => None,
            Split::Mail => Some(25 * MB),
            Split::Hundred => Some(100 * MB),
            Split::Disc => Some(700 * MB),
            Split::Fat => Some(4000 * MB),
        }
    }
}

impl Choice for Split {
    const ALL: &'static [(Self, &'static str)] = &[
        (Split::None, "none"),
        (Split::Mail, "25"),
        (Split::Hundred, "100"),
        (Split::Disc, "700"),
        (Split::Fat, "4000"),
    ];
}

/// Something that goes into the archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    /// What it has, once somebody counted it.
    pub measured: Option<Measured>,
}

/// A new archive. Its name and its password live in their fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub items: Vec<Item>,
    pub format: Format,
    pub level: Level,
    pub hide_names: bool,
    pub split: Split,
    pub folder: PathBuf,
}

impl Form {
    pub fn new(format: Format, level: Level, folder: PathBuf) -> Self {
        Self {
            items: Vec::new(),
            format,
            level,
            hide_names: false,
            split: Split::None,
            folder,
        }
    }

    /// Adds what is not there yet, and returns it: nobody has counted it.
    pub fn add(&mut self, paths: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut added = Vec::new();
        for path in paths {
            if !self.items.iter().any(|item| item.path == path) {
                self.items.push(Item {
                    path: path.clone(),
                    measured: None,
                });
                added.push(path);
            }
        }
        added
    }

    pub fn remove(&mut self, path: &Path) {
        self.items.retain(|item| item.path != path);
    }

    /// Notes what something has. One that is not there any more goes away.
    pub fn measured(&mut self, path: &Path, measured: Option<Measured>) {
        match measured {
            None => self.remove(path),
            Some(measured) => {
                if let Some(item) = self.items.iter_mut().find(|item| item.path == path) {
                    item.measured = Some(measured);
                }
            }
        }
    }

    /// The files and their size, and whether everything is counted.
    pub fn total(&self) -> (u64, u64, bool) {
        self.items
            .iter()
            .fold((0, 0, true), |(files, size, whole), item| {
                match item.measured {
                    Some(measured) => (files + measured.files, size + measured.size, whole),
                    None => (files, size, false),
                }
            })
    }

    /// The password hides the names of a 7Z alone, and only when there is one.
    pub fn recipe(&self, password: &str, skip: Skip) -> Recipe {
        let password = (self.format.can_encrypt() && !password.is_empty()).then_some(password);
        Recipe {
            format: self.format,
            level: self.level,
            password: password.map(str::to_string),
            hide_names: self.hide_names && password.is_some() && self.format.can_hide_names(),
            part_size: self.split.size(),
            skip,
        }
    }

    pub fn sources(&self) -> Vec<PathBuf> {
        self.items.iter().map(|item| item.path.clone()).collect()
    }

    /// Where the archive goes. Somebody can write the extension too.
    pub fn target(&self, name: &str) -> PathBuf {
        let name = name.trim();
        let extension = self.format.extension();
        let bare = match name.to_lowercase().ends_with(extension) {
            true => &name[..name.len() - extension.len()],
            false => name,
        };
        self.folder.join(format!("{bare}{extension}"))
    }
}

/// The name of an archive with some things inside: the one of the only one, or the one of the
/// folder where they are.
pub fn suggested_name(paths: &[PathBuf]) -> Option<String> {
    let name = match paths {
        [] => return None,
        [one] if one.is_dir() => name_of(one),
        [one] => {
            let name = name_of(one);
            fardo_core::path::split_extension(&name).0.to_string()
        }
        [first, ..] => name_of(
            first
                .parent()
                .filter(|folder| folder.file_name().is_some())?,
        ),
    };
    Some(name)
}

/// Where an archive goes beside another one with its name, or with a number when it is taken.
/// Blocking.
pub fn own_target(beside: &Path, format: Format) -> PathBuf {
    let folder = beside.parent().unwrap_or(Path::new(""));
    let name = format!(
        "{}{}",
        super::session::own_name(&name_of(beside)),
        format.extension()
    );
    folder.join(fardo_core::path::free_name(&name, |name| {
        folder.join(name).symlink_metadata().is_ok()
    }))
}

/// The folder where the archive of some things goes when nobody says another.
pub fn beside(paths: &[PathBuf]) -> Option<PathBuf> {
    paths.first()?.parent().map(Path::to_path_buf)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use fardo_core::Filter;
    use pretty_assertions::assert_eq;

    use super::*;

    fn form() -> Form {
        Form::new(Format::SevenZ, Level::Normal, "/out".into())
    }

    #[test]
    fn each_thing_goes_in_once() {
        let mut form = form();
        assert_eq!(form.add(vec!["/a".into(), "/b".into()]).len(), 2);
        assert_eq!(form.add(vec!["/b".into(), "/c".into()]), [Path::new("/c")]);
        let measured = |files, size| {
            Some(Measured {
                folder: false,
                files,
                size,
            })
        };
        form.measured(Path::new("/a"), measured(3, 10));
        assert_eq!(form.total(), (3, 10, false));
        form.measured(Path::new("/b"), measured(1, 5));
        form.measured(Path::new("/c"), None);
        assert_eq!(form.total(), (4, 15, true));
        form.remove(Path::new("/a"));
        assert_eq!(form.sources(), [Path::new("/b")]);
    }

    #[test]
    fn the_extension_is_never_twice() {
        let mut form = form();
        assert_eq!(form.target(" Entrega "), Path::new("/out/Entrega.7z"));
        assert_eq!(form.target("Entrega.7Z"), Path::new("/out/Entrega.7z"));
        form.format = Format::Tar(Some(Filter::Gzip));
        assert_eq!(form.target("v1.2"), Path::new("/out/v1.2.tar.gz"));
    }

    #[test]
    fn a_tar_has_no_password() {
        let mut form = form();
        form.hide_names = true;
        let recipe = form.recipe("clave", Skip::default());
        assert!(recipe.hide_names && recipe.password.is_some());
        let recipe = form.recipe("", Skip::default());
        assert!(!recipe.hide_names && recipe.password.is_none());
        form.format = Format::Tar(None);
        let recipe = form.recipe("clave", Skip::default());
        assert!(!recipe.hide_names && recipe.password.is_none());
    }

    #[test]
    fn the_name_comes_from_what_goes_in() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("v1.2");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(suggested_name(&[folder]).unwrap(), "v1.2");
        assert_eq!(suggested_name(&["/x/a.txt".into()]).unwrap(), "a");
        let two = ["/x/a.txt".into(), "/x/b.txt".into()];
        assert_eq!(suggested_name(&two).unwrap(), "x");
        assert_eq!(suggested_name(&["/a".into(), "/b".into()]), None);
        assert_eq!(beside(&two).unwrap(), Path::new("/x"));
    }
}
