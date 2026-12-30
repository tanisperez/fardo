//! The formats of the archives, and what each one can do.

/// How a stream of bytes is compressed, alone or around a TAR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    /// GNU zip, the usual one on Linux.
    Gzip,
    /// LZMA2, small and slow.
    Xz,
    /// Zstandard, the fastest one.
    Zstd,
    /// bzip2.
    Bzip2,
}

impl Filter {
    /// Every filter.
    pub const ALL: [Filter; 4] = [Filter::Gzip, Filter::Xz, Filter::Zstd, Filter::Bzip2];

    /// The name people know: `GZ`.
    pub fn label(self) -> &'static str {
        match self {
            Filter::Gzip => "GZ",
            Filter::Xz => "XZ",
            Filter::Zstd => "ZST",
            Filter::Bzip2 => "BZ2",
        }
    }

    /// The extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Filter::Gzip => "gz",
            Filter::Xz => "xz",
            Filter::Zstd => "zst",
            Filter::Bzip2 => "bz2",
        }
    }
}

/// The format of an archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// ZIP, and what is one inside: JAR, DOCX, APK...
    Zip,
    /// 7-Zip.
    SevenZ,
    /// TAR, alone or compressed whole.
    Tar(Option<Filter>),
    /// One compressed file, without a TAR inside.
    Single(Filter),
    /// RAR 1.3 to 7. Fardo only reads it: its license lets nobody else write it.
    Rar,
    /// The image of a CD or a DVD.
    Iso,
    /// The cabinets of Windows.
    Cab,
    /// The packages of Debian.
    Deb,
    /// The packages of Red Hat.
    Rpm,
}

/// The endings of each format, the longest first: `.tar.gz` before `.gz`.
const EXTENSIONS: [(&str, Format); 30] = [
    (".tar.bz2", Format::Tar(Some(Filter::Bzip2))),
    (".tar.zst", Format::Tar(Some(Filter::Zstd))),
    (".tar.gz", Format::Tar(Some(Filter::Gzip))),
    (".tar.xz", Format::Tar(Some(Filter::Xz))),
    (".tbz2", Format::Tar(Some(Filter::Bzip2))),
    (".tzst", Format::Tar(Some(Filter::Zstd))),
    (".tbz", Format::Tar(Some(Filter::Bzip2))),
    (".tgz", Format::Tar(Some(Filter::Gzip))),
    (".txz", Format::Tar(Some(Filter::Xz))),
    (".tar", Format::Tar(None)),
    (".zipx", Format::Zip),
    (".zip", Format::Zip),
    (".jar", Format::Zip),
    (".war", Format::Zip),
    (".ear", Format::Zip),
    (".apk", Format::Zip),
    (".xpi", Format::Zip),
    (".cbz", Format::Zip),
    (".7z", Format::SevenZ),
    (".cb7", Format::SevenZ),
    (".rar", Format::Rar),
    (".cbr", Format::Rar),
    (".iso", Format::Iso),
    (".cab", Format::Cab),
    (".deb", Format::Deb),
    (".rpm", Format::Rpm),
    (".bz2", Format::Single(Filter::Bzip2)),
    (".zst", Format::Single(Filter::Zstd)),
    (".gz", Format::Single(Filter::Gzip)),
    (".xz", Format::Single(Filter::Xz)),
];

impl Format {
    /// The formats a new archive can have, in the order of the window: first the four usual ones.
    pub const CREATABLE: [Format; 7] = [
        Format::Zip,
        Format::SevenZ,
        Format::Tar(Some(Filter::Zstd)),
        Format::Tar(Some(Filter::Gzip)),
        Format::Tar(Some(Filter::Xz)),
        Format::Tar(Some(Filter::Bzip2)),
        Format::Tar(None),
    ];

    /// Every format Fardo opens, once each.
    pub const ALL: [Format; 16] = [
        Format::Zip,
        Format::SevenZ,
        Format::Rar,
        Format::Tar(None),
        Format::Tar(Some(Filter::Gzip)),
        Format::Tar(Some(Filter::Xz)),
        Format::Tar(Some(Filter::Zstd)),
        Format::Tar(Some(Filter::Bzip2)),
        Format::Single(Filter::Gzip),
        Format::Single(Filter::Xz),
        Format::Single(Filter::Zstd),
        Format::Single(Filter::Bzip2),
        Format::Iso,
        Format::Cab,
        Format::Deb,
        Format::Rpm,
    ];

