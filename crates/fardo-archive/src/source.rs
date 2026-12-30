//! The files of the disk that go into an archive.

use std::fs::{self, File, Metadata};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use fardo_core::path;
use fardo_core::tree::Incoming;
use ignore::Match;
use ignore::gitignore::Gitignore;

use crate::error::Result;
use crate::unfinished::is_unfinished;
use crate::{Control, disk};

/// What a file of the disk is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DiskKind {
    File,
    Folder,
    /// A link, and where it points. What it points to is not followed.
    Link(String),
}

/// A file of the disk and its path in the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiskItem {
    pub path: String,
    /// `None` for a folder that is made in the archive.
    pub source: Option<PathBuf>,
    pub kind: DiskKind,
    pub size: u64,
    pub modified: Option<i64>,
    pub mode: Option<u32>,
}

impl DiskItem {
    /// Looks at a file. `None` for what is not a file of a person: a socket, a pipe, a device.
    pub(crate) fn look(path: String, source: &Path) -> Result<Option<Self>> {
        let metadata = fs::symlink_metadata(source)?;
        let kind = if metadata.is_dir() {
            DiskKind::Folder
        } else if metadata.is_symlink() {
            let target = fs::read_link(source)?;
            let target = target.to_string_lossy().into_owned();
            DiskKind::Link(if cfg!(windows) {
                target.replace('\\', "/")
            } else {
                target
            })
        } else if metadata.is_file() {
            DiskKind::File
        } else {
            return Ok(None);
        };
        Ok(Some(Self::new(path, source, kind, &metadata)))
    }

    fn new(path: String, source: &Path, kind: DiskKind, metadata: &Metadata) -> Self {
        Self {
            size: if kind == DiskKind::File {
                metadata.len()
            } else {
                0
            },
            path,
            source: Some(source.to_path_buf()),
            kind,
            modified: disk::modified(metadata),
            mode: disk::mode(metadata),
        }
    }

    /// An empty folder that is not on the disk.
    pub(crate) fn folder(path: String) -> Self {
        Self {
            path,
            source: None,
            kind: DiskKind::Folder,
            size: 0,
            modified: Some(now()),
            mode: Some(0o755),
        }
    }
}

/// This moment, in seconds since 1970.
pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// What goes into an archive, and what cannot.
#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub items: Vec<DiskItem>,
    pub skipped: Vec<PathBuf>,
}

impl Scan {
    /// How many files there are, links included.
    pub(crate) fn files(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.kind != DiskKind::Folder)
            .count()
    }

    pub(crate) fn size(&self) -> u64 {
        self.items.iter().map(|item| item.size).sum()
    }
}

/// What is left out of the folders, besides what a task of Fardo has half done. What somebody chose
/// by its name goes in whatever it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Skip {
    /// The files that the systems leave in the folders: `.DS_Store`, `Thumbs.db`, `desktop.ini`.
    pub system: bool,
    /// What the `.gitignore` of each folder says.
    pub git: bool,
}

/// The files that Windows and macOS leave in the folders, in lower case.
const SYSTEM_FILES: [&str; 3] = [".ds_store", "thumbs.db", "desktop.ini"];

/// The `.gitignore` of a folder, and the ones above it.
struct Rules {
    here: Gitignore,
    above: Option<Rc<Rules>>,
}

/// Whether some rules leave a path out. The closest ones win, as in Git.
fn is_ignored(rules: Option<&Rc<Rules>>, path: &Path, folder: bool) -> bool {
    let mut rules = rules;
    while let Some(rule) = rules {
        match rule.here.matched(path, folder) {
            Match::None => rules = rule.above.as_ref(),
            Match::Ignore(_) => return true,
            Match::Whitelist(_) => return false,
        }
    }
    false
}

impl Skip {
    /// What a folder has and goes in, with the rules for what is inside of it.
    fn children(
        self,
        folder: &Path,
        rules: Option<Rc<Rules>>,
    ) -> Result<(Vec<PathBuf>, Option<Rc<Rules>>)> {
        let mut paths = children(folder)?;
        paths.retain(|path| !is_unfinished(path));
        if self.system {
            paths.retain(|path| {
                let name = name_of(path).to_lowercase();
                !SYSTEM_FILES.contains(&name.as_str())
            });
        }
        let mut rules = rules;
        if self.git {
            let file = folder.join(".gitignore");
            if file.is_file() {
                // A line that is wrong is left out, and the others count.
                rules = Some(Rc::new(Rules {
                    here: Gitignore::new(&file).0,
                    above: rules,
                }));
            }
            if rules.is_some() {
                paths.retain(|path| {
                    let folder = fs::symlink_metadata(path).is_ok_and(|found| found.is_dir());
                    !is_ignored(rules.as_ref(), path, folder)
                });
            }
        }
        Ok((paths, rules))
    }
}

