# Windows packaging

| File | Purpose |
| --- | --- |
| `fardo.iss` | Inno Setup installer, for the current user, without administrator rights |
| `console.manifest`, `merge-manifest.ps1` | keep a double click from opening a console window |

`fardo.exe` is a console binary, so a terminal waits for `fardo --help` and reads its exit code.
`merge-manifest.ps1` runs after the release build and before packaging.

## Opening files

The installer adds Fardo to the "Open with" list and to the default apps of Windows, for the
archives, and never makes itself the default: only the person can, in the settings of Windows.

The option of the menus of the Explorer adds:

- "Extract here" for the archives.
- "Compress with Fardo" for one file or one folder. Windows starts the program once for each selected
  one, so it is not shown for several.
- "Fardo" in "Send to", which gives every selected file to one window.

On Windows 11 the first two are in "Show more options".

## Testing it

On Windows, with Inno Setup 6:

```powershell
cargo build --release
powershell -File packaging\windows\merge-manifest.ps1 target\release\fardo.exe
ISCC.exe /DAppVersion=0.1.0 /DSourceExe=%CD%\target\release\fardo.exe packaging\windows\fardo.iss
```
