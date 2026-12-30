//! Sizes, dates and times as text, in the language of the app.

use std::time::Duration;

use chrono::{DateTime, Datelike as _, Local, TimeZone as _, Timelike as _};
use fardo_core::Listing;
use fardo_core::tree::ChangeCount;
use rust_i18n::t;
use telaio_app::number::format_decimal;

use super::locale::plural;

/// A size in powers of 1000, as the file managers of Linux: the number, its decimals and its unit.
fn readable(bytes: u64) -> (f64, usize, &'static str) {
    const UNITS: [(&str, usize); 6] = [
        ("B", 0),
        ("KB", 0),
        ("MB", 1),
        ("GB", 2),
        ("TB", 2),
        ("PB", 2),
    ];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 999.5 would round to 1000 of this unit: it is 1 of the next one.
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let (name, decimals) = UNITS[unit];
    (value, decimals, name)
}

/// `434.5 MB`.
pub fn bytes(bytes: u64) -> String {
    let (value, decimals, unit) = readable(bytes);
    format!("{} {unit}", format_decimal(value, decimals))
}

/// `310 MB/s`.
pub fn rate(bytes_per_second: f64) -> String {
    let (value, decimals, unit) = readable(bytes_per_second as u64);
    // A number that changes twice a second needs no hundredths.
    format!("{} {unit}/s", format_decimal(value, decimals.min(1)))
}

/// `79%` or `79 %`, as each language writes it.
pub fn percent(value: u8) -> String {
    t!("number.percent", value = value).into_owned()
}

/// `2 s left`, `3 min left`.
pub fn time_left(left: Duration) -> String {
    let seconds = left.as_secs_f64().ceil() as usize;
    match seconds {
        0..60 => plural("time.seconds_left", seconds.max(1)),
        60..3600 => plural("time.minutes_left", seconds.div_ceil(60)),
        _ => plural("time.hours_left", seconds.div_ceil(3600)),
    }
}

fn local(seconds: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(seconds, 0).earliest()
}

/// `12 Nov 2026`.
fn day(time: DateTime<Local>) -> String {
    let months = t!("date.months");
    let month = months
        .split(' ')
        .nth(time.month0() as usize)
        .unwrap_or_default();
    format!("{} {month} {}", time.day(), time.year())
}

/// `12 Nov 2026, 9:41`, empty without a date.
pub fn date(seconds: Option<i64>) -> String {
    seconds.and_then(local).map_or_else(String::new, |time| {
        format!("{}, {}:{:02}", day(time), time.hour(), time.minute())
    })
}

/// `Today, 9:12`, `Yesterday, 20:41` or `27 Dec 2026`.
pub fn recent_date(seconds: i64) -> String {
    local(seconds).map_or_else(String::new, |time| relative_date(time, Local::now()))
}

fn relative_date(time: DateTime<Local>, now: DateTime<Local>) -> String {
    let clock = format!("{}:{:02}", time.hour(), time.minute());
    match (now.date_naive() - time.date_naive()).num_days() {
        0 => t!("date.today", time = clock).into_owned(),
        1 => t!("date.yesterday", time = clock).into_owned(),
        _ => day(time),
    }
}

pub fn files(count: usize) -> String {
    plural("count.files", count)
}

/// `RAR 5`, `TAR.GZ`.
fn format_name(listing: &Listing) -> String {
    match listing.version {
        Some(version) => format!("{} {version}", listing.format.label()),
        None => listing.format.label().to_string(),
    }
}

/// What the header says of an archive: `ZIP · 36 files in 3 folders · 434.5 MB, that takes 246.4 MB
/// compressed`. With changes, how many in the place of the sizes. A narrow window has the first
/// part only.
pub fn summary(listing: &Listing, count: (usize, usize), changes: usize, narrow: bool) -> String {
    let mut parts = vec![match listing.parts {
        1 => format_name(listing),
        parts => t!(
            "summary.in_parts",
            format = format_name(listing),
            count = parts
        )
        .into_owned(),
    }];
    let (files, folders) = count;
    parts.push(match folders {
        _ if narrow => self::files(files),
        0 => self::files(files),
        folders => t!(
            "summary.files_in_folders",
            files = self::files(files),
            folders = plural("count.folders", folders)
        )
        .into_owned(),
    });
    let total = listing.total_size();
    if changes > 0 {
        parts.push(plural("summary.unsaved", changes));
    } else if total > 0 {
        parts.push(match narrow {
            true => bytes(total),
            false => t!(
                "summary.sizes",
                size = bytes(total),
                packed = bytes(listing.archive_size)
            )
            .into_owned(),
        });
    } else {
        parts.push(bytes(listing.archive_size));
    }
    parts.join(" · ")
}

/// `1 file added, 1 renamed and 1 that will be removed`.
pub fn changes(count: ChangeCount) -> String {
    let parts: Vec<String> = [
        ("changes.added", count.added),
        ("changes.updated", count.updated),
        ("changes.renamed", count.renamed),
        ("changes.removed", count.removed),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .map(|(key, count)| plural(key, count))
    .collect();
    join(&parts)
}

/// `a, b and c`.
fn join(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => {
            t!("list.and", first = first.join(", "), last = last.as_str()).into_owned()
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn each_size_uses_its_unit() {
        let text = |bytes| {
            let (value, decimals, unit) = readable(bytes);
            format!("{value:.decimals$} {unit}")
        };
        assert_eq!(text(0), "0 B");
        assert_eq!(text(999), "999 B");
        assert_eq!(text(12_300), "12 KB");
        assert_eq!(text(434_510_000), "434.5 MB");
        assert_eq!(text(999_600), "1.0 MB");
        assert_eq!(text(1_690_000_000), "1.69 GB");
    }

    #[test]
    fn dates_near_today_have_a_name() {
        let at = |day, hour| Local.with_ymd_and_hms(2026, 12, day, hour, 5, 0).unwrap();
        let now = at(30, 9);
        assert_eq!(relative_date(at(30, 8), now), "Today, 8:05");
        assert_eq!(relative_date(at(29, 20), now), "Yesterday, 20:05");
        assert_eq!(relative_date(at(27, 20), now), "27 Dec 2026");
        assert_eq!(date(None), "");
    }

    #[test]
    fn the_time_left_is_never_zero() {
        let left = |seconds| time_left(Duration::from_secs_f64(seconds));
        assert_eq!(left(0.0), "1 s left");
        assert_eq!(left(59.2), "1 min left");
        assert_eq!(left(61.0), "2 min left");
        assert_eq!(left(3700.0), "2 h left");
    }

    #[test]
    fn the_changes_are_a_sentence() {
        let count = ChangeCount {
            added: 1,
            updated: 0,
            renamed: 1,
            removed: 2,
        };
        assert_eq!(
            changes(count),
            "1 new file, 1 renamed and 2 that will be removed"
        );
        assert_eq!(changes(ChangeCount::default()), "");
    }
}
