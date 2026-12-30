# Linux packaging

| File | Purpose |
| --- | --- |
| `codes.tanis.fardo.desktop` | desktop entry |
| `servicemenus/` | "Extract here" and "Compress with Fardo" in the menus of Dolphin |
| `package.sh` | the release tarball: the binary, the desktop entry, the menus, the icons and the install script |
| `test-install.sh` | tests the install script, `site/install.sh`, against fake releases, without network |

Fardo has no deb, rpm, Arch package or AppImage: on any distribution the install script puts the
tarball under `~/.local`, and the in-app updater keeps it up to date.

KDE ignores the menus under a home that are not executable, so the install script makes them so.

The types of the desktop entry and of the menu are the ones of
`crates/fardo-app/src/state/associations.rs`. A test compares them.
