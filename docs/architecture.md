# Architecture

Fardo is a Cargo workspace. Only `fardo-app` knows about windows: the other crates have no gpui and are
tested without one.

```
fardo-app        window, views and state
 ├─ fardo-cli      command line: --help, --version, what to open, extract or compress
 ├─ fardo-archive  the formats: reads, extracts, tests, makes and changes archives
 └─ fardo-core     the tree of an archive, its changes, formats, levels and safe paths (no IO)
```

`telaio-ui` gives the design system and the common components, and `telaio-app` the application shell
(language, logs, window).

## The window

`AppView` (`views/root.rs`) holds the state of the window. Its `Screen` is empty, opening, asking for a
password, an archive, or a new one. Every other module of `views/` adds one part of it. The state without
views lives in `state/` and is unit tested: `session.rs` is an open archive with what is selected,
unfolded and searched.

`SmallView` (`views/small.rs`) is the other window, the one of the file managers: a row for each archive.

## Opening an archive

1. The user opens `photos.zip`. `fardo_archive::Archive::open` looks at its first bytes (`detect.rs`): the
   name only decides what the bytes cannot say.
2. The reader of its format (`read/`) gives a `Listing`: one `Entry` for each file, without extracting any.
3. `ArchiveTree` (`fardo-core/src/tree.rs`) puts them in folders. A path that tries to leave the
   destination is marked as blocked.
4. The table draws only the rows on screen.

A compressed tar has no index: the whole file is read once to list it, with its progress.

## Tasks

Everything long is a function of `fardo-archive` that runs on another thread with a `Control`: the
window reads the progress from it, pauses it and stops it. A question, like a file that already exists,
goes from the thread to the window through a channel (`views/jobs.rs`) and the thread waits.

The LZMA encoders work with several threads and read far ahead. The progress leaves out what they have
taken and not compressed yet, or it would be at the end long before the work.

## Extracting safely

An archive comes from a stranger (`extract.rs`):

- **Paths.** `../../.bashrc`, `/etc/passwd` and `C:\` never leave the chosen folder: those files are
  shown as blocked and stay in the archive.
- **Links.** They are made at the end, when nothing can be written through them, and only the ones that
  stay inside.
- **Size.** An archive that would take 100 times its size and more than 1 GB asks first. Without room on
  the disk nothing starts.
- **Damage.** Each file is compared with its checksum. A damaged one is deleted and the rest comes out.

## Changing an archive

1. The user adds `notes.txt` to `photos.zip` and deletes `old.jpg`. The tree notes both, and the file on
   the disk is the same.
2. Saving turns the tree into a `Plan` (`fardo-core/src/tree.rs`).
3. `modify.rs` writes the new archive beside the old one, with another name. A zip copies the files that
   stay as they are, compressed. A 7z compresses again only the blocks that lose a file. A compressed tar
   is compressed again whole.
4. The new archive takes the name of the old one. If something fails before, the old one is untouched.

If the archive changed on the disk since it was opened, nothing is saved.

## A task that is killed

A task that stops or fails deletes what it left half done. One that is killed cannot, so
`unfinished.rs` does it later. For example, with a process that dies while it writes `photos.zip`:

1. `.photos.zip.001.fardo-part` stays on the disk. While the process lived it kept the file locked, and
   the system dropped the lock when it died.
2. The next time something is written in that folder or extracted to it, Fardo looks for those names. It
   deletes the ones it can lock and nobody has written for a minute.
3. The ones of other folders stay, and never go into a new archive.

A disk of the network without locks keeps them: there is no way to know whether another computer is using
them.

## Files that leave to be opened

Opening or copying a file extracts it to a private folder of the cache (`state/scratch.rs`). If another
program changes it, Fardo notices when its window comes back and offers to put it in the archive. Those
folders are deleted a day later, when Fardo starts.

## The updater

`state/update.rs` holds who Fardo is for `telaio-update`, and `views/update.rs` puts its button in the
title bar. It exists only in the builds of the releases (`FARDO_UPDATER=github`).

## Files Fardo writes

| File | Where | What |
| --- | --- | --- |
| `settings.toml` | config folder (`~/.config/fardo`, `%APPDATA%\fardo`) | every setting |
| `recents.toml` | config folder | the last archives, and the last folders used to extract and to compress |
| `window.toml` | config folder | the size of the window and whether it was maximized |
| `open/` | cache folder (`~/.cache/fardo`, `%LOCALAPPDATA%\fardo`) | the files that were opened from an archive |
| `.NAME.001.fardo-part` | beside the archive | the archive that is being written |
| `.NAME.fardo-part` | beside the file | the extracted file that will take the place of another one |
| `.NAME.fardo-work1/` | beside the new archive | the files of an archive that is being converted |
| `fardo.log` | `~/.local/state/fardo`, `%LOCALAPPDATA%\Fardo\logs` | the log, rotated at 5 MB, 10 files |
