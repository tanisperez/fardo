//! Making archives, and reading them back with Fardo and with the programs of each format.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::Path;

use common::{contents, extract_all, noise, open, sample, tool};
use fardo_archive::{Archive, Control, Error, Recipe, convert, create, test};
use fardo_core::{Filter, Format, Level};
use pretty_assertions::assert_eq;

const FORMATS: [(&str, Format); 7] = [
    ("a.zip", Format::Zip),
    ("a.7z", Format::SevenZ),
    ("a.tar", Format::Tar(None)),
    ("a.tar.gz", Format::Tar(Some(Filter::Gzip))),
    ("a.tar.xz", Format::Tar(Some(Filter::Xz))),
    ("a.tar.zst", Format::Tar(Some(Filter::Zstd))),
    ("a.tar.bz2", Format::Tar(Some(Filter::Bzip2))),
];

fn recipe(format: Format, password: Option<&str>) -> Recipe {
    Recipe {
        password: password.map(str::to_string),
        ..Recipe::new(format)
    }
}

/// Extracts with a program that is not Fardo, and compares.
fn others_read_it(archive: &Path, folder: &Path, password: Option<&str>) {
    let root = tempfile::tempdir().unwrap();
    let name = archive.to_str().unwrap();
    let password = password.map(|password| format!("-p{password}"));
    let read = match name.contains(".tar") {
        true => tool(root.path(), "bsdtar", &["-xpf", name]),
        false => {
            // `-snld` because 7-Zip does not make the links that go up.
            let mut arguments = vec!["x", "-y", "-snld", name];
            arguments.extend(password.as_deref());
            tool(root.path(), "7z", &arguments)
        }
    };
    if read.is_some() {
        assert_eq!(
            contents(&root.path().join("Obra")),
            contents(folder),
            "{name}"
        );
    }
}

#[test]
fn every_format_gives_back_what_it_got() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    for (name, format) in FORMATS {
        let target = root.path().join(name);
        let control = Control::new();
        let created = create(
            std::slice::from_ref(&folder),
            &target,
            &recipe(format, None),
            false,
            &control,
        )
        .unwrap();
        assert_eq!(created.paths, std::slice::from_ref(&target));
        assert_eq!(created.size, target.metadata().unwrap().len(), "{name}");
        assert_eq!(control.progress().done, control.progress().total);

        let archive = open(&target).unwrap();
        assert_eq!(archive.listing().format, format);
        let tested = test(&archive, &Control::new()).unwrap();
        assert!(tested.failed.is_empty(), "{name}: {:?}", tested.failed);

        let out = tempfile::tempdir().unwrap();
        let extracted = extract_all(&archive, out.path()).unwrap();
        assert!(
            extracted.failed.is_empty(),
            "{name}: {:?}",
            extracted.failed
        );
        assert_eq!(extracted.files, created.files, "{name}");
        assert_eq!(
            contents(&out.path().join("Obra")),
            contents(&folder),
            "{name}"
        );
        let date = |folder: &Path| folder.join("Léeme.txt").metadata().unwrap().modified();
        assert_eq!(
            date(&out.path().join("Obra")).unwrap(),
            date(&folder).unwrap(),
            "{name}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let script = out.path().join("Obra/run.sh").metadata().unwrap();
            assert_eq!(script.permissions().mode() & 0o111, 0o111, "{name}");
        }
        others_read_it(&target, &folder, None);
    }
}

#[test]
fn a_password_closes_zip_and_7z() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    for (name, format, hide_names) in [
        ("a.zip", Format::Zip, false),
        ("a.7z", Format::SevenZ, false),
        ("b.7z", Format::SevenZ, true),
    ] {
        // A zip does not say how its password is written, and 7-Zip on Windows does not use UTF-8.
        let word = match cfg!(windows) && format == Format::Zip {
            true => "password 1",
            false => "contraseña 1",
        };
        let target = root.path().join(name);
        let recipe = Recipe {
            hide_names,
            ..recipe(format, Some(word))
        };
        create(
            std::slice::from_ref(&folder),
            &target,
            &recipe,
            false,
            &Control::new(),
        )
        .unwrap();
        let without = open(&target);
        if hide_names {
            assert!(matches!(without, Err(Error::PasswordNeeded)), "{name}");
        } else {
            let archive = without.unwrap();
            assert!(archive.listing().is_encrypted());
            let out = tempfile::tempdir().unwrap();
            let extracted = extract_all(&archive, out.path());
            assert!(matches!(extracted, Err(Error::PasswordNeeded)), "{name}");
            assert!(matches!(
                test(&archive, &Control::new()),
                Err(Error::PasswordNeeded)
            ));
        }
        let wrong = Archive::open(&target, Some("otra"), &Control::new());
        assert!(
            matches!(wrong, Err(Error::WrongPassword)),
            "{name}: {wrong:?}"
        );

        let archive = Archive::open(&target, Some(word), &Control::new()).unwrap();
        assert_eq!(archive.listing().hides_names, hide_names);
        let out = tempfile::tempdir().unwrap();
        let extracted = extract_all(&archive, out.path()).unwrap();
        assert!(
            extracted.failed.is_empty(),
            "{name}: {:?}",
            extracted.failed
        );
        assert_eq!(
            contents(&out.path().join("Obra")),
            contents(&folder),
            "{name}"
        );
        others_read_it(&target, &folder, Some(word));
    }
    let refused = create(
        &[folder],
        &root.path().join("a.tar"),
        &recipe(Format::Tar(None), Some("password")),
        false,
        &Control::new(),
    );
    assert!(matches!(refused, Err(Error::Unsupported(_))));
}

