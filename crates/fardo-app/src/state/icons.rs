//! The icon of a file, from its name.

use fardo_core::Format;
use gpui_kit::assets::IconName;

/// The format that a name says.
pub fn format_of(name: &str) -> Option<Format> {
    let whole = fardo_core::format::strip_part_number(name).unwrap_or(name);
    Format::of_name(whole).map(|(format, _)| format)
}

/// What the extension says a file is.
pub fn of_file(name: &str) -> IconName {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    match extension.to_lowercase().as_str() {
        "json" | "jsonc" | "toml" | "yml" | "yaml" => IconName::FileBraces,
        "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx" | "xml" | "rs" | "c" | "h" | "cpp"
        | "hpp" | "java" | "kt" | "py" | "go" | "rb" | "php" | "swift" | "sql" | "lua" => {
            IconName::FileCode
        }
        "sh" | "bash" | "zsh" | "fish" | "bat" | "cmd" | "ps1" => IconName::FileTerminal,
        "csv" | "tsv" | "xls" | "xlsx" | "ods" => IconName::FileSpreadsheet,
        "db" | "sqlite" | "sqlite3" | "mdb" => IconName::Database,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "bmp" | "tif" | "tiff"
        | "svg" | "ico" | "psd" | "xcf" | "raw" | "dng" | "cr2" | "nef" => IconName::FileImage,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mpg" | "mpeg" | "wmv" => {
            IconName::FileVideoCamera
        }
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" | "wma" | "mid" => {
            IconName::FileMusic
        }
        "ttf" | "otf" | "woff" | "woff2" => IconName::FileType,
        "exe" | "msi" | "appimage" | "dll" | "so" | "bin" => IconName::FileCog,
        "pem" | "key" | "crt" | "gpg" | "asc" | "p12" => IconName::FileKey,
        "txt" | "md" | "pdf" | "doc" | "docx" | "odt" | "rtf" | "log" | "tex" | "epub" => {
            IconName::FileText
        }
        _ if format_of(name).is_some() => IconName::FileArchive,
        _ => IconName::File,
    }
}

/// Whether opening a file would start a program.
pub fn is_program(name: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "appimage",
        "appref-ms",
        "bat",
        "chm",
        "cmd",
        "com",
        "cpl",
        "desktop",
        "exe",
        "hta",
        "jar",
        "js",
        "jse",
        "lnk",
        "msc",
        "msi",
        "msp",
        "pif",
        "ps1",
        "reg",
        "run",
        "scf",
        "scr",
        "sh",
        "url",
        "vb",
        "vbe",
        "vbs",
        "wsf",
        "wsh",
    ];
    // Windows ignores the dots and spaces at the end.
    let name = name.trim_end_matches(['.', ' ']);
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    PROGRAMS.contains(&extension.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_do_not_open_as_files() {
        for name in ["a.exe", "invoice.pdf.EXE", "a.lnk. ", "run.sh"] {
            assert!(is_program(name), "{name}");
        }
        for name in ["a.pdf", "exe", "a.exe.txt", ""] {
            assert!(!is_program(name), "{name}");
        }
    }
}
