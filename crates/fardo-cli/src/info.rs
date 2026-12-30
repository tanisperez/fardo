//! `-h`/`--help` and `-V`/`--version`: print something and exit. Pure logic, unit tested without a
//! window. The output stays in English, like log messages.
//!
//! This is also the template for a future command module: a type with `parse`, `run` and its
//! help text, registered in [`crate::Command`].

use std::io::Write;

use telaio_app::cli;

use crate::display_identity;

/// Where `--help` sends people for more.
pub const DOCS_URL: &str = "https://fardo.tanis.codes/docs/command-line.html";

const TAGLINE: &str = "Open, extract and make zip, 7z, tar, rar and other archives.";

/// What an informational option asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Info {
    /// Print the usage summary and exit.
    Help,
    /// Print the version and exit.
    Version,
}

impl Info {
    /// The command asked by an argument, or `None` when it is not one of ours.
    pub fn parse(arg: &str) -> Option<Self> {
        match arg {
            "-h" | "--help" => Some(Info::Help),
            "-V" | "--version" => Some(Info::Version),
            _ => None,
        }
    }

    /// The text to print to stdout, ending in a newline.
    pub fn output(self) -> String {
        match self {
            Info::Help => help_text(),
            Info::Version => format!("{}\n", version_line()),
        }
    }

    /// Prints the output to stdout and returns the exit code.
    pub fn run(self) -> u8 {
        // A closed stdout (`fardo --help | head -1`) is not worth a panic.
        let _ = std::io::stdout().write_all(self.output().as_bytes());
        cli::EXIT_SUCCESS
    }
}

/// `fardo X.Y.Z`, with the commit of a development build: `fardo X.Y.Z-dev (4e74e2d)`.
fn version_line() -> String {
    cli::version_line(&display_identity())
}

/// The `--help` text.
fn help_text() -> String {
    format!(
        "{header}
Usage: fardo [OPTIONS] [PATH]...

Arguments:
  [PATH]...  An archive opens in a window, several ones each in its own.
             Any other files and folders are put in a new archive.
             After `--`, every argument is a path.

Options:
  -x, --extract-here      Extract each archive in the folder where it is
      --extract-to <DIR>  Extract the archives in a folder
  -c, --compress          Put the paths in a new archive, archives too
      --as <FORMAT>       Make the new archive at once, beside the first path:
                          {formats}
  -h, --help              Print this help and exit
  -V, --version           Print the version and exit

Environment variables:
  FARDO_LOG  Log level for this run: off, error, warn, info, debug or trace

{footer}",
        formats = crate::format_names().join(", "),
        header = cli::help_header(&display_identity(), TAGLINE),
        footer = cli::help_footer(DOCS_URL),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_flags_ask_for_help() {
        assert_eq!(Info::parse("-h"), Some(Info::Help));
        assert_eq!(Info::parse("--help"), Some(Info::Help));
    }

    #[test]
    fn version_flags_ask_for_the_version() {
        assert_eq!(Info::parse("-V"), Some(Info::Version));
        assert_eq!(Info::parse("--version"), Some(Info::Version));
    }

    #[test]
    fn a_path_or_another_flag_is_not_ours() {
        assert_eq!(Info::parse("/home/me/Documents"), None);
        assert_eq!(Info::parse("Documents"), None);
        assert_eq!(Info::parse("-v"), None);
        assert_eq!(Info::parse("--HELP"), None);
    }

    #[test]
    fn the_version_output_is_the_name_and_the_version_label() {
        assert_eq!(
            Info::Version.output(),
            format!("Fardo {}\n", crate::version_label())
        );
        assert!(Info::Version.output().contains(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn the_help_lists_every_option_and_variable() {
        let help = Info::Help.output();
        assert!(help.starts_with(&version_line()));
        for needle in [
            "Usage: fardo [OPTIONS] [PATH]...",
            "-x, --extract-here",
            "--extract-to <DIR>",
            "-c, --compress",
            "zip, 7z, tar.zst",
            "-h, --help",
            "-V, --version",
            "FARDO_LOG",
            DOCS_URL,
        ] {
            assert!(help.contains(needle), "missing {needle:?}");
        }
        assert!(help.ends_with('\n'));
        assert!(!help.contains('\u{2014}'), "em dash in the help");
    }
}
