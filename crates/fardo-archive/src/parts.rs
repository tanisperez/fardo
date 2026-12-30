//! An archive in one file or split in many: `copy.7z.001`, `copy.7z.002`...

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use fardo_core::format::strip_part_number;

use crate::error::{Error, Result};
use crate::unfinished;

/// The most parts an archive is split in: three digits.
pub const MAX_PARTS: u64 = 999;

/// The path of a part, from 1: `copy.7z.001`.
pub(crate) fn part_path(whole: &Path, number: usize) -> PathBuf {
    let mut name = whole.as_os_str().to_owned();
    name.push(format!(".{number:03}"));
    name.into()
}

/// The files of an archive that was split by bytes. Any part gives all of them.
pub(crate) fn find_parts(path: &Path) -> Result<Vec<PathBuf>> {
    let whole = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(strip_part_number);
    let Some(whole) = whole else {
        return Ok(vec![path.to_path_buf()]);
    };
    let whole = path.with_file_name(whole);
    let found: Vec<PathBuf> = (1..=MAX_PARTS as usize)
        .map(|number| part_path(&whole, number))
        .take_while(|part| part.exists())
        .collect();
    // The one that was opened has to be there: `.003` without `.002` is an archive with a hole.
    if !found.iter().any(|part| part == path) {
        let missing = part_path(&whole, found.len() + 1);
        let name = missing.file_name().unwrap_or_default();
        return Err(Error::MissingPart(name.to_string_lossy().into_owned()));
    }
    Ok(found)
}

/// Some files one after another, read as one.
#[derive(Debug)]
pub(crate) struct PartsReader {
    paths: Vec<PathBuf>,
    /// Each file and where it starts.
    files: Vec<(File, u64)>,
    len: u64,
    at: u64,
    /// The file whose own cursor is in `at`.
    current: Option<usize>,
}

impl PartsReader {
    pub(crate) fn open(paths: &[PathBuf]) -> Result<Self> {
        let mut files = Vec::with_capacity(paths.len());
        let mut len = 0;
        for path in paths {
            let file = File::open(path)?;
            let size = file.metadata()?.len();
            files.push((file, len));
            len += size;
        }
        Ok(Self {
            paths: paths.to_vec(),
            files,
            len,
            at: 0,
            current: None,
        })
    }

    /// Another reader of the same files, from the start.
    pub(crate) fn again(&self) -> Result<Self> {
        Self::open(&self.paths)
    }

    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    fn end_of(&self, index: usize) -> u64 {
        self.files.get(index + 1).map_or(self.len, |next| next.1)
    }
}

impl Read for PartsReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at < self.len {
            let index = match self.current {
                Some(index) => index,
                None => {
                    let index = self.files.partition_point(|(_, start)| *start <= self.at) - 1;
                    let (file, start) = &mut self.files[index];
                    file.seek(SeekFrom::Start(self.at - *start))?;
                    self.current = Some(index);
                    index
                }
            };
            let left = self.end_of(index) - self.at;
            if left == 0 {
                self.current = None;
                continue;
            }
            let wanted = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let read = self.files[index].0.read(&mut buf[..wanted])?;
            self.at += read as u64;
            return Ok(read);
        }
        Ok(0)
    }
}

impl Seek for PartsReader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        let at = at.ok_or(io::ErrorKind::InvalidInput)?;
        if at != self.at {
            self.at = at;
            self.current = None;
        }
        Ok(at)
    }
}

/// What a file is called until it is whole.
fn part_name(path: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(unfinished::PART);
    path.with_file_name(name)
}

/// Writes a new archive, in one file or split. Nothing has the name of the archive until
/// [`PartsWriter::keep`]; if that never happens, nothing is left on the disk.
#[derive(Debug)]
pub(crate) struct PartsWriter {
    target: PathBuf,
    part_size: Option<u64>,
    files: Vec<(File, PathBuf)>,
    at: u64,
    len: u64,
}

impl PartsWriter {
    /// What another one left in the same folder when it was killed is deleted.
    pub(crate) fn create(target: &Path, part_size: Option<u64>) -> Result<Self> {
        unfinished::clean(target.parent().unwrap_or(Path::new("")));
        let mut writer = Self {
            target: target.to_path_buf(),
            part_size: part_size.filter(|size| *size > 0),
            files: Vec::new(),
            at: 0,
            len: 0,
        };
        writer.add_part()?;
        Ok(writer)
    }