/// The names of what a folder has, in order. An archive made twice of the same folder is the same.
pub(crate) fn children(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = fs::read_dir(folder)?
        .map(|child| child.map(|child| child.path()))
        .collect::<std::io::Result<_>>()?;
    paths.sort();
    Ok(paths)
}

fn name_of(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        // A whole disk: `/` or `C:\`.
        None => "disk".to_string(),
    }
}

/// Finds everything there is in some files and folders. `except` is the archive that is being made,
/// that can be inside of them. What cannot be read is skipped, and said.
pub(crate) fn scan(
    sources: &[PathBuf],
    except: &[&Path],
    skip: Skip,
    control: &Control,
) -> Result<Scan> {
    let mut scan = Scan::default();
    let mut names: Vec<String> = Vec::new();
    for source in sources {
        // Two files with one name can come from different folders.
        let name = path::free_name(&name_of(source), |name| {
            names.iter().any(|taken| taken == name)
        });
        names.push(name.clone());
        let mut pending = vec![(name, source.clone(), None)];
        while let Some((path, source, rules)) = pending.pop() {
            control.check()?;
            if except.contains(&source.as_path()) {
                continue;
            }
            let item = match DiskItem::look(path, &source) {
                Ok(Some(item)) => item,
                Ok(None) | Err(_) => {
                    scan.skipped.push(source);
                    continue;
                }
            };
            match item.kind {
                DiskKind::Folder => {
                    let Ok((children, rules)) = skip.children(&source, rules) else {
                        scan.skipped.push(source);
                        continue;
                    };
                    let inside = children.into_iter().rev().map(|child| {
                        let path = format!("{}/{}", item.path, name_of(&child));
                        (path, child, rules.clone())
                    });
                    pending.extend(inside);
                }
                DiskKind::File if File::open(&source).is_err() => {
                    scan.skipped.push(source);
                    continue;
                }
                _ => {}
            }
            scan.items.push(item);
        }
    }
    Ok(scan)
}

/// A file or a folder with everything it has, ready to be added to a tree. It stops when somebody
/// cancels.
pub fn incoming(source: &Path, skip: Skip, control: &Control) -> Result<Incoming> {
    // The folders wait here for what they have, from the one outside to the one inside.
    let mut open: Vec<(Incoming, Vec<PathBuf>, Option<Rc<Rules>>)> = Vec::new();
    let mut next = Some(source.to_path_buf());
    loop {
        control.check()?;
        let done = match next.take() {
            Some(path) => {
                let metadata = fs::symlink_metadata(&path)?;
                let item = Incoming {
                    name: name_of(&path),
                    source: Some(path.clone()),
                    folder: metadata.is_dir(),
                    size: if metadata.is_file() {
                        metadata.len()
                    } else {
                        0
                    },
                    modified: disk::modified(&metadata),
                    children: Vec::new(),
                };
                if item.folder {
                    let above = open.last().and_then(|(_, _, rules)| rules.clone());
                    let (mut inside, rules) = skip.children(&path, above)?;
                    inside.reverse();
                    open.push((item, inside, rules));
                    None
                } else {
                    Some(item)
                }
            }
            None => None,
        };
        match open.last_mut() {
            None => {
                if let Some(done) = done {
                    return Ok(done);
                }
                return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
            }
            Some((folder, inside, _)) => {
                folder.children.extend(done);
                next = inside.pop();
            }
        }
        if next.is_none()
            && let Some((folder, ..)) = open.pop()
        {
            match open.last_mut() {
                None => return Ok(folder),
                Some((above, ..)) => above.children.push(folder),
            }
        }
    }
}

/// How much there is in a file or a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Measured {
    /// Whether it is a folder.
    pub folder: bool,
    /// How many files.
    pub files: u64,
    /// Their size together.
    pub size: u64,
}