#[test]
fn a_split_archive_opens_from_any_part() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    for (name, format) in FORMATS {
        let target = root.path().join(name);
        let recipe = Recipe {
            part_size: Some(100_000),
            ..recipe(format, None)
        };
        let created = create(
            std::slice::from_ref(&folder),
            &target,
            &recipe,
            false,
            &Control::new(),
        )
        .unwrap();
        assert!(created.paths.len() >= 4, "{name}");
        assert!(!target.exists());
        let archive = open(&created.paths[1]).unwrap();
        assert_eq!(archive.listing().parts, created.paths.len());
        assert!(!archive.can_modify());
        let out = tempfile::tempdir().unwrap();
        extract_all(&archive, out.path()).unwrap();
        assert_eq!(
            contents(&out.path().join("Obra")),
            contents(&folder),
            "{name}"
        );
        if !name.contains(".tar") {
            others_read_it(&created.paths[0], &folder, None);
        }
        // Without its last part, it says so.
        fs::remove_file(created.paths.last().unwrap()).unwrap();
        let broken = open(&created.paths[0]).and_then(|archive| test(&archive, &Control::new()));
        assert!(
            broken.is_err() || broken.is_ok_and(|test| test.ends_badly || !test.failed.is_empty()),
            "{name}"
        );
    }
}

#[test]
fn many_files_keep_their_order_and_their_bytes() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("muchos");
    fs::create_dir(&folder).unwrap();
    for number in 0..700usize {
        fs::write(folder.join(format!("{number:04}")), noise(number * 37)).unwrap();
    }
    fs::write(folder.join("0350 grande"), noise(17 << 20)).unwrap();
    for (name, format) in [("a.zip", Format::Zip), ("a.7z", Format::SevenZ)] {
        for level in [Level::Fastest, Level::Normal] {
            let target = root.path().join(name);
            let recipe = Recipe {
                level,
                ..recipe(format, None)
            };
            create(
                std::slice::from_ref(&folder),
                &target,
                &recipe,
                true,
                &Control::new(),
            )
            .unwrap();
            let archive = open(&target).unwrap();
            let out = tempfile::tempdir().unwrap();
            let extracted = extract_all(&archive, out.path()).unwrap();
            assert!(extracted.failed.is_empty());
            assert_eq!(contents(&out.path().join("muchos")), contents(&folder));
        }
    }
}

#[test]
fn nothing_is_left_when_it_does_not_finish() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    for (name, format) in FORMATS {
        let target = root.path().join(name);
        let control = Control::new();
        control.cancel();
        let created = create(
            std::slice::from_ref(&folder),
            &target,
            &recipe(format, None),
            false,
            &control,
        );
        assert!(matches!(created, Err(Error::Cancelled)), "{name}");
    }
    fs::write(root.path().join("a.zip"), "mine").unwrap();
    let created = create(
        &[folder],
        &root.path().join("a.zip"),
        &recipe(Format::Zip, None),
        false,
        &Control::new(),
    );
    assert!(matches!(created, Err(Error::Exists)));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn what_a_killed_task_left_is_not_in_the_next_archive() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    let inside = folder.join("Planos/.old.zip.001.fardo-part");
    let beside = folder.join(".a.zip.002.fardo-part");
    let hour = std::time::Duration::from_secs(3600);
    for path in [&inside, &beside] {
        let file = fs::File::create_new(path).unwrap();
        file.set_modified(std::time::SystemTime::now() - hour)
            .unwrap();
    }
    let target = folder.join("a.zip");
    let recipe = recipe(Format::Zip, None);
    create(
        std::slice::from_ref(&folder),
        &target,
        &recipe,
        false,
        &Control::new(),
    )
    .unwrap();
    let archive = open(&target).unwrap();
    let listing = archive.listing();
    assert!(!listing.entries.is_empty());
    assert!(!listing.entries.iter().any(|e| e.path.contains("fardo")));
    // Only the folder of the archive is cleaned: the others are not where Fardo writes.
    assert!(inside.exists() && !beside.exists());
}

#[test]
fn a_rar_becomes_a_7z() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let root = tempfile::tempdir().unwrap();
    let archive = open(&data.join("rar5_multifile.rar")).unwrap();
    let target = root.path().join("a.7z");
    let (created, failed) = convert(
        &archive,
        &target,
        &recipe(Format::SevenZ, None),
        false,
        &Control::new(),
    )
    .unwrap();
    assert_eq!((created.files, failed.len()), (3, 0));
    let out = tempfile::tempdir().unwrap();
    extract_all(&open(&target).unwrap(), out.path()).unwrap();
    let from_rar = tempfile::tempdir().unwrap();
    extract_all(&archive, from_rar.path()).unwrap();
    assert_eq!(contents(out.path()), contents(from_rar.path()));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}
