//! The settings, persisted to `<OS config dir>/fardo/settings.toml` and applied live: every change
//! made in the Settings view writes the file at once.

use std::fs;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use fardo_archive::{OnConflict, Skip};
use fardo_core::{Filter, Format, Level};
use serde::Serialize;
use telaio_ui::ColorTheme;

use super::config::config_dir;
use super::locale::LanguageChoice;

pub use telaio_app::logging::LogLevel;

/// The settings file, relative to the config directory.
const SETTINGS_FILE: &str = "settings.toml";

/// Valid range of [`Settings::ui_font_size`], in points, and its step.
pub const UI_FONT_SIZE_RANGE: RangeInclusive<f32> = 11.0..=16.0;
pub const UI_FONT_SIZE_STEP: f32 = 1.0;
/// The most threads a file can ask for.
const MOST_THREADS: i64 = 1024;

/// A setting with a few values, each with a name in the file.
pub trait Choice: Copy + PartialEq + 'static {
    /// In the order of the interface.
    const ALL: &'static [(Self, &'static str)];

    fn key(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(choice, _)| *choice == self)
            .map_or("", |(_, key)| *key)
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, key)| key.eq_ignore_ascii_case(text))
            .map(|(choice, _)| *choice)
    }
}

fn as_key<S: serde::Serializer>(choice: &impl Choice, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(choice.key())
}

/// Which theme mode the app follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeChoice {
    /// Follow the light or dark setting of the system.
    #[default]
    System,
    Light,
    Dark,
}

impl Choice for ThemeChoice {
    const ALL: &'static [(Self, &'static str)] = &[
        (ThemeChoice::System, "system"),
        (ThemeChoice::Light, "light"),
        (ThemeChoice::Dark, "dark"),
    ];
}

impl From<ThemeChoice> for telaio_ui::ThemeChoice {
    fn from(choice: ThemeChoice) -> Self {
        match choice {
            ThemeChoice::System => telaio_ui::ThemeChoice::System,
            ThemeChoice::Light => telaio_ui::ThemeChoice::Light,
            ThemeChoice::Dark => telaio_ui::ThemeChoice::Dark,
        }
    }
}

/// The folder where an archive is extracted when it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtractIn {
    /// The one of the archive.
    #[default]
    Beside,
    /// The last one somebody chose.
    Last,
    /// Always [`Settings::extract_folder`].
    Fixed,
}

impl Choice for ExtractIn {
    const ALL: &'static [(Self, &'static str)] = &[
        (ExtractIn::Beside, "beside"),
        (ExtractIn::Last, "last"),
        (ExtractIn::Fixed, "fixed"),
    ];
}

/// The folder where a new archive is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CreateIn {
    /// The one of what goes in.
    #[default]
    Beside,
    Last,
}

impl Choice for CreateIn {
    const ALL: &'static [(Self, &'static str)] =
        &[(CreateIn::Beside, "beside"), (CreateIn::Last, "last")];
}

impl Choice for OnConflict {
    const ALL: &'static [(Self, &'static str)] = &[
        (OnConflict::Ask, "ask"),
        (OnConflict::Skip, "skip"),
        (OnConflict::Replace, "replace"),
        (OnConflict::KeepBoth, "keep-both"),
    ];
}

impl Choice for Format {
    const ALL: &'static [(Self, &'static str)] = &[
        (Format::Zip, "zip"),
        (Format::SevenZ, "7z"),
        (Format::Tar(Some(Filter::Zstd)), "tar.zst"),
        (Format::Tar(Some(Filter::Gzip)), "tar.gz"),
        (Format::Tar(Some(Filter::Xz)), "tar.xz"),
        (Format::Tar(Some(Filter::Bzip2)), "tar.bz2"),
        (Format::Tar(None), "tar"),
    ];
}

impl Choice for Level {
    const ALL: &'static [(Self, &'static str)] = &[
        (Level::Fastest, "fastest"),
        (Level::Fast, "fast"),
        (Level::Normal, "normal"),
        (Level::High, "high"),
        (Level::Maximum, "maximum"),
    ];
}

/// Writes a color theme as its key (`blue_moon`, `indigo`, `graphite`).
fn color_theme<S: serde::Serializer>(theme: &ColorTheme, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(theme.key())
}