    /// The name people know: `7Z`, `TAR.GZ`.
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "ZIP",
            Format::SevenZ => "7Z",
            Format::Tar(None) => "TAR",
            Format::Tar(Some(Filter::Gzip)) => "TAR.GZ",
            Format::Tar(Some(Filter::Xz)) => "TAR.XZ",
            Format::Tar(Some(Filter::Zstd)) => "TAR.ZST",
            Format::Tar(Some(Filter::Bzip2)) => "TAR.BZ2",
            Format::Single(filter) => filter.label(),
            Format::Rar => "RAR",
            Format::Iso => "ISO",
            Format::Cab => "CAB",
            Format::Deb => "DEB",
            Format::Rpm => "RPM",
        }
    }

    /// The label that fits in an icon: `GZ` for a `TAR.GZ`.
    pub fn short_label(self) -> &'static str {
        match self {
            Format::Tar(Some(filter)) => filter.label(),
            other => other.label(),
        }
    }

    /// The extension of a new archive, with its dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::SevenZ => ".7z",
            Format::Tar(None) => ".tar",
            Format::Tar(Some(Filter::Gzip)) => ".tar.gz",
            Format::Tar(Some(Filter::Xz)) => ".tar.xz",
            Format::Tar(Some(Filter::Zstd)) => ".tar.zst",
            Format::Tar(Some(Filter::Bzip2)) => ".tar.bz2",
            Format::Single(Filter::Gzip) => ".gz",
            Format::Single(Filter::Xz) => ".xz",
            Format::Single(Filter::Zstd) => ".zst",
            Format::Single(Filter::Bzip2) => ".bz2",
            Format::Rar => ".rar",
            Format::Iso => ".iso",
            Format::Cab => ".cab",
            Format::Deb => ".deb",
            Format::Rpm => ".rpm",
        }
    }

    /// Whether Fardo makes archives of this format.
    pub fn can_create(self) -> bool {
        matches!(self, Format::Zip | Format::SevenZ | Format::Tar(_))
    }

    /// Whether the archives of this format can be changed. Those that Fardo makes can.
    pub fn can_modify(self) -> bool {
        self.can_create()
    }

    /// Whether a new archive can have a password.
    pub fn can_encrypt(self) -> bool {
        matches!(self, Format::Zip | Format::SevenZ)
    }

    /// Whether a new archive with a password can also hide the names.
    pub fn can_hide_names(self) -> bool {
        self == Format::SevenZ
    }

    /// Whether it has levels of compression. A TAR alone does not compress.
    pub fn has_levels(self) -> bool {
        self != Format::Tar(None)
    }

    /// Whether any change compresses the whole archive again.
    pub fn rebuilds_whole(self) -> bool {
        matches!(self, Format::Tar(Some(_)))
    }

    /// The format a name says, and what is left of the name. The parts of a split archive
    /// (`.7z.001`) and of a RAR (`.part1.rar`) count as their archive.
    pub fn of_name(name: &str) -> Option<(Format, &str)> {
        if let Some(whole) = strip_part_number(name) {
            return Self::of_name(whole);
        }
        let (format, stem) = EXTENSIONS
            .iter()
            .find_map(|(ending, format)| Some((*format, strip_ending(name, ending)?)))?;
        let stem = match format {
            Format::Rar => strip_rar_part(stem),
            _ => stem,
        };
        Some((format, stem))
    }

    /// The name of an archive without its extension: what its folder is called.
    pub fn stem(name: &str) -> &str {
        match Self::of_name(name) {
            Some((_, stem)) => stem,
            None => match name.rfind('.') {
                Some(dot) if dot > 0 => &name[..dot],
                _ => name,
            },
        }
    }
}

/// `name` without `ending`, whatever the case, when something is left.
fn strip_ending<'a>(name: &'a str, ending: &str) -> Option<&'a str> {
    let cut = name
        .len()
        .checked_sub(ending.len())
        .filter(|cut| *cut > 0)?;
    let (stem, tail) = (name.get(..cut)?, name.get(cut..)?);
    tail.eq_ignore_ascii_case(ending).then_some(stem)
}

/// `copy.7z` for `copy.7z.001`: a part of an archive that was split.
pub fn strip_part_number(name: &str) -> Option<&str> {
    let (whole, number) = name.rsplit_once('.')?;
    let part = number.len() == 3 && number.bytes().all(|byte| byte.is_ascii_digit());
    (part && !whole.is_empty()).then_some(whole)
}

/// `copy` for `copy.part1`.
fn strip_rar_part(stem: &str) -> &str {
    let Some((whole, part)) = stem.rsplit_once('.') else {
        return stem;
    };
    let is_part = part
        .get(..4)
        .is_some_and(|word| word.eq_ignore_ascii_case("part"))
        && part.len() > 4
        && part.bytes().skip(4).all(|byte| byte.is_ascii_digit());
    if is_part && !whole.is_empty() {
        whole
    } else {
        stem
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_name_says_the_format_and_the_stem() {
        let of = |name| Format::of_name(name);
        assert_eq!(of("a.zip"), Some((Format::Zip, "a")));
        assert_eq!(of("A.B.ZIP"), Some((Format::Zip, "A.B")));
        assert_eq!(of("a.tar.gz"), Some((Format::Tar(Some(Filter::Gzip)), "a")));
        assert_eq!(of("a.TGZ"), Some((Format::Tar(Some(Filter::Gzip)), "a")));
        assert_eq!(of("a.gz"), Some((Format::Single(Filter::Gzip), "a")));
        assert_eq!(of("a.sql.xz"), Some((Format::Single(Filter::Xz), "a.sql")));
        assert_eq!(of("a.7z.001"), Some((Format::SevenZ, "a")));
        assert_eq!(of("a.part12.rar"), Some((Format::Rar, "a")));
        assert_eq!(of("a.party.rar"), Some((Format::Rar, "a.party")));
        assert_eq!(of("a.txt"), None);
        assert_eq!(of(".zip"), None);
        assert_eq!(of("ñ"), None);
    }

    #[test]
    fn a_folder_is_called_like_its_archive() {
        assert_eq!(Format::stem("Proyecto faro.zip"), "Proyecto faro");
        assert_eq!(Format::stem("data.bin"), "data");
        assert_eq!(Format::stem("data"), "data");
        assert_eq!(Format::stem(".hidden"), ".hidden");
    }

    #[test]
    fn a_format_reads_the_extension_it_writes() {
        for format in Format::ALL {
            let name = format!("a{}", format.extension());
            assert_eq!(Format::of_name(&name), Some((format, "a")), "{format:?}");
        }
    }

    #[test]
    fn only_what_is_created_is_changed() {
        for format in Format::ALL {
            assert_eq!(format.can_create(), Format::CREATABLE.contains(&format));
            assert_eq!(format.can_modify(), format.can_create());
        }
        assert!(Format::Zip.can_encrypt() && !Format::Zip.can_hide_names());
        assert!(!Format::Tar(None).can_encrypt());
    }
}
