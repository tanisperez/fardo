//! The command line of Fardo: the commands that run in the terminal and exit instead of opening
//! the window. No `gpui`, so everything is unit tested without a window.
//!
//! [`start`] reads every argument: `-h`/`--help` and `-V`/`--version` print and exit, a wrong
//! option is a usage error, and everything else is a [`Request`] for the window (after `--`, even
//! what starts with a dash is a path). The file managers use the options that extract and compress.

pub mod info;

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::process::ExitCode;
use std::sync::LazyLock;

use fardo_core::Format;
use telaio_app::AppIdentity;

pub use info::Info;

/// Who Fardo is, for every piece of `telaio-app`.
pub const IDENTITY: AppIdentity = AppIdentity {
    name: "Fardo",
    slug: "fardo",
    app_id: "codes.tanis.fardo",
    version: env!("CARGO_PKG_VERSION"),
    env_prefix: "FARDO",
    repository: "https://github.com/tanisperez/fardo",
};

/// The short git commit this build was made from, captured by `build.rs` (or taken from the
/// `FARDO_COMMIT` environment variable at build time). `None` outside a repository.
pub const COMMIT: Option<&str> = option_env!("FARDO_COMMIT");

/// The suffix of the versions between two releases, whose builds show their commit.
const DEV_SUFFIX: &str = "-dev";

/// The version as shown to people: `0.4.0-dev (4e74e2d)` for a development build with a known
/// commit, the bare version otherwise.
pub fn format_version_label(version: &str, commit: Option<&str>) -> String {
    match commit {
        Some(commit) if version.ends_with(DEV_SUFFIX) => format!("{version} ({commit})"),
        _ => version.to_string(),
    }
}

/// [`format_version_label`] of this build.
pub fn version_label() -> &'static str {
    static LABEL: LazyLock<&'static str> = LazyLock::new(|| {
        let label = format_version_label(IDENTITY.version, COMMIT);
        // `AppIdentity` wants a `&'static str`: leaked once, for the life of the process.
        Box::leak(label.into_boxed_str())
    });
    *LABEL
}

/// [`IDENTITY`] with the version label, for what only displays the version.
pub fn display_identity() -> AppIdentity {
    AppIdentity {
        version: version_label(),
        ..IDENTITY
    }
}

/// What the window does with the paths.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Action {
    /// Open the archives, or prepare a new one with everything else.
    #[default]
    Open,
    /// Extract each archive in the folder where it is.
    ExtractHere,
    /// Extract the archives in a folder.
    ExtractTo(OsString),
    /// Prepare a new archive, whatever the paths are.
    Compress,
    /// Make a new archive at once.
    CompressAs(Format),
}

/// What the command line asks the window for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Request {
    /// What to do.
    pub action: Action,
    /// With what.
    pub paths: Vec<OsString>,
}

/// Something that runs without opening the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `-h`/`--help` and `-V`/`--version`.
    Info(Info),
    /// A wrong use, with what is wrong.
    Usage(String),
}

impl Command {
    /// Runs the command and returns the process exit code.
    pub fn run(self) -> ExitCode {
        let code = match self {
            Command::Info(info) => info.run(),
            Command::Usage(problem) => {
                let message = format!("error: {problem}\nRun 'fardo --help' to see the options.\n");
                let _ = std::io::stderr().write_all(message.as_bytes());
                telaio_app::cli::EXIT_USAGE
            }
        };
        ExitCode::from(code)
    }
}

/// The names of the formats of `--as`.
pub(crate) fn format_names() -> Vec<&'static str> {
    Format::CREATABLE
        .iter()
        .map(|format| format.extension().trim_start_matches('.'))
        .collect()
}

fn format_named(name: &OsStr) -> Option<Format> {
    let name = name.to_str()?.trim_start_matches('.').to_lowercase();
    let at = format_names().iter().position(|known| *known == name)?;
    Format::CREATABLE.get(at).copied()
}

