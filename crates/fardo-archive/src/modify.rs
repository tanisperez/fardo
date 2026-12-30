//! Writing the changes of an archive.
//!
//! The new archive is written beside the old one, that is not touched until the new one is whole.
//! What did not change is copied as it is, compressed, when the format lets it.

use std::io::{BufReader, Read, Write};
use std::path::PathBuf;

use fardo_core::{EntryChange, EntryKind, Format, Level, Listing, Plan, path};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, BlockDecoder, Password, SourceReader};
use tar::{Builder, EntryType, Header};

use crate::control::{Counted, Measure};
use crate::error::{Error, Result};
use crate::parts::{PartsReader, PartsWriter};
use crate::source::DiskItem;
use crate::{Archive, Control, Created, codec, read, write};

/// Writes the changes of an archive in its place. The archive has to be opened again after it.
pub fn modify(archive: &Archive, plan: &Plan, level: Level, control: &Control) -> Result<Created> {
    archive.check_current()?;
    let listing = archive.listing();
    if !archive.can_modify() || plan.entries.len() != listing.entries.len() {
        return Err(Error::Unsupported("changing this archive".to_string()));
    }
    let is_encrypted = listing.is_encrypted() || listing.hides_names;
    if is_encrypted && archive.password().is_none() {
        return Err(Error::PasswordNeeded);
    }
    let password = archive.password().filter(|_| is_encrypted);
    let (items, skipped) = new_items(plan)?;

    // A link of the disk stays a link: what changes is what it points to.
    let target = archive.path().canonicalize()?;
    let output = PartsWriter::create(&target, None)?;
    output.copy_permissions(&target)?;
    let new_size: u64 = items.iter().map(|item| item.size).sum();
    control.start(Measure::Files, listing.archive_size + new_size);
    let job = Job {
        archive,
        listing,
        plan,
        items: &items,
        level,
        password,
        control,
    };
    let output = match listing.format {
        Format::Zip => job.zip(output),
        Format::SevenZ => job.sevenz(output),
        Format::Tar(filter) => job.tar(filter, output),
        _ => return Err(Error::Unsupported("changing this archive".to_string())),
    };
    let output = output.map_err(|error| control.blame(error))?;
    control.check()?;
    // Somebody else could have changed it in the meantime.
    archive.check_current()?;
    Ok(Created {
        size: output.len(),
        paths: output.keep(true)?,
        files: items.len(),
        original_size: new_size,
        skipped,
    })
}

/// What comes from the disk: the files that are new and the ones that were changed outside.
fn new_items(plan: &Plan) -> Result<(Vec<DiskItem>, Vec<PathBuf>)> {
    let replaced = plan.entries.iter().filter_map(|change| match change {
        EntryChange::Replace { path, source } => Some((path, Some(source))),
        _ => None,
    });
    let added = plan
        .additions
        .iter()
        .map(|addition| (&addition.path, addition.source.as_ref()));
    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for (path, source) in replaced.chain(added) {
        let Some(source) = source else {
            items.push(DiskItem::folder(path.clone()));
            continue;
        };
        match DiskItem::look(path.clone(), source) {
            Ok(Some(item)) => items.push(item),
            // Losing it in silence would lose the only copy that somebody thinks is safe.
            Err(_) => return Err(Error::unreadable(source)),
            Ok(None) => skipped.push(source.clone()),
        }
    }
    Ok((items, skipped))
}

struct Job<'a> {
    archive: &'a Archive,
    listing: &'a Listing,
    plan: &'a Plan,
    items: &'a [DiskItem],
    level: Level,
    password: Option<&'a str>,
    control: &'a Control,
}

