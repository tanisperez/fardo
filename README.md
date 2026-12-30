# Fardo

[![Latest release](https://img.shields.io/github/v/release/tanisperez/fardo)](https://github.com/tanisperez/fardo/releases/latest)
[![Build](https://img.shields.io/github/actions/workflow/status/tanisperez/fardo/build.yml?branch=main)](https://github.com/tanisperez/fardo/actions/workflows/build.yml)
[![License](https://img.shields.io/github/license/tanisperez/fardo)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20Windows-blue)

Fardo is a light, native archive manager for Linux and Windows, written in Rust. It opens, extracts,
makes and changes zip, 7z and tar archives, and extracts rar, iso, cab, deb and rpm. No accounts, no
telemetry.

[Website](https://fardo.tanis.codes) · [Documentation](https://fardo.tanis.codes/docs/) ·
[Download](https://fardo.tanis.codes/install.html)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/img/hero-dark.webp">
  <img alt="The Fardo window with the files of a zip: their size, what they take compressed and what is saved" src="site/img/hero-light.webp">
</picture>

## Features

- **See before extracting.** The files of an archive in a tree, with a search and a quick look at texts
  and images.
- **Take out what is needed.** Everything, or only what is selected. Several loose files get a folder of
  their own.
- **Change an archive.** Add, rename and remove files. Nothing changes until it is saved.
- **Passwords.** AES-256 in zip and 7z, and 7z can hide the names too.
- **Careful with strangers.** Files that try to land out of the chosen folder stay in the archive, and one
  that would fill the disk asks first.
- **From the file manager.** Extract here and compress, in the menus of Dolphin and of the Explorer.

## Install

**Linux** (x86_64), on any distribution, for the current user:

```sh
curl -fsSL https://fardo.tanis.codes/install.sh | bash
```

**Windows** 10 and 11: the installer or the portable zip of the
[latest release](https://github.com/tanisperez/fardo/releases/latest). The installer needs no
administrator.

## Building from source

It needs the stable version of Rust, a C compiler and, on Linux, the development packages of
fontconfig, freetype, Wayland, xkbcommon, X11 and Vulkan (the list is in
`.github/workflows/build.yml`).

```
make run ARGS=photos.zip
make install   # optimized build, installed under ~/.local
```

`fardo --help` lists the command line.

## Documentation

- [User documentation](https://fardo.tanis.codes/docs/)
- [Architecture](docs/architecture.md)
- [Design system](docs/design-system.md)
- [Translations](docs/i18n.md)
- [Releasing](docs/releasing.md)

## Built with

[Rust](https://www.rust-lang.org), [gpui-kit](https://crates.io/crates/gpui-kit) and
[telaio](https://github.com/tanisperez/telaio), the design system shared with its sibling apps.

## License

[Apache 2.0](LICENSE). The licenses of what it includes are in [NOTICE](NOTICE).