/// Reads the arguments (without the program name). A command that prints wins over the rest; `--`
/// ends the options, so `fardo -- -file.zip` opens a file named `-file.zip`.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Request, Command> {
    let mut request = Request::default();
    let mut args = args.into_iter();
    let usage = |problem: String| Err(Command::Usage(problem));
    while let Some(arg) = args.next() {
        let option = arg
            .to_str()
            .filter(|arg| arg.starts_with('-') && *arg != "-");
        let Some(option) = option else {
            // Even without a known encoding: the names of Linux are only bytes.
            request.paths.push(arg);
            continue;
        };
        if let Some(info) = Info::parse(option) {
            return Err(Command::Info(info));
        }
        let (option, attached) = match option.split_once('=') {
            Some((option, value)) => (option, Some(OsString::from(value))),
            None => (option, None),
        };
        let action = match option {
            "--" if attached.is_none() => {
                request.paths.extend(args);
                break;
            }
            "-x" | "--extract-here" => Action::ExtractHere,
            "-c" | "--compress" => Action::Compress,
            "--extract-to" | "--as" => match attached.clone().or_else(|| args.next()) {
                None => return usage(format!("'{option}' needs a value")),
                Some(folder) if option == "--extract-to" => Action::ExtractTo(folder),
                Some(name) => match format_named(&name) {
                    Some(format) => Action::CompressAs(format),
                    None => {
                        let name = name.to_string_lossy();
                        let known = format_names().join(", ");
                        return usage(format!("'{name}' is not one of {known}"));
                    }
                },
            },
            _ => return usage(format!("unknown option '{}'", arg.to_string_lossy())),
        };
        let takes_value = matches!(action, Action::ExtractTo(_) | Action::CompressAs(_));
        if attached.is_some() && !takes_value {
            return usage(format!("'{option}' does not take a value"));
        }
        request.action = match (&request.action, action) {
            // `--as` already says that it compresses.
            (Action::CompressAs(format), Action::Compress) => Action::CompressAs(*format),
            (Action::Open | Action::Compress, action) => action,
            (before, action) if *before == action => action,
            _ => return usage("these options do not go together".to_string()),
        };
    }
    if request.action != Action::Open && request.paths.is_empty() {
        return usage("there is no path".to_string());
    }
    Ok(request)
}

/// Handles the command line before anything else is set up: runs a command and returns its exit
/// code as the error, or returns what the window does.
pub fn start(args: impl IntoIterator<Item = OsString>) -> Result<Request, ExitCode> {
    parse_args(args).map_err(Command::run)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn only_a_development_build_shows_its_commit() {
        let label = |version| format_version_label(version, Some("4e74e2d"));
        assert_eq!(label("0.4.0-dev"), "0.4.0-dev (4e74e2d)");
        assert_eq!(label("0.4.0"), "0.4.0");
        assert_eq!(format_version_label("0.4.0-dev", None), "0.4.0-dev");
        assert!(version_label().starts_with(IDENTITY.version));
    }

    fn asks(list: &[&str], action: Action, paths: &[&str]) {
        let paths = args(paths);
        assert_eq!(parse_args(args(list)), Ok(Request { action, paths }));
    }

    #[test]
    fn paths_go_in_order_and_commands_anywhere() {
        asks(&[], Action::Open, &[]);
        asks(&["a.zip", "-"], Action::Open, &["a.zip", "-"]);
        asks(&["--", "-h", "--"], Action::Open, &["-h", "--"]);
        assert_eq!(
            parse_args(args(&["a.zip", "--version"])),
            Err(Command::Info(Info::Version))
        );
    }

    #[test]
    fn the_file_managers_extract_and_compress() {
        asks(&["-x", "a.zip"], Action::ExtractHere, &["a.zip"]);
        let folder = || Action::ExtractTo("/tmp".into());
        asks(&["--extract-to", "/tmp", "a.zip"], folder(), &["a.zip"]);
        asks(&["a.zip", "--extract-to=/tmp"], folder(), &["a.zip"]);
        asks(&["-c", "a", "b"], Action::Compress, &["a", "b"]);
        let seven = Action::CompressAs(Format::SevenZ);
        asks(&["--as", "7z", "a"], seven.clone(), &["a"]);
        asks(&["--as=.7Z", "a", "-c"], seven.clone(), &["a"]);
        asks(&["-c", "--as", "7z", "--", "-a"], seven, &["-a"]);
        for format in Format::CREATABLE {
            let name = OsString::from(format.extension());
            assert_eq!(format_named(&name), Some(format));
        }
    }

    #[test]
    fn a_wrong_use_says_what_is_wrong() {
        for (list, problem) in [
            (&["--foo"][..], "unknown option '--foo'"),
            (&["-x"], "there is no path"),
            (&["--as"], "'--as' needs a value"),
            (&["--as", "rar", "a"], "'rar' is not one of zip"),
            (&["-x", "-c", "a"], "do not go together"),
            (&["--compress=zip", "a"], "does not take a value"),
        ] {
            match parse_args(args(list)) {
                Err(Command::Usage(said)) => assert!(said.contains(problem), "{said}"),
                other => panic!("{list:?}: {other:?}"),
            }
        }
    }
}