/// User configurable settings.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    /// The UI language: the system's or a fixed one.
    pub language: LanguageChoice,
    #[serde(serialize_with = "as_key")]
    pub theme: ThemeChoice,
    #[serde(serialize_with = "color_theme")]
    pub color_theme: ColorTheme,
    /// Linux: whether Fardo rounds the corners of its window. Windows draws them.
    pub rounded_corners: bool,
    pub ui_font: String,
    /// In points, clamped to [`UI_FONT_SIZE_RANGE`].
    pub ui_font_size: f32,
    #[serde(serialize_with = "as_key")]
    pub extract_in: ExtractIn,
    /// The folder of [`ExtractIn::Fixed`]. Empty until somebody chooses it.
    pub extract_folder: PathBuf,
    #[serde(serialize_with = "as_key")]
    pub on_conflict: OnConflict,
    /// Whether an archive with several things loose gets a folder with its name.
    pub own_folder: bool,
    /// Whether the folder opens when something is extracted.
    pub open_folder: bool,
    /// Whether an archive goes to the trash once everything is out.
    pub trash: bool,
    /// Whether the files keep their dates and permissions.
    pub keep_attributes: bool,
    /// Whether an archive that grows without measure asks first.
    pub warn_growth: bool,
    /// The format of a new archive.
    #[serde(serialize_with = "as_key")]
    pub format: Format,
    #[serde(serialize_with = "as_key")]
    pub level: Level,
    #[serde(serialize_with = "as_key")]
    pub create_in: CreateIn,
    /// Whether `.DS_Store`, `Thumbs.db` and `desktop.ini` stay out.
    pub skip_system: bool,
    /// Whether what the `.gitignore` of each folder says stays out.
    pub skip_git: bool,
    /// How many threads work at once. Zero is all of them but one.
    pub threads: u32,
    /// Whether Fardo looks for a new version, in the builds with the updater.
    pub check_updates: bool,
    pub log_level: LogLevel,
}

impl Default for Settings {
    fn default() -> Self {
        let fonts = telaio_ui::Fonts::default();
        Settings {
            language: LanguageChoice::default(),
            theme: ThemeChoice::default(),
            color_theme: ColorTheme::Graphite,
            rounded_corners: true,
            ui_font: fonts.ui_family.to_string(),
            ui_font_size: fonts.ui_size,
            extract_in: ExtractIn::default(),
            extract_folder: PathBuf::new(),
            on_conflict: OnConflict::default(),
            own_folder: true,
            open_folder: true,
            trash: false,
            keep_attributes: true,
            warn_growth: true,
            format: Format::Zip,
            level: Level::default(),
            create_in: CreateIn::default(),
            skip_system: true,
            skip_git: false,
            threads: 0,
            check_updates: true,
            log_level: LogLevel::default(),
        }
    }
}

impl Settings {
    /// What stays out of a new archive.
    pub fn skip(&self) -> Skip {
        Skip {
            system: self.skip_system,
            git: self.skip_git,
        }
    }

    /// Tells the engine what it reads by itself.
    pub fn apply_to_engine(&self) {
        fardo_archive::set_threads((self.threads > 0).then_some(self.threads));
    }
}

/// Loads the settings, the defaults for what is missing or wrong.
pub fn load_settings() -> Settings {
    config_dir().map_or_else(Settings::default, |base| read_settings(&base))
}

/// Writes the settings. Failures are logged: the change stays applied for this session.
pub fn save_settings(settings: &Settings) {
    if let Some(base) = config_dir() {
        write_settings(&base, settings);
    }
}

fn write_settings(base: &Path, settings: &Settings) {
    let result = toml::to_string_pretty(settings)
        .map_err(|error| error.to_string())
        .and_then(|text| {
            fs::create_dir_all(base).map_err(|error| error.to_string())?;
            fs::write(base.join(SETTINGS_FILE), text).map_err(|error| error.to_string())
        });
    if let Err(error) = result {
        log::warn!("could not save {SETTINGS_FILE}: {error}");
    }
}

/// The path of the settings file, `None` when the config directory is unknown.
pub fn settings_path() -> Option<PathBuf> {
    config_dir().map(|base| base.join(SETTINGS_FILE))
}

fn read_settings(base: &Path) -> Settings {
    fs::read_to_string(base.join(SETTINGS_FILE))
        .map_or_else(|_| Settings::default(), |content| parse_settings(&content))
}

