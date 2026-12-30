# AGENTS.md

Guidance for AI agents working on Fardo.

The rules shared by every Rust desktop app are imported below. This file only adds what is specific
to Fardo, and wins where the two differ.

@~/.claude/rust/RULES.md

## Project

Fardo opens, extracts, makes and changes archives (zip, 7z, tar, rar and others) on **Linux and
Windows** (not macOS), written in Rust with `gpui-kit` and telaio.

The design is an Artifact: https://claude.ai/artifact/DEgeEVcX5r3XxxrfS8CY6z. Its owner edits it: read
the live page before changing it or writing UI, never a local copy.

## Decisions taken (2026-12-30)

- Name **Fardo**, binary and package `fardo`, app id `codes.tanis.fardo`, prefix `FARDO_`.
- One window for each archive, without tabs.
- **An archive can be changed, and nothing changes in it until it is saved.** The new archive is written
  beside the old one, which stays untouched until the new one is whole.
- Makes and extracts zip, 7z and tar (alone, gz, xz, zst and bz2). Only extracts rar, iso, cab, deb, rpm
  and single compressed files. The rar format is closed: only its own program can make one.
- Passwords are AES-256, in zip and 7z. The weak encryption of old zips can be read, and is never written.
- What comes out never leaves the chosen folder, whatever the archive says. A program inside an archive
  is never started from Fardo.
- The file managers use the small window: `--extract-here`, `--extract-to` and `--as`.
- **Graphite** is the default theme. The icon is a bale tied with a rope on a berry tile.
- English, Spanish, Galician and Italian.
- `gpui-kit` stays at the version telaio pins. `cargo tree -d --depth 0 | grep gpui` prints nothing.
- Website: https://fardo.tanis.codes, from Hex's: `site/`, in English, with the berry of the icon as its
  accent. It serves `install.sh`.
- Only a tarball with the install script on Linux, and the installer and the portable zip on Windows.
- No installer makes Fardo the default application of anything.

## Architecture

See `docs/architecture.md`. In short: `fardo-core` (no IO), `fardo-archive` (the formats, no gpui),
`fardo-cli`, and `fardo-app` with `state/` and `views/`.

## Rules

- **Everything an archive says is hostile**: names, sizes, links and counts. A path goes through
  `fardo_core::path`, a size never reserves memory by itself, and the links are made at the end.
- Nothing blocks the window: `fardo-archive` runs in the background, with a `Control` that follows it,
  pauses it and stops it. A task that stops deletes what it left half done.
- `render` never touches the disk, and only the rows on screen are drawn.
- An idle window does no work.
- The names, the paths, the passwords and the content of the archives never go to the log.
- The title bar passes `on_close_window`: without it the X of Linux closes and asks nothing.

## Dependencies to watch

They read files made by a stranger. Before each release: `cargo audit`, and the advisories of their
repositories.

| Crate | What it reads |
| --- | --- |
| `zip` | zip |
| `sevenz-rust2`, `lzma-rust2` | 7z, xz |
| `rars` | rar, with its own decompressor |
| `tar`, `flate2`, `zstd` (C), `bzip2` | tar and its compressions |
| `cab`, `hadris-iso` | cab and iso |

The deb and rpm files are read by `fardo-archive` itself (`read/deb.rs`, `read/rpm.rs`).

## Testing

- `FARDO_LOG=debug` raises the level of the log, which is in `~/.local/state/fardo/`.
- `FARDO_OPEN` starts in a part of the app: `options`, `shortcuts`, or `settings-appearance`, `-extract`,
  `-compress`, `-formats`, `-shortcuts` and `-about`.
- `FARDO_REQUIRE_TOOLS=1` makes a test fail when the program it compares with is not installed (`7z`,
  `unrar`, `bsdtar`, `xorriso`, `cabextract`). The CI sets it on Linux.
- An app under test runs with its own `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME` and
  `XDG_DATA_HOME`.
- The rar files of the tests come from `rars` (`crates/fardo-archive/tests/data/README.md`): nothing
  here can write one.
- A change the user sees updates `site/docs-src/pages/` in the same commit, and `make docs` passes.
- `packaging/linux/test-install.sh` tests the install script without network.

## Commands

`make` lists them. Before a task is done: `make format`, `make lint` and `make test`.
