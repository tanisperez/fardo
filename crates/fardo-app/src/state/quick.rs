//! What a file manager asks for: archives to extract or files to compress, one after the other,
//! without opening the whole window.

use std::path::{Path, PathBuf};

use fardo_archive::{Answer, Archive, Conflict, Control, Error, Extraction, Recipe, every_target};
use fardo_core::{ArchiveTree, Format};

use super::form::{self, suggested_name};
use super::launch::name_of;
use super::session::{destination, own_name};
use super::settings::Settings;

/// Something to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// Extracts an archive in a folder, or beside it.
    Extract {
        archive: PathBuf,
        into: Option<PathBuf>,
    },
    /// Makes an archive beside the files.
    Compress {
        sources: Vec<PathBuf>,
        format: Format,
    },
}

impl Order {
    /// The name of its archive.
    pub fn name(&self) -> String {
        match self {
            Order::Extract { archive, .. } => name_of(archive),
            Order::Compress { sources, format } => {
                let name = suggested_name(sources);
                let name = name.unwrap_or_else(|| rust_i18n::t!("compose.title").into_owned());
                format!("{name}{}", format.extension())
            }
        }
    }

    pub fn format(&self) -> Option<Format> {
        match self {
            Order::Extract { archive, .. } => super::icons::format_of(&name_of(archive)),
            Order::Compress { format, .. } => Some(*format),
        }
    }
}

/// What somebody answered before starting.
#[derive(Debug, Clone, Default)]
pub struct Answers {
    pub password: Option<String>,
    /// It can take as much as it wants.
    pub grows: bool,
}

/// How an order ended.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    Extracted {
        files: usize,
        /// What is not on the disk.
        missing: usize,
        folder: PathBuf,
    },
    Compressed {
        path: PathBuf,
        size: u64,
        original_size: u64,
        /// What could not be read.
        missing: usize,
    },
    /// It would take many times its size: somebody has to say yes.
    Grows { times: u64, size: u64 },
}

/// Does it. Blocking.
pub fn run(
    order: &Order,
    answers: &Answers,
    settings: &Settings,
    control: &Control,
    ask: &(dyn Fn(Conflict) -> Answer + Sync),
) -> Result<End, Error> {
    match order {
        Order::Extract { archive, into } => {
            extract(archive, into.as_deref(), answers, settings, control, ask)
        }
        Order::Compress { sources, format } => compress(sources, *format, order, settings, control),
    }
}

fn extract(
    path: &Path,
    into: Option<&Path>,
    answers: &Answers,
    settings: &Settings,
    control: &Control,
    ask: &(dyn Fn(Conflict) -> Answer + Sync),
) -> Result<End, Error> {
    let archive = Archive::open(path, answers.password.as_deref(), control)?;
    let listing = archive.listing();
    let targets = every_target(&listing.entries);
    if archive.needs_password(&targets) {
        return Err(Error::PasswordNeeded);
    }
    if let Some(times) = listing.suspicious_growth()
        && settings.warn_growth
        && !answers.grows
    {
        let size = listing.total_size();
        return Ok(End::Grows { times, size });
    }
    let base = into.or(archive.path().parent()).unwrap_or(Path::new(""));
    let loose = !ArchiveTree::new(listing).has_one_root();
    let folder = destination(base, &archive, loose, settings.own_folder);
    if fardo_archive::room(&folder).is_some_and(|room| room.free < listing.total_size()) {
        return Err(Error::NoSpace);
    }
    let extraction = Extraction {
        targets: &targets,
        folder: &folder,
        on_conflict: settings.on_conflict,
        keep_attributes: settings.keep_attributes,
        ask,
    };
    let extracted = fardo_archive::extract(&archive, extraction, control)?;
    let missing = extracted.skipped
        + extracted.failed.len()
        + listing.blocked()
        + usize::from(extracted.ends_badly);
    if settings.trash && missing == 0 {
        archive.trash()?;
    }
    Ok(End::Extracted {
        files: extracted.files,
        missing,
        folder,
    })
}

fn compress(
    sources: &[PathBuf],
    format: Format,
    order: &Order,
    settings: &Settings,
    control: &Control,
) -> Result<End, Error> {
    let recipe = Recipe {
        level: settings.level,
        skip: settings.skip(),
        ..Recipe::new(format)
    };
    let folder = form::beside(sources)
        .ok_or(std::io::ErrorKind::NotFound)
        .map_err(std::io::Error::from)?;
    // Without the extension, as the name of the archive that `own_target` puts beside.
    let named = folder.join(format!("{}{}", own_name(&order.name()), format.extension()));
    let target = form::own_target(&named, format);
    let made = fardo_archive::create(sources, &target, &recipe, false, control)?;
    Ok(End::Compressed {
        path: made.paths.into_iter().next().unwrap_or(target),
        size: made.size,
        original_size: made.original_size,
        missing: made.skipped.len(),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;

    use super::*;

    fn go(order: &Order) -> Result<End, Error> {
        let (answers, settings) = (Answers::default(), Settings::default());
        run(order, &answers, &settings, &Control::new(), &|_| {
            Answer::Cancel
        })
    }

    #[test]
    fn compresses_beside_and_extracts_in_its_own_folder() {
        let root = tempfile::tempdir().unwrap();
        let sources = ["a.txt", "b.txt"]
            .map(|name| root.path().join(name))
            .to_vec();
        for source in &sources {
            fs::write(source, "hello").unwrap();
        }
        let format = Format::Zip;
        let order = Order::Compress { sources, format };
        let name = name_of(root.path());
        // A temporary folder can start with a dot.
        let zip = root.path().join(order.name());
        assert_eq!(order.name(), format!("{name}.zip"));
        let End::Compressed { path, missing, .. } = go(&order).unwrap() else {
            panic!("it is not an archive");
        };
        assert_eq!((&path, missing), (&zip, 0));
        // The second one takes another name.
        let End::Compressed { path: other, .. } = go(&order).unwrap() else {
            panic!("it is not an archive");
        };
        assert_ne!(other, zip);

        let order = Order::Extract {
            archive: zip,
            into: None,
        };
        let end = go(&order).unwrap();
        let folder = root.path().join(own_name(&format!("{name}.zip")));
        assert_eq!(fs::read(folder.join("a.txt")).unwrap(), b"hello");
        let expected = End::Extracted {
            files: 2,
            missing: 0,
            folder,
        };
        assert_eq!(end, expected);
    }
}