/// Reads each field on its own: a wrong one falls back to its default instead of discarding the
/// whole file, and an unknown key is ignored.
fn parse_settings(content: &str) -> Settings {
    let mut settings = Settings::default();
    let Ok(table) = content.parse::<toml::Table>() else {
        log::warn!("{SETTINGS_FILE} is not valid TOML, using the defaults");
        return settings;
    };
    let text = |key: &str| table.get(key).and_then(toml::Value::as_str);
    let flag = |key: &str| table.get(key).and_then(toml::Value::as_bool);
    let number = |key: &str, range: RangeInclusive<f32>| {
        let value = table.get(key)?;
        let value = value
            .as_float()
            .or_else(|| value.as_integer().map(|value| value as f64))? as f32;
        value
            .is_finite()
            .then(|| value.clamp(*range.start(), *range.end()))
    };
    fn set<T>(field: &mut T, value: Option<T>) {
        if let Some(value) = value {
            *field = value;
        }
    }
    fn choice<T: Choice>(text: Option<&str>) -> Option<T> {
        text.and_then(T::parse)
    }
    let s = &mut settings;
    set(
        &mut s.language,
        text("language").and_then(LanguageChoice::parse),
    );
    set(&mut s.theme, choice(text("theme")));
    set(
        &mut s.color_theme,
        text("color_theme").and_then(ColorTheme::parse),
    );
    set(&mut s.rounded_corners, flag("rounded_corners"));
    let font = text("ui_font").filter(|name| !name.trim().is_empty());
    set(&mut s.ui_font, font.map(str::to_string));
    set(
        &mut s.ui_font_size,
        number("ui_font_size", UI_FONT_SIZE_RANGE),
    );
    set(&mut s.extract_in, choice(text("extract_in")));
    set(
        &mut s.extract_folder,
        text("extract_folder").map(PathBuf::from),
    );
    set(&mut s.on_conflict, choice(text("on_conflict")));
    set(&mut s.own_folder, flag("own_folder"));
    set(&mut s.open_folder, flag("open_folder"));
    set(&mut s.trash, flag("trash"));
    set(&mut s.keep_attributes, flag("keep_attributes"));
    set(&mut s.warn_growth, flag("warn_growth"));
    set(&mut s.format, choice(text("format")));
    set(&mut s.level, choice(text("level")));
    set(&mut s.create_in, choice(text("create_in")));
    set(&mut s.skip_system, flag("skip_system"));
    set(&mut s.skip_git, flag("skip_git"));
    let threads = table.get("threads").and_then(toml::Value::as_integer);
    set(
        &mut s.threads,
        threads.map(|count| count.clamp(0, MOST_THREADS) as u32),
    );
    set(&mut s.check_updates, flag("check_updates"));
    set(
        &mut s.log_level,
        text("log_level").and_then(LogLevel::parse),
    );
    settings
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn saved_settings_read_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_settings(dir.path()), Settings::default());
        // Every field away from its default, so one that is not read fails here.
        let settings = Settings {
            language: LanguageChoice::parse("gl").unwrap(),
            theme: ThemeChoice::Dark,
            color_theme: ColorTheme::Indigo,
            rounded_corners: false,
            ui_font: "Inter".into(),
            ui_font_size: 15.0,
            extract_in: ExtractIn::Fixed,
            extract_folder: "/data/out".into(),
            on_conflict: OnConflict::KeepBoth,
            own_folder: false,
            open_folder: false,
            trash: true,
            keep_attributes: false,
            warn_growth: false,
            format: Format::Tar(Some(Filter::Xz)),
            level: Level::Maximum,
            create_in: CreateIn::Last,
            skip_system: false,
            skip_git: true,
            threads: 3,
            check_updates: false,
            log_level: LogLevel::Debug,
        };
        write_settings(dir.path(), &settings);
        assert_eq!(read_settings(dir.path()), settings);
    }

    #[test]
    fn a_wrong_field_does_not_discard_the_others() {
        let settings = parse_settings(
            "format = \"7z\"\nlevel = \"enormous\"\nthreads = -4\ntrash = 1\nnew = 1\n",
        );
        assert_eq!(settings.format, Format::SevenZ);
        assert_eq!(settings.level, Level::Normal);
        assert_eq!(settings.threads, 0);
        assert!(!settings.trash);
        assert_eq!(parse_settings("not toml at all"), Settings::default());
    }

    #[test]
    fn every_format_that_can_be_made_can_be_chosen() {
        let named: Vec<Format> = <Format as Choice>::ALL
            .iter()
            .map(|(format, _)| *format)
            .collect();
        assert_eq!(named, Format::CREATABLE);
    }

    #[test]
    fn graphite_is_the_default() {
        assert_eq!(Settings::default().color_theme.key(), "graphite");
    }
}