    fn add_part(&mut self) -> io::Result<()> {
        if self.files.len() as u64 >= MAX_PARTS {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the archive needs more than 999 parts",
            ));
        }
        let name = part_name(&part_path(&self.target, self.files.len() + 1));
        let _ = fs::remove_file(&name);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&name)?;
        unfinished::hold(&file);
        self.files.push((file, name));
        Ok(())
    }

    /// How much was written.
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    /// The same permissions as another file.
    pub(crate) fn copy_permissions(&self, of: &Path) -> io::Result<()> {
        let permissions = fs::metadata(of)?.permissions();
        if permissions.readonly() {
            // Whoever protected it does not want it changed.
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if cfg!(unix) {
            for (file, _) in &self.files {
                file.set_permissions(permissions.clone())?;
            }
        }
        Ok(())
    }

    /// Gives the files their names, and returns them. With `replace`, they take the place of the
    /// ones that are there.
    pub(crate) fn keep(mut self, replace: bool) -> Result<Vec<PathBuf>> {
        let names: Vec<PathBuf> = if self.files.len() == 1 {
            vec![self.target.clone()]
        } else {
            (1..=self.files.len())
                .map(|number| part_path(&self.target, number))
                .collect()
        };
        if !replace && names.iter().any(|name| name.symlink_metadata().is_ok()) {
            return Err(Error::Exists);
        }
        for (file, _) in &self.files {
            file.sync_all()?;
        }
        // Closed before the change of name: Windows needs it.
        let files = std::mem::take(&mut self.files);
        let mut waiting: Vec<PathBuf> = files.into_iter().map(|(_, path)| path).collect();
        for name in &names {
            if let Err(error) = fs::rename(waiting.remove(0), name) {
                for left in waiting {
                    let _ = fs::remove_file(left);
                }
                return Err(error.into());
            }
        }
        Ok(names)
    }
}

impl Drop for PartsWriter {
    fn drop(&mut self) {
        for (file, path) in self.files.drain(..) {
            drop(file);
            let _ = fs::remove_file(path);
        }
    }
}

impl Write for PartsWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (index, inside, room) = match self.part_size {
            Some(size) => {
                let inside = self.at % size;
                ((self.at / size) as usize, inside, size - inside)
            }
            None => (0, self.at, u64::MAX),
        };
        while index >= self.files.len() && !buf.is_empty() {
            self.add_part()?;
        }
        let Some((file, _)) = self.files.get_mut(index) else {
            return Ok(0);
        };
        let wanted = buf.len().min(usize::try_from(room).unwrap_or(usize::MAX));
        file.seek(SeekFrom::Start(inside))?;
        let written = file.write(&buf[..wanted])?;
        self.at += written as u64;
        self.len = self.len.max(self.at);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for PartsWriter {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn what_is_split_reads_as_one() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("copy.7z");
        let bytes: Vec<u8> = (0..100u8).collect();
        let mut writer = PartsWriter::create(&target, Some(30)).unwrap();
        writer.write_all(&bytes).unwrap();
        // Like the header of a 7Z, that is written at the end.
        writer.seek(SeekFrom::Start(28)).unwrap();
        writer.write_all(&[200, 201, 202, 203]).unwrap();
        let parts = writer.keep(false).unwrap();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], folder.path().join("copy.7z.001"));

        let found = find_parts(&parts[2]).unwrap();
        assert_eq!(found, parts);
        let mut reader = PartsReader::open(&found).unwrap();
        assert_eq!(reader.len(), 100);
        let mut read = Vec::new();
        reader.read_to_end(&mut read).unwrap();
        let mut expected = bytes;
        expected[28..32].copy_from_slice(&[200, 201, 202, 203]);
        assert_eq!(read, expected);
        reader.seek(SeekFrom::End(-41)).unwrap();
        let mut two = [0; 2];
        reader.read_exact(&mut two).unwrap();
        assert_eq!(two, [59, 60]);
    }

    #[test]
    fn a_hole_between_the_parts_is_said() {
        let folder = tempfile::tempdir().unwrap();
        for number in ["001", "003"] {
            fs::write(folder.path().join(format!("a.zip.{number}")), "x").unwrap();
        }
        let error = find_parts(&folder.path().join("a.zip.003")).unwrap_err();
        assert!(matches!(error, Error::MissingPart(name) if name == "a.zip.002"));
        assert_eq!(find_parts(Path::new("b.zip")).unwrap().len(), 1);
    }

    #[test]
    fn an_archive_that_is_not_finished_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("a.zip");
        let mut writer = PartsWriter::create(&target, None).unwrap();
        writer.write_all(b"half").unwrap();
        drop(writer);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);

        fs::write(&target, "mine").unwrap();
        let writer = PartsWriter::create(&target, None).unwrap();
        assert!(matches!(writer.keep(false), Err(Error::Exists)));
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
