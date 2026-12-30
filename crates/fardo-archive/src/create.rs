//! Making an archive with files of the disk.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fardo_core::{Format, Level};

use crate::control::Measure;
use crate::error::{Error, Result};
use crate::extract::{self, Answer, Extraction, OnConflict};
use crate::parts::{PartsWriter, find_parts, part_path};
use crate::source::{DiskItem, Skip, scan};
use crate::{Archive, Control, codec, write};

/// How a new archive is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    /// One of [`Format::CREATABLE`].
    pub format: Format,
    /// How hard it is compressed. A TAR alone does not look at it.
    pub level: Level,
    /// Its password, for the formats that have one.
    pub password: Option<String>,
    /// Whether the password hides the names too, for the formats that can.
    pub hide_names: bool,
    /// The size of each part when it is split.
    pub part_size: Option<u64>,
    /// What is left out of the folders.
    pub skip: Skip,
}

impl Recipe {
    /// The usual way of making an archive of a format.
    pub fn new(format: Format) -> Self {
        Self {
            format,
            level: Level::default(),
            password: None,
            hide_names: false,
            part_size: None,
            skip: Skip::default(),
        }
    }
}

/// An archive that was written.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Created {
    /// Its files: more than one when it is split.
    pub paths: Vec<PathBuf>,
    /// What they take.
    pub size: u64,
    /// How many files went in.
    pub files: usize,
    /// What those files take out of the archive.
    pub original_size: u64,
    /// What could not be read, and is not in the archive.
    pub skipped: Vec<PathBuf>,
}

/// Compresses some files and folders. With `replace`, it takes the place of what is in `target`.
/// Nothing is left on the disk when it is cancelled or it fails.
pub fn create(
    sources: &[PathBuf],
    target: &Path,
    recipe: &Recipe,
    replace: bool,
    control: &Control,
) -> Result<Created> {
    let password = recipe.password.as_deref().filter(|word| !word.is_empty());
    if !recipe.format.can_create() || (password.is_some() && !recipe.format.can_encrypt()) {
        return Err(Error::Unsupported(
            "making this kind of archive".to_string(),
        ));
    }
    // An old one in the same place does not go into the new one.
    let mut except = vec![target.to_path_buf()];
    except.extend(find_parts(&part_path(target, 1)).unwrap_or_default());
    let except: Vec<&Path> = except.iter().map(PathBuf::as_path).collect();
    let mut scanned = scan(sources, &except, recipe.skip, control)?;
    let mut created = Created {
        files: scanned.files(),
        original_size: scanned.size(),
        skipped: std::mem::take(&mut scanned.skipped),
        ..Created::default()
    };
    control.start(Measure::Files, created.original_size);

    let output = PartsWriter::create(target, recipe.part_size)?;
    let output = match recipe.format {
        Format::Zip => {
            let mut writer = zip::ZipWriter::new(output);
            write::zip::add(&mut writer, &scanned.items, recipe.level, password, control)
                .and_then(|()| writer.finish().map_err(crate::read::zip::error))
        }
        Format::SevenZ => {
            write::sevenz::writer(output, recipe.level, password, control).and_then(|mut writer| {
                writer.set_encrypt_header(recipe.hide_names);
                write::sevenz::add(&mut writer, &scanned.items, control)?;
                Ok(writer.finish()?)
            })
        }
        Format::Tar(filter) => codec::Encoder::new(filter, recipe.level, control, output)
            .map_err(Error::from)
            .and_then(|encoder| {
                let mut builder = tar::Builder::new(encoder);
                write::tar::add(&mut builder, &scanned.items, control)?;
                Ok(builder.into_inner()?.finish()?)
            }),
        _ => {
            return Err(Error::Unsupported(
                "making this kind of archive".to_string(),
            ));
        }
    };
    let output = output.map_err(|error| control.blame(error))?;
    control.check()?;
    created.size = output.len();
    created.paths = output.keep(replace)?;
    Ok(created)
}

