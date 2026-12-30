//! The paths inside an archive. They come from a stranger, so nothing trusts them: a path is only
//! used when every one of its parts is a plain name.

/// Why a path is not extracted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsafePath {
    /// It climbs out of the destination: `../../.ssh/authorized_keys`.
    Escapes,
    /// It has no name, or one that no disk can hold.
    Invalid,
}

/// The parts of a path of an archive, as folders and a name. Only `/` separates: a file of Linux
/// can have a `\` in its name, and the formats of Windows change theirs before they get here. A
/// leading bar or drive goes away, as `tar` does, because what is left stays inside of the
/// destination.
pub fn split(path: &str) -> Result<Vec<&str>, UnsafePath> {
    let path = strip_drive(path);
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(UnsafePath::Escapes),
            part if part.contains('\0') => return Err(UnsafePath::Invalid),
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(UnsafePath::Invalid);
    }
    Ok(parts)
}

/// `path` without `C:`.
fn strip_drive(path: &str) -> &str {
    match path.as_bytes() {
        [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic() => &path[2..],
        _ => path,
    }
}

/// Whether the target of a link that is at `parts` stays inside of the destination. It can climb
/// only at its start: after a folder that is another link, `..` would climb from somewhere else.
pub fn link_stays_inside(parts: &[&str], target: &str) -> bool {
    if target.is_empty() || target.contains('\0') || target.starts_with(['/', '\\']) {
        return false;
    }
    if strip_drive(target).len() != target.len() {
        return false;
    }
    // The folder of the link: how far up the target can climb.
    let mut above = parts.len().saturating_sub(1);
    let mut climbing = true;
    for part in target.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if climbing && above > 0 => above -= 1,
            ".." => return false,
            _ => climbing = false,
        }
    }
    true
}

/// The names Windows keeps for its devices, with any extension.
const DEVICES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// The name a file gets on Windows: without the characters it does not allow (a `:` would write
/// into a hidden stream, and a `\` would be another folder), the dots and spaces at the end, nor the names of the devices.
pub fn windows_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\' => '_',
            character if u32::from(character) < 32 => '_',
            character => character,
        })
        .collect();
    let kept = out.trim_end_matches(['.', ' ']).len();
    if kept < out.len() {
        let lost = out.len() - kept;
        out.truncate(kept);
        out.extend(std::iter::repeat_n('_', lost));
    }
    let stem = out.split('.').next().unwrap_or_default().trim_end();
    if DEVICES
        .iter()
        .any(|device| device.eq_ignore_ascii_case(stem))
    {
        out.insert(0, '_');
    }
    out
}

/// Whether a name typed by a person can be the one of an entry.
pub fn is_valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

/// `report (2).pdf`: the first name that `taken` does not have. The name itself when it is free.
pub fn free_name(name: &str, mut taken: impl FnMut(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, extension) = split_extension(name);
    let mut number: u64 = 2;
    loop {
        let candidate = format!("{stem} ({number}){extension}");
        if !taken(&candidate) {
            return candidate;
        }
        number += 1;
    }
}

/// `("report", ".pdf")`, and `("copy", ".tar.gz")` for the double endings.
pub fn split_extension(name: &str) -> (&str, &str) {
    let stem = match crate::Format::of_name(name) {
        Some((_, stem)) if name.starts_with(stem) => stem,
        _ => match name.rfind('.') {
            Some(dot) if dot > 0 => &name[..dot],
            _ => name,
        },
    };
    name.split_at(stem.len())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_path_is_folders_and_a_name() {
        assert_eq!(split("a/b/c.txt"), Ok(vec!["a", "b", "c.txt"]));
        assert_eq!(split("./a//b/"), Ok(vec!["a", "b"]));
        assert_eq!(split("a\\x2db"), Ok(vec!["a\\x2db"]));
    }

    #[test]
    fn a_path_from_the_root_stays_in_the_destination() {
        assert_eq!(split("/etc/passwd"), Ok(vec!["etc", "passwd"]));
        assert_eq!(split("C:/Windows/a.dll"), Ok(vec!["Windows", "a.dll"]));
    }

    #[test]
    fn a_path_that_climbs_is_never_used() {
        for path in ["../a", "a/../../b", "a/..", "/../a", "C:/../a"] {
            assert_eq!(split(path), Err(UnsafePath::Escapes), "{path}");
        }
        for path in ["", "/", ".", "./", "a\0b"] {
            assert_eq!(split(path), Err(UnsafePath::Invalid), "{path:?}");
        }
    }

    #[test]
    fn a_link_only_points_inside() {
        let at = ["folder", "link"];
        for target in ["file", "../file", "./b", "sub/file"] {
            assert!(link_stays_inside(&at, target), "{target}");
        }
        for target in ["", "/etc/passwd", "../../file", "a/../b", "C:\\Windows"] {
            assert!(!link_stays_inside(&at, target), "{target}");
        }
    }

    #[test]
    fn windows_gets_names_it_can_write() {
        assert_eq!(windows_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(windows_name("..\\a"), ".._a");
        assert_eq!(windows_name("ends. "), "ends__");
        assert_eq!(windows_name("nul"), "_nul");
        assert_eq!(windows_name("Con.txt"), "_Con.txt");
        assert_eq!(windows_name("console.txt"), "console.txt");
        assert_eq!(windows_name("día.txt"), "día.txt");
    }

    #[test]
    fn a_free_name_counts_before_the_extension() {
        let taken = ["a.txt", "a (2).txt", "b.tar.gz", "c"];
        let free = |name: &str| free_name(name, |name| taken.contains(&name));
        assert_eq!(free("new.txt"), "new.txt");
        assert_eq!(free("a.txt"), "a (3).txt");
        assert_eq!(free("b.tar.gz"), "b (2).tar.gz");
        assert_eq!(free("c"), "c (2)");
    }

    #[test]
    fn a_name_has_no_bars() {
        assert!(is_valid_name("a b.txt"));
        for name in ["", "  ", ".", "..", "a/b", "a\\b"] {
            assert!(!is_valid_name(name), "{name:?}");
        }
    }
}