/// Counts what there is in a file or a folder, without following the links.
pub fn measure(source: &Path, skip: Skip, control: &Control) -> Result<Measured> {
    let mut measured = Measured {
        folder: fs::symlink_metadata(source)?.is_dir(),
        ..Measured::default()
    };
    let mut pending = vec![(source.to_path_buf(), None)];
    while let Some((path, rules)) = pending.pop() {
        control.check()?;
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            if let Ok((children, rules)) = skip.children(&path, rules) {
                pending.extend(children.into_iter().map(|child| (child, rules.clone())));
            }
        } else {
            measured.files += 1;
            measured.size += if metadata.is_file() {
                metadata.len()
            } else {
                0
            };
        }
    }
    Ok(measured)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn sample(root: &Path) -> PathBuf {
        let folder = root.join("site");
        fs::create_dir_all(folder.join("img/empty")).unwrap();
        fs::write(folder.join("index.html"), "hello").unwrap();
        fs::write(folder.join("img/a.png"), [0; 10]).unwrap();
        folder
    }

    #[test]
    fn a_folder_goes_in_with_everything_it_has() {
        let root = tempfile::tempdir().unwrap();
        let folder = sample(root.path());
        let control = Control::new();
        let except = folder.join("index.html");
        let scan = scan(
            &[folder.clone(), folder.clone()],
            &[&except],
            Skip::default(),
            &control,
        )
        .unwrap();
        let paths: Vec<_> = scan.items.iter().map(|item| item.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "site",
                "site/img",
                "site/img/a.png",
                "site/img/empty",
                "site (2)",
                "site (2)/img",
                "site (2)/img/a.png",
                "site (2)/img/empty",
            ]
        );
        assert_eq!(
            measure(&folder, Skip::default(), &control).unwrap(),
            Measured {
                folder: true,
                files: 2,
                size: 15
            }
        );
    }

    #[test]
    fn what_comes_into_the_tree_has_its_shape() {
        let root = tempfile::tempdir().unwrap();
        let folder = sample(root.path());
        let control = Control::new();
        let site = incoming(&folder, Skip::default(), &control).unwrap();
        assert_eq!((site.name.as_str(), site.children.len()), ("site", 2));
        let img = &site.children[0];
        assert_eq!((img.name.as_str(), img.children.len()), ("img", 2));
        assert_eq!(img.children[0].size, 10);
        assert!(img.children[1].folder);
        let file = incoming(&folder.join("index.html"), Skip::default(), &control).unwrap();
        assert_eq!((file.folder, file.size), (false, 5));
        assert!(incoming(&root.path().join("missing"), Skip::default(), &control).is_err());
    }

    #[test]
    fn what_nobody_wants_stays_out() {
        let root = tempfile::tempdir().unwrap();
        let folder = sample(root.path());
        fs::write(folder.join("img/Thumbs.db"), "x").unwrap();
        fs::write(folder.join("img/.a.zip.001.fardo-part"), "x").unwrap();
        fs::create_dir(folder.join(".a.7z.fardo-work1")).unwrap();
        fs::write(folder.join(".gitignore"), "*.png\nempty/\n").unwrap();
        fs::create_dir(folder.join("keep")).unwrap();
        fs::write(folder.join("keep/.gitignore"), "!b.png\n").unwrap();
        fs::write(folder.join("keep/b.png"), "b").unwrap();
        let control = Control::new();
        let found = |skip| {
            let scan = scan(std::slice::from_ref(&folder), &[], skip, &control).unwrap();
            let files = scan.items.iter().map(|item| item.path.clone());
            let files: Vec<_> = files.collect();
            let measured = measure(&folder, skip, &control).unwrap();
            assert_eq!(measured.files as usize, scan.files());
            let whole = incoming(&folder, skip, &control).unwrap();
            fn count(item: &Incoming) -> usize {
                1 + item.children.iter().map(count).sum::<usize>()
            }
            assert_eq!(count(&whole), scan.items.len());
            files
        };
        assert_eq!(found(Skip::default()).len(), 10);
        let system = Skip {
            system: true,
            git: false,
        };
        assert!(!found(system).contains(&"site/img/Thumbs.db".to_string()));
        let git = Skip {
            system: true,
            git: true,
        };
        assert_eq!(
            found(git),
            [
                "site",
                "site/.gitignore",
                "site/img",
                "site/index.html",
                "site/keep",
                "site/keep/.gitignore",
                "site/keep/b.png",
            ]
        );
    }
}
