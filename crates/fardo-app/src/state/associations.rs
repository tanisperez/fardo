//! Which archives open with Fardo. On Linux `xdg-mime` says it and changes it. On Windows only the
//! person can, in the settings of the system.

use fardo_core::{Filter, Format};

/// Whether Fardo can change them here.
pub const CAN_CHANGE: bool = cfg!(target_os = "linux");

/// A format of the table of the settings.
pub struct Group {
    pub format: Format,
    pub name: &'static str,
    pub extensions: &'static str,
    /// The types of the shared MIME database, the main one first.
    pub types: &'static [&'static str],
}

/// The formats, in the order of the table.
pub const GROUPS: &[Group] = &[
    Group {
        format: Format::Zip,
        name: "zip",
        extensions: ".zip",
        types: &["application/zip"],
    },
    Group {
        format: Format::SevenZ,
        name: "7z",
        extensions: ".7z",
        types: &["application/x-7z-compressed"],
    },
    Group {
        format: Format::Tar(Some(Filter::Gzip)),
        name: "tar.gz",
        extensions: ".tar.gz .tgz .gz",
        types: &["application/x-compressed-tar", "application/gzip"],
    },
    Group {
        format: Format::Tar(Some(Filter::Xz)),
        name: "tar.xz",
        extensions: ".tar.xz .txz .xz",
        types: &["application/x-xz-compressed-tar", "application/x-xz"],
    },
    Group {
        format: Format::Tar(Some(Filter::Zstd)),
        name: "tar.zst",
        extensions: ".tar.zst .zst",
        types: &["application/x-zstd-compressed-tar", "application/zstd"],
    },
    Group {
        format: Format::Tar(Some(Filter::Bzip2)),
        name: "tar.bz2",
        extensions: ".tar.bz2 .tbz .bz2",
        types: &["application/x-bzip2-compressed-tar", "application/x-bzip2"],
    },
    Group {
        format: Format::Tar(None),
        name: "tar",
        extensions: ".tar",
        types: &["application/x-tar"],
    },
    Group {
        format: Format::Rar,
        name: "rar",
        extensions: ".rar",
        types: &["application/vnd.rar"],
    },
    Group {
        format: Format::Iso,
        name: "iso",
        extensions: ".iso",
        types: &["application/vnd.efi.iso"],
    },
    Group {
        format: Format::Cab,
        name: "cab",
        extensions: ".cab",
        types: &["application/vnd.ms-cab-compressed"],
    },
    Group {
        format: Format::Deb,
        name: "deb",
        extensions: ".deb",
        types: &["application/vnd.debian.binary-package"],
    },
    Group {
        format: Format::Rpm,
        name: "rpm",
        extensions: ".rpm",
        types: &["application/x-rpm"],
    },
];

/// The formats that open with Fardo. Blocking.
pub fn current() -> Vec<Format> {
    let own = own_file();
    GROUPS
        .iter()
        .filter(|group| system::default_of(group.types[0]).as_deref() == Some(own.as_str()))
        .map(|group| group.format)
        .collect()
}

/// Opens a format with Fardo, or leaves it to the system. Blocking.
pub fn set(group: &Group, on: bool) {
    match on {
        true => system::set_default(&own_file(), group.types),
        false => system::forget(&own_file(), group.types),
    }
}

fn own_file() -> String {
    format!("{}.desktop", fardo_cli::IDENTITY.app_id)
}

/// Takes the choice of some types out of the text of `mimeapps.list`, when it is `own`.
#[cfg(any(target_os = "linux", test))]
fn without(text: &str, own: &str, types: &[&str]) -> String {
    let mut defaults = false;
    let mut kept = String::with_capacity(text.len());
    for line in text.lines() {
        if line.trim_start().starts_with('[') {
            defaults = line.trim() == "[Default Applications]";
        }
        let ours = defaults
            && line.split_once('=').is_some_and(|(kind, apps)| {
                types.contains(&kind.trim()) && apps.trim().trim_end_matches(';') == own
            });
        if !ours {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

#[cfg(target_os = "linux")]
mod system {
    use std::process::{Command, Stdio};

    fn xdg_mime(arguments: &[&str]) -> Option<String> {
        let output = Command::new("xdg-mime")
            .args(arguments)
            .stdin(Stdio::null())
            .output()
            .inspect_err(|error| log::warn!("xdg-mime does not run: {error}"))
            .ok()?;
        Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    pub fn default_of(kind: &str) -> Option<String> {
        xdg_mime(&["query", "default", kind])
    }

    pub fn set_default(own: &str, types: &[&str]) {
        let mut arguments = vec!["default", own];
        arguments.extend(types);
        xdg_mime(&arguments);
    }

    /// `xdg-mime` has no way back: the line goes out of the file where it writes.
    pub fn forget(own: &str, types: &[&str]) {
        let Some(path) = dirs::config_dir().map(|folder| folder.join("mimeapps.list")) else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return;
        };
        let kept = super::without(&text, own, types);
        if kept != text
            && let Err(error) = std::fs::write(&path, kept)
        {
            log::warn!("the associations could not be written: {error}");
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    pub fn default_of(_: &str) -> Option<String> {
        None
    }

    pub fn set_default(_: &str, _: &[&str]) {}

    pub fn forget(_: &str, _: &[&str]) {}
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    /// `xdg-mime` only takes the types that the desktop entry says.
    #[test]
    fn the_packages_say_the_same_types() {
        let every: String = GROUPS
            .iter()
            .flat_map(|group| group.types)
            .map(|kind| format!("{kind};"))
            .collect();
        let line = format!("MimeType={every}");
        let entry = include_str!("../../../../packaging/linux/codes.tanis.fardo.desktop");
        let menu = include_str!(
            "../../../../packaging/linux/servicemenus/codes.tanis.fardo.extract.desktop"
        );
        // By lines: Git may end them with CRLF on Windows.
        assert!(entry.lines().any(|found| found == line), "{line}");
        assert!(menu.lines().any(|found| found == line), "{line}");
        let installer = include_str!("../../../../packaging/windows/fardo.iss");
        for extension in GROUPS.iter().flat_map(|group| group.extensions.split(' ')) {
            let last = extension.rsplit('.').next().unwrap_or_default();
            assert!(installer.contains(&format!("] \"{last}\"")), "{extension}");
        }
    }

    #[test]
    fn only_its_own_lines_go() {
        let text = "[Added Associations]\napplication/zip=codes.tanis.fardo.desktop;\n\
                    [Default Applications]\napplication/zip=codes.tanis.fardo.desktop\n\
                    application/x-tar=codes.tanis.fardo.desktop\n\
                    application/gzip=org.kde.ark.desktop\n";
        let types = ["application/zip", "application/gzip"];
        assert_eq!(
            without(text, &own_file(), &types),
            "[Added Associations]\napplication/zip=codes.tanis.fardo.desktop;\n\
             [Default Applications]\napplication/x-tar=codes.tanis.fardo.desktop\n\
             application/gzip=org.kde.ark.desktop\n"
        );
    }
}
