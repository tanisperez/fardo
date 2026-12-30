//! What went wrong, in words for a person.

use fardo_archive::Error;
use rust_i18n::t;

use super::launch::name_of;

/// Why something could not be done. The words of the system stay as the system says them.
pub fn message(error: &Error) -> String {
    match error {
        Error::Io(error) => match error.kind() {
            std::io::ErrorKind::NotFound => t!("error.not_found").into_owned(),
            std::io::ErrorKind::PermissionDenied => t!("error.denied").into_owned(),
            _ => t!("error.disk", reason = error.to_string()).into_owned(),
        },
        Error::NotAnArchive => t!("error.not_an_archive").into_owned(),
        Error::Unsupported(what) => t!("error.unsupported", what = what.as_str()).into_owned(),
        Error::Outside => t!("error.outside").into_owned(),
        Error::PasswordNeeded => t!("error.password_needed").into_owned(),
        Error::WrongPassword => t!("error.wrong_password").into_owned(),
        Error::Damaged(_) => t!("error.damaged").into_owned(),
        Error::MissingPart(part) => t!("error.missing_part", part = part.as_str()).into_owned(),
        Error::Changed => t!("error.changed").into_owned(),
        Error::NoSpace => t!("error.no_space").into_owned(),
        Error::Exists => t!("error.exists").into_owned(),
        Error::Unreadable(path) => t!("error.unreadable", name = name_of(path)).into_owned(),
        Error::Cancelled => t!("error.cancelled").into_owned(),
    }
}