impl Job<'_> {
    /// The path an entry has at the end, or `None` when it is not copied.
    fn new_path(&self, index: usize) -> Option<&str> {
        match self.plan.entries.get(index)? {
            EntryChange::Keep => Some(&self.listing.entries[index].path),
            EntryChange::Rename(path) => Some(path),
            EntryChange::Remove | EntryChange::Replace { .. } => None,
        }
    }

    fn input(&self) -> Result<Counted<PartsReader>> {
        Ok(Counted::files(self.archive.source().input()?, self.control))
    }

    fn zip(&self, output: PartsWriter) -> Result<PartsWriter> {
        use read::zip::error;
        let input = BufReader::with_capacity(1 << 16, self.input()?);
        let mut old = zip::ZipArchive::new(input).map_err(error)?;
        let mut writer = zip::ZipWriter::new(output);
        writer
            .set_raw_comment(old.comment().into())
            .map_err(error)?;
        for (index, change) in self.plan.entries.iter().enumerate() {
            self.control.check()?;
            match change {
                EntryChange::Keep => {
                    let file = old.by_index_raw(index).map_err(error)?;
                    writer.raw_copy_file(file).map_err(error)?;
                }
                EntryChange::Rename(path) => {
                    let file = old.by_index_raw(index).map_err(error)?;
                    let path = match self.listing.entries[index].kind {
                        EntryKind::Folder => format!("{}/", path.trim_end_matches('/')),
                        _ => path.clone(),
                    };
                    writer.raw_copy_file_rename(file, path).map_err(error)?;
                }
                EntryChange::Remove | EntryChange::Replace { .. } => {}
            }
        }
        write::zip::add(
            &mut writer,
            self.items,
            self.level,
            self.password,
            self.control,
        )?;
        writer.finish().map_err(error)
    }

    fn sevenz(&self, output: PartsWriter) -> Result<PartsWriter> {
        use read::sevenz::error;
        let mut input = BufReader::with_capacity(1 << 16, self.input()?);
        let password = self.password.map_or_else(Password::empty, Password::new);
        let old = sevenz_rust2::Archive::read(&mut input, &password).map_err(error)?;
        let mut writer = write::sevenz::writer(output, self.level, self.password, self.control)?;
        writer.set_encrypt_header(self.listing.hides_names);

        let mut blocks: Vec<Vec<usize>> = vec![Vec::new(); old.blocks.len()];
        for (index, file) in old.files.iter().enumerate() {
            let block = old
                .stream_map
                .file_block_index
                .get(index)
                .copied()
                .flatten();
            match block.and_then(|block| blocks.get_mut(block)) {
                Some(block) if file.has_stream => block.push(index),
                _ => {
                    if let Some(path) = self.new_path(index) {
                        let entry = renamed(file, path);
                        writer
                            .push_archive_entry(entry, None::<&[u8]>)
                            .map_err(error)?;
                    }
                }
            }
        }
        for (block, files) in blocks.iter().enumerate() {
            self.control.check()?;
            let kept: Vec<(usize, &str)> = files
                .iter()
                .filter_map(|index| Some((*index, self.new_path(*index)?)))
                .collect();
            if kept.is_empty() {
                continue;
            }
            if kept.len() == files.len() {
                let mut paths = kept.iter().map(|(_, path)| (*path).to_string());
                writer
                    .push_raw_block(&old, block, &mut input, |file| {
                        paths.next().unwrap_or_else(|| file.name.clone())
                    })
                    .map_err(error)?;
            } else {
                self.repack(&old, block, &kept, &password, &mut writer)?;
            }
        }
        write::sevenz::add(&mut writer, self.items, self.control)?;
        Ok(writer.finish()?)
    }

    /// Compresses again a block that loses some of its files: they were one stream.
    fn repack(
        &self,
        old: &sevenz_rust2::Archive,
        block: usize,
        kept: &[(usize, &str)],
        password: &Password,
        writer: &mut ArchiveWriter<PartsWriter>,
    ) -> Result<()> {
        use read::sevenz::error;
        let mut input = BufReader::with_capacity(1 << 16, self.input()?);
        let (reader, mut pipe) = std::io::pipe()?;
        std::thread::scope(|scope| {
            // One side takes the bytes out, and the other one compresses them.
            let decoding = scope.spawn(move || {
                let first = old.stream_map.block_first_file_index[block];
                let decoder = BlockDecoder::new(codec::threads(), block, old, password, &mut input);
                let mut at = first;
                decoder
                    .for_each_entries(&mut |_, file| {
                        let index = at;
                        at += 1;
                        if kept.iter().any(|(kept, _)| *kept == index) {
                            std::io::copy(file, &mut pipe)?;
                        } else {
                            std::io::copy(file, &mut std::io::sink())?;
                        }
                        Ok(true)
                    })
                    .map(drop)
            });
            let encoded = push_kept(writer, old, kept, reader, self.control);
            // When compressing fails the pipe closes, and that is not what went wrong.
            let decoded = decoding
                .join()
                .map_err(|_| Error::Damaged("the block cannot be read".to_string()))?;
            encoded?;
            decoded.map_err(error)
        })
    }

    fn tar(&self, filter: Option<fardo_core::Filter>, output: PartsWriter) -> Result<PartsWriter> {
        self.check_hard_links()?;
        let encoder = codec::Encoder::new(filter, self.level, self.control, output)?;
        let mut builder = Builder::new(encoder);
        let mut old = tar::Archive::new(codec::decoder(filter, self.input()?)?);
        let mut index = 0;
        for file in old.entries()? {
            self.control.check()?;
            let mut file = file.map_err(Error::from)?;
            let path = file.path_bytes().into_owned();
            if read::tar::kind(file.header(), &path).is_none() {
                // Not shown, but it stays.
                copy_tar_entry(&mut builder, &mut file, None, None)?;
                continue;
            }
            let Some(kept) = self.new_path(index) else {
                index += 1;
                continue;
            };
            let entry = &self.listing.entries[index];
            let new_path = (kept != entry.path).then(|| match entry.kind {
                EntryKind::Folder => format!("{}/", kept.trim_end_matches('/')),
                _ => kept.to_string(),
            });
            let new_link = match &entry.kind {
                EntryKind::HardLink(target) => {
                    self.entry_at(target)
                        .and_then(|index| match &self.plan.entries[index] {
                            EntryChange::Rename(path) | EntryChange::Replace { path, .. } => {
                                Some(path.clone())
                            }
                            _ => None,
                        })
                }
                _ => None,
            };
            copy_tar_entry(&mut builder, &mut file, new_path, new_link)?;
            index += 1;
        }
        if index != self.listing.entries.len() {
            return Err(Error::Changed);
        }
        write::tar::add(&mut builder, self.items, self.control)?;
        Ok(builder.into_inner()?.finish()?)
    }

    fn entry_at(&self, target: &str) -> Option<usize> {
        let target = path::split(target).ok()?;
        self.listing
            .entries
            .iter()
            .position(|entry| path::split(&entry.path).is_ok_and(|path| path == target))
    }

    /// A hard link has no bytes: they are in the file it repeats, that has to stay.
    fn check_hard_links(&self) -> Result<()> {
        for (index, entry) in self.listing.entries.iter().enumerate() {
            let EntryKind::HardLink(target) = &entry.kind else {
                continue;
            };
            let original = self.entry_at(target).map(|at| &self.plan.entries[at]);
            if self.new_path(index).is_some() && original == Some(&EntryChange::Remove) {
                return Err(Error::Unsupported(
                    "removing a file that another one of the archive repeats".to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// Compresses the files of a block that stay, whose bytes come one after another. The pipe is
/// closed at the end, whatever happened.
fn push_kept(
    writer: &mut ArchiveWriter<PartsWriter>,
    old: &sevenz_rust2::Archive,
    kept: &[(usize, &str)],
    pipe: std::io::PipeReader,
    control: &Control,
) -> Result<()> {
    let entries = kept
        .iter()
        .map(|(index, path)| renamed(&old.files[*index], path))
        .collect();
    let readers = kept
        .iter()
        .map(|(index, _)| {
            let file = (&pipe).take(old.files[*index].size);
            SourceReader::new(write::sevenz::Fed(file, control.clone()))
        })
        .collect();
    writer
        .push_archive_entries(entries, readers)
        .map(drop)
        .map_err(read::sevenz::error)
}

fn renamed(file: &ArchiveEntry, path: &str) -> ArchiveEntry {
    ArchiveEntry {
        name: path.to_string(),
        ..file.clone()
    }
}

/// Copies an entry with everything its header says. The names that do not fit in the header go
/// before it, as GNU does.
fn copy_tar_entry<W: Write, R: Read>(
    builder: &mut Builder<W>,
    file: &mut tar::Entry<'_, R>,
    path: Option<String>,
    link: Option<String>,
) -> Result<()> {
    let extensions: Vec<(String, Vec<u8>)> = file
        .pax_extensions()?
        .into_iter()
        .flatten()
        .filter_map(|extension| {
            let extension = extension.ok()?;
            let key = extension.key().ok()?;
            // These three are written again below.
            (!matches!(key, "path" | "linkpath" | "size"))
                .then(|| (key.to_string(), extension.value_bytes().to_vec()))
        })
        .collect();
    let mut header = file.header().clone();
    let path = path.map_or_else(|| file.path_bytes().into_owned(), String::into_bytes);
    let link = match link {
        Some(link) => Some(link.into_bytes()),
        None => file.link_name_bytes().map(|link| link.into_owned()),
    };
    if header.entry_type() == EntryType::GNUSparse {
        // Its holes are zeros from here on.
        header.set_entry_type(EntryType::Regular);
        header.as_mut_bytes()[386..500].fill(0);
    }
    header.set_size(file.size());
    if !extensions.is_empty() {
        builder.append_pax_extensions(
            extensions
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_slice())),
        )?;
    }
    if header.path_bytes() != path.as_slice() {
        if let Some(header) = header.as_ustar_mut() {
            header.prefix.fill(0);
        }
        set_name(
            builder,
            &mut header.as_old_mut().name,
            &path,
            EntryType::GNULongName,
        )?;
    }
    if let Some(link) = link
        && header.link_name_bytes().as_deref() != Some(link.as_slice())
    {
        set_name(
            builder,
            &mut header.as_old_mut().linkname,
            &link,
            EntryType::GNULongLink,
        )?;
    }
    header.set_cksum();
    builder.append(&header, file)?;
    Ok(())
}

fn set_name<W: Write>(
    builder: &mut Builder<W>,
    field: &mut [u8; 100],
    name: &[u8],
    long: EntryType,
) -> Result<()> {
    field.fill(0);
    let fits = name.len().min(field.len());
    field[..fits].copy_from_slice(&name[..fits]);
    if name.len() > field.len() {
        let mut header = Header::new_gnu();
        header.as_old_mut().name[..13].copy_from_slice(b"././@LongLink");
        header.set_mode(0o644);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mtime(0);
        header.set_size(name.len() as u64 + 1);
        header.set_entry_type(long);
        header.set_cksum();
        builder.append(&header, name.chain(&[0u8][..]))?;
    }
    Ok(())
}