/// Makes another archive with the content of one, for the formats that cannot be changed.
/// The entries that could not be read, or that try to leave the folder, are not in it.
pub fn convert(
    archive: &Archive,
    target: &Path,
    recipe: &Recipe,
    replace: bool,
    control: &Control,
) -> Result<(Created, Vec<extract::Failed>)> {
    let folder = WorkFolder::beside(target)?;
    let targets = crate::every_target(&archive.listing().entries);
    let extracted = extract::extract(
        archive,
        Extraction {
            targets: &targets,
            folder: &folder.0,
            on_conflict: OnConflict::Replace,
            keep_attributes: true,
            ask: &|_| Answer::Cancel,
        },
        control,
    )?;
    let sources = crate::source::children(&folder.0)?;
    // Everything that was in the archive goes on.
    let recipe = Recipe {
        skip: Skip::default(),
        ..recipe.clone()
    };
    let created = create(&sources, target, &recipe, replace, control)?;
    Ok((created, extracted.failed))
}

/// A folder that goes away with everything it has.
struct WorkFolder(PathBuf);

impl WorkFolder {
    /// In the same disk as the archive: the temporary one can be small, or be memory.
    fn beside(target: &Path) -> io::Result<Self> {
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let wanted = format!(".{name}.fardo-work");
        let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
        for number in 1..100 {
            let path = target.with_file_name(format!("{wanted}{number}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = error,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The bytes of a file of the disk, that is opened when they are needed: an archive can have
/// more files than a program can open at once. It never gives more than what the file had when it
/// was found.
pub(crate) struct DiskReader {
    path: PathBuf,
    shown: String,
    file: Option<std::fs::File>,
    left: u64,
    /// Fail when the file is shorter now, for the formats that write the size before.
    exact: bool,
    control: Control,
}

impl DiskReader {
    pub(crate) fn new(item: &DiskItem, exact: bool, control: &Control) -> Self {
        Self {
            path: item.source.clone().unwrap_or_default(),
            shown: item.path.clone(),
            file: None,
            left: item.size,
            exact,
            control: control.clone(),
        }
    }

    fn fill(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let file = match &mut self.file {
            Some(file) => file,
            None => {
                self.control.at_path(&self.shown);
                self.file.insert(std::fs::File::open(&self.path)?)
            }
        };
        let wanted = usize::try_from(self.left).unwrap_or(usize::MAX);
        let wanted = wanted.min(buf.len());
        let read = file.read(&mut buf[..wanted])?;
        if read == 0 && self.exact && wanted > 0 {
            return Err(io::Error::other("the file is shorter now"));
        }
        Ok(read)
    }
}

impl Read for DiskReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 || buf.is_empty() {
            return Ok(0);
        }
        match self.fill(buf) {
            Ok(read) => {
                self.left -= read as u64;
                self.control.files(read)?;
                Ok(read)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Err(error),
            Err(error) => Err(Unreadable::error(&self.path, &error)),
        }
    }
}

/// Goes through the libraries inside of an [`io::Error`], to know that what failed was a file of
/// the disk and not the archive.
#[derive(Debug, Clone)]
pub(crate) struct Unreadable {
    pub path: Arc<Path>,
    reason: Arc<str>,
}

impl Unreadable {
    fn error(path: &Path, reason: &io::Error) -> io::Error {
        io::Error::other(Self {
            path: path.into(),
            reason: reason.to_string().into(),
        })
    }
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a file cannot be read: {}", self.reason)
    }
}

impl std::error::Error for Unreadable {}

/// Copies a file of the disk into an archive.
pub(crate) fn copy(mut input: DiskReader, output: &mut (impl Write + ?Sized)) -> Result<()> {
    let mut block = vec![0; 128 * 1024];
    loop {
        match input.read(&mut block) {
            Ok(0) => return Ok(()),
            Ok(read) => output.write_all(&block[..read])?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
}
