//! Reading the formats that Fardo does not write, and what a stranger can put in an archive.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use common::{contents, extract, extract_all, noise, open, sample, tool};
use fardo_archive::{Answer, Archive, Control, Error, Extraction, OnConflict, extract_one, test};
use fardo_core::{EntryKind, Format};
use pretty_assertions::assert_eq;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// Extracts everything with Fardo.
fn everything(archive: &Archive) -> std::collections::BTreeMap<String, String> {
    let out = tempfile::tempdir().unwrap();
    let extracted = extract_all(archive, out.path()).unwrap();
    assert!(extracted.failed.is_empty(), "{:?}", extracted.failed);
    contents(out.path())
}

#[test]
fn rar_reads_like_unrar() {
    for (name, version, password, parts) in [
        ("rar3_solid.rar", "4", None, 1),
        ("rar5_multifile.rar", "5", None, 1),
        ("rar5_multivol.part1.rar", "5", None, 3),
        ("rar5_multivol.part2.rar", "5", None, 3),
        ("rar5_password_aes.rar", "5", Some("password"), 1),
        ("rar5_header_encrypted.rar", "5", Some("password"), 1),
    ] {
        let path = data(name);
        let archive = Archive::open(&path, password, &Control::new()).unwrap();
        let listing = archive.listing();
        assert_eq!(listing.format, Format::Rar);
        assert_eq!(
            (listing.version, listing.parts),
            (Some(version), parts),
            "{name}"
        );
        assert_eq!(listing.hides_names, name.contains("header"));
        assert!(!archive.can_modify());
        let tested = test(&archive, &Control::new()).unwrap();
        assert!(tested.failed.is_empty(), "{name}: {:?}", tested.failed);
        assert_eq!(tested.good, listing.entries.len(), "{name}");

        let theirs = tempfile::tempdir().unwrap();
        let word = format!("-p{}", password.unwrap_or("-"));
        let first = data(&name.replace("part2", "part1"));
        let arguments = ["x", "-y", &word, first.to_str().unwrap()];
        if tool(theirs.path(), "unrar", &arguments).is_some() {
            assert_eq!(everything(&archive), contents(theirs.path()), "{name}");
        }
    }
}

#[test]
fn a_rar_with_a_password_says_what_it_needs() {
    let open = |name: &str, password| Archive::open(&data(name), password, &Control::new());
    let hidden = "rar5_header_encrypted.rar";
    assert!(matches!(open(hidden, None), Err(Error::PasswordNeeded)));
    assert!(matches!(
        open(hidden, Some("no")),
        Err(Error::WrongPassword)
    ));
    let closed = "rar5_password_aes.rar";
    let archive = open(closed, None).unwrap();
    assert!(matches!(
        test(&archive, &Control::new()),
        Err(Error::PasswordNeeded)
    ));
    assert!(matches!(
        open(closed, Some("no")),
        Err(Error::WrongPassword)
    ));
}

#[test]
fn a_rar_without_a_part_says_which_one() {
    let root = tempfile::tempdir().unwrap();
    for part in [1, 2] {
        let name = format!("a.part{part}.rar");
        let from = data(&format!("rar5_multivol.part{part}.rar"));
        fs::copy(from, root.path().join(name)).unwrap();
    }
    let missing = open(&root.path().join("a.part1.rar"));
    assert!(matches!(missing, Err(Error::MissingPart(_))), "{missing:?}");
}

#[test]
fn the_links_of_a_rar_stay_inside() {
    let archive = open(&data("rar5_flat_links.rar")).unwrap();
    let out = tempfile::tempdir().unwrap();
    let extracted = extract_all(&archive, out.path()).unwrap();
    let names: Vec<&str> = extracted
        .failed
        .iter()
        .map(|failed| archive.listing().entries[failed.entry].path.as_str())
        .collect();
    assert_eq!(names, ["a/abs.txt"]);
    assert!(matches!(extracted.failed[0].error, Error::Outside));
    let read = |path: &str| fs::read_to_string(out.path().join(path)).unwrap();
    assert_eq!(read("b/hard.txt"), "target\n");
    assert_eq!(read("b/copy.txt"), "target\n");
    #[cfg(unix)]
    assert_eq!(read("a/sym.txt"), "target\n");
}

#[test]
fn an_iso_reads_like_xorriso_wrote_it() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    for (name, extra) in [("rock.iso", "-R"), ("joliet.iso", "-J")] {
        let long = ["-joliet-long"];
        let mut arguments = vec!["-as", "mkisofs", "-quiet", "-o", name, extra];
        arguments.extend(long.iter().filter(|_| extra == "-J"));
        arguments.extend(["-graft-points", "Obra=Obra"]);
        if tool(root.path(), "xorriso", &arguments).is_none() {
            return;
        }
        let archive = open(&root.path().join(name)).unwrap();
        assert_eq!(archive.listing().format, Format::Iso);
        let out = tempfile::tempdir().unwrap();
        extract_all(&archive, out.path()).unwrap();
        let mut expected = contents(&folder);
        let mut found = contents(&out.path().join("Obra"));
        if extra == "-J" {
            // Joliet has no links, and its names have 103 letters at most.
            for list in [&mut expected, &mut found] {
                list.retain(|path, what| !what.starts_with("link") && !path.contains("nombre"));
            }
        }
        assert_eq!(found, expected, "{name}");
    }
}

#[test]
fn a_cabinet_gives_its_files() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.cab");
    let files = [
        ("setup.inf", vec![b'x'; 70_000]),
        ("bin\\app.exe", noise(90_000)),
    ];
    let mut builder = cab::CabinetBuilder::new();
    let folder = builder.add_folder(cab::CompressionType::MsZip);
    for (name, _) in &files {
        folder.add_file(*name);
    }
    let mut writer = builder.build(fs::File::create(&path).unwrap()).unwrap();
    for (_, bytes) in &files {
        let mut file = writer.next_file().unwrap().unwrap();
        file.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    let archive = open(&path).unwrap();
    assert_eq!(archive.listing().format, Format::Cab);
    let out = tempfile::tempdir().unwrap();
    extract_all(&archive, out.path()).unwrap();
    assert!(fs::read(out.path().join("setup.inf")).unwrap() == files[0].1);
    assert!(fs::read(out.path().join("bin/app.exe")).unwrap() == files[1].1);
    let theirs = tempfile::tempdir().unwrap();
    let arguments = ["-q", path.to_str().unwrap()];
    if tool(theirs.path(), "cabextract", &arguments).is_some() {
        assert_eq!(contents(out.path()), contents(theirs.path()));
    }
}

#[test]
fn the_packages_of_linux_give_their_files() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    // A `.deb`: an `ar` with two TAR.
    fs::write(root.path().join("debian-binary"), "2.0\n").unwrap();
    fs::write(root.path().join("control"), "Package: obra\n").unwrap();
    let steps = [
        ("bsdtar", vec!["-czf", "control.tar.gz", "./control"]),
        ("bsdtar", vec!["-cJf", "data.tar.xz", "./Obra"]),
        (
            "ar",
            vec![
                "rc",
                "a.deb",
                "debian-binary",
                "control.tar.gz",
                "data.tar.xz",
            ],
        ),
    ];
    for (name, arguments) in &steps {
        if tool(root.path(), name, arguments).is_none() {
            return;
        }
    }
    let archive = open(&root.path().join("a.deb")).unwrap();
    assert_eq!(archive.listing().format, Format::Deb);
    let out = tempfile::tempdir().unwrap();
    let extracted = extract_all(&archive, out.path()).unwrap();
    assert!(extracted.failed.is_empty(), "{:?}", extracted.failed);
    let found = fs::read_dir(out.path()).unwrap().count();
    let root_of_files = [out.path().join("Obra"), out.path().join("data/Obra")]
        .into_iter()
        .find(|folder| folder.exists());
    assert_eq!(
        contents(&root_of_files.unwrap()),
        contents(&folder),
        "{found}"
    );

    // A `.rpm`: its lead, two headers without anything, and a compressed `cpio`.
    let arguments = ["--format=newc", "--zstd", "-cf", "files.cpio.zst", "./Obra"];
    if tool(root.path(), "bsdtar", &arguments).is_none() {
        return;
    }
    let mut package = vec![0u8; 96];
    package[..4].copy_from_slice(b"\xed\xab\xee\xdb");
    for _ in 0..2 {
        package.extend_from_slice(b"\x8e\xad\xe8\x01\0\0\0\0\0\0\0\0\0\0\0\0");
    }
    package.extend(fs::read(root.path().join("files.cpio.zst")).unwrap());
    fs::write(root.path().join("a.rpm"), package).unwrap();
    let archive = open(&root.path().join("a.rpm")).unwrap();
    assert_eq!(archive.listing().format, Format::Rpm);
    let out = tempfile::tempdir().unwrap();
    let extracted = extract_all(&archive, out.path()).unwrap();
    assert!(extracted.failed.is_empty(), "{:?}", extracted.failed);
    assert_eq!(contents(&out.path().join("Obra")), contents(&folder));
}

#[test]
fn a_file_alone_loses_its_extension() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("log.txt.gz");
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(b"hello").unwrap();
    fs::write(&path, encoder.finish().unwrap()).unwrap();
    let archive = open(&path).unwrap();
    assert!(matches!(archive.listing().format, Format::Single(_)));
    let out = tempfile::tempdir().unwrap();
    extract_all(&archive, out.path()).unwrap();
    assert_eq!(fs::read(out.path().join("log.txt")).unwrap(), b"hello");
}

/// A ZIP with the paths a stranger wants.
fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    fs::write(path, writer.finish().unwrap().into_inner()).unwrap();
}

#[test]
fn nothing_leaves_the_folder() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.zip");
    let files: [(&str, &[u8]); 5] = [
        ("../out.txt", b"bad"),
        ("/tmp/fardo-out.txt", b"bad"),
        ("a/../../out.txt", b"bad"),
        ("C:\\out.txt", b"bad"),
        ("good.txt", b"good"),
    ];
    zip_of(&path, &files);
    let archive = open(&path).unwrap();
    assert_eq!(archive.listing().blocked(), 2);
    let folder = root.path().join("deep/down");
    // The root of the disk is the folder, as in every other program.
    let extracted = extract_all(&archive, &folder).unwrap();
    assert_eq!(extracted.files, 3);
    // Even when somebody asks for them.
    let asked: Vec<_> = files
        .iter()
        .map(|(name, _)| Some(name.replace('\\', "/")))
        .collect();
    let extracted = extract(&archive, &asked, &folder, OnConflict::Replace).unwrap();
    assert_eq!((extracted.files, extracted.failed.len()), (3, 2));
    let names: Vec<_> = contents(&folder).into_keys().collect();
    assert_eq!(
        names,
        ["", "good.txt", "out.txt", "tmp", "tmp/fardo-out.txt"]
    );
    assert_eq!(fs::read_dir(root.path().join("deep")).unwrap().count(), 1);
    assert!(!Path::new("/tmp/fardo-out.txt").exists());
}

#[cfg(unix)]
#[test]
fn a_link_is_never_written_through() {
    // The link goes first, and then a file whose folder is the link.
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    builder.append_link(&mut link, "door", &outside).unwrap();
    let mut link = tar::Header::new_gnu();
    link.set_entry_type(tar::EntryType::Symlink);
    link.set_size(0);
    builder.append_link(&mut link, "near", "door").unwrap();
    for name in ["door/file.txt", "near/file.txt"] {
        let mut file = tar::Header::new_gnu();
        file.set_size(3);
        file.set_mode(0o644);
        builder.append_data(&mut file, name, &b"bad"[..]).unwrap();
    }
    let path = root.path().join("a.tar");
    fs::write(&path, builder.into_inner().unwrap()).unwrap();
    let out = root.path().join("out");
    let archive = open(&path).unwrap();
    let extracted = extract_all(&archive, &out).unwrap();
    assert_eq!(extracted.files, 2);
    assert_eq!(extracted.failed.len(), 2);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    assert!(out.join("door").symlink_metadata().unwrap().is_dir());

    // And one that was already on the disk is replaced, not followed.
    let mine = root.path().join("mine.txt");
    fs::write(&mine, "mine").unwrap();
    let out = root.path().join("again");
    fs::create_dir(&out).unwrap();
    std::os::unix::fs::symlink(&mine, out.join("good.txt")).unwrap();
    let path = root.path().join("b.zip");
    zip_of(&path, &[("good.txt", b"good")]);
    extract_all(&open(&path).unwrap(), &out).unwrap();
    assert_eq!(fs::read_to_string(&mine).unwrap(), "mine");
    assert_eq!(fs::read_to_string(out.join("good.txt")).unwrap(), "good");
}

#[test]
fn a_file_that_is_there_waits_for_an_answer() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.zip");
    zip_of(
        &path,
        &[
            ("a.txt", b"new a"),
            ("b.txt", b"new b"),
            ("c.txt", b"new c"),
            ("d.txt", b"new d"),
        ],
    );
    let archive = open(&path).unwrap();
    let targets = fardo_archive::every_target(&archive.listing().entries);
    let run = |answers: &[Answer]| {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(folder.path().join(name), "old").unwrap();
        }
        let answers = Mutex::new(answers.iter().copied());
        let asked = Mutex::new(Vec::new());
        let ask = |conflict: fardo_archive::Conflict| {
            assert_eq!(conflict.size, 3);
            asked
                .lock()
                .unwrap()
                .push((conflict.entry, conflict.others));
            answers.lock().unwrap().next().unwrap()
        };
        let extraction = Extraction {
            targets: &targets,
            folder: folder.path(),
            on_conflict: OnConflict::Ask,
            keep_attributes: true,
            ask: &ask,
        };
        let extracted = fardo_archive::extract(&archive, extraction, &Control::new());
        let read = |name: &str| fs::read_to_string(folder.path().join(name)).unwrap_or_default();
        let files = ["a.txt", "b.txt", "c.txt", "d.txt", "a (2).txt"].map(read);
        (extracted, asked.into_inner().unwrap(), files.join(","))
    };
    let answer = |action, all| Answer::Do { action, all };
    let (extracted, asked, files) = run(&[
        answer(OnConflict::KeepBoth, false),
        answer(OnConflict::Replace, false),
        answer(OnConflict::Skip, false),
    ]);
    assert_eq!(asked, [(0, 2), (1, 1), (2, 0)]);
    assert_eq!(files, "old,new b,old,new d,new a");
    assert_eq!(extracted.unwrap().skipped, 1);
    let (_, asked, files) = run(&[answer(OnConflict::Replace, true)]);
    assert_eq!(
        (asked.len(), files.as_str()),
        (1, "new a,new b,new c,new d,")
    );
    let (extracted, _, files) = run(&[answer(OnConflict::Skip, false), Answer::Cancel]);
    assert!(matches!(extracted, Err(Error::Cancelled)));
    assert_eq!(files, "old,old,old,,");
}

#[test]
fn a_damaged_file_does_not_stop_the_others() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.zip");
    let (first, second) = (noise(5000), noise(9000));
    zip_of(
        &path,
        &[("a.bin", &first), ("b.bin", &second), ("c.txt", b"fine")],
    );
    let mut bytes = fs::read(&path).unwrap();
    bytes[1000] ^= 0xff;
    fs::write(&path, &bytes).unwrap();
    let archive = open(&path).unwrap();
    let tested = test(&archive, &Control::new()).unwrap();
    assert_eq!((tested.good, tested.failed.len()), (2, 1));
    assert_eq!(tested.failed[0].entry, 0);
    let out = tempfile::tempdir().unwrap();
    let extracted = extract_all(&archive, out.path()).unwrap();
    assert_eq!((extracted.files, extracted.failed.len()), (2, 1));
    // Half of it does not stay.
    assert!(!out.path().join("a.bin").exists());

    // The archive that was opened is not this one any more.
    fs::write(&path, "other").unwrap();
    assert!(!archive.is_current());
    assert!(matches!(
        extract_all(&archive, out.path()),
        Err(Error::Changed)
    ));
    assert!(matches!(open(&path), Err(Error::NotAnArchive)));
}

/// A TAR with two files, whole: 512 bytes of header and 512 of content each one, and its end.
fn two_files() -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for name in ["a.txt", "b.txt"] {
        let mut file = tar::Header::new_gnu();
        file.set_size(3);
        file.set_mode(0o644);
        builder.append_data(&mut file, name, &b"abc"[..]).unwrap();
    }
    builder.into_inner().unwrap()
}

#[test]
fn a_tar_that_is_cut_says_it() {
    let root = tempfile::tempdir().unwrap();
    let whole = two_files();
    let path = root.path().join("a.tar");
    for (len, files, truncated) in [
        (whole.len(), 2, false),
        // One block of zeros is enough: some programs write only one.
        (2048 + 512, 2, false),
        (2048, 2, true),
        (1024, 1, true),
        // In the middle of a header.
        (1024 + 100, 1, true),
    ] {
        fs::write(&path, &whole[..len]).unwrap();
        let archive = open(&path).unwrap();
        let listing = archive.listing();
        assert_eq!(
            (listing.entries.len(), listing.truncated),
            (files, truncated),
            "{len}"
        );
        assert_eq!(archive.can_modify(), !truncated, "{len}");
        let out = tempfile::tempdir().unwrap();
        let extracted = extract_all(&archive, out.path()).unwrap();
        assert!(extracted.failed.is_empty(), "{len}");
        assert_eq!(
            (extracted.files, extracted.ends_badly),
            (files, truncated),
            "{len}"
        );
    }
}

#[test]
fn a_compressed_tar_without_its_end_is_whole() {
    // Its compression says whether it is cut, and some programs never write the end.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.tar.gz");
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    packed.write_all(&two_files()[..2048]).unwrap();
    fs::write(&path, packed.finish().unwrap()).unwrap();
    let archive = open(&path).unwrap();
    assert_eq!(archive.listing().entries.len(), 2);
    assert!(!archive.listing().truncated);
    assert!(!test(&archive, &Control::new()).unwrap().ends_badly);
}

#[test]
fn one_file_goes_where_it_is_asked() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a.zip");
    zip_of(&path, &[("a/b/c.txt", b"one"), ("d.txt", b"two")]);
    let archive = open(&path).unwrap();
    let file = extract_one(&archive, 0, &root.path().join("open"), &Control::new()).unwrap();
    assert_eq!(file, root.path().join("open/c.txt"));
    assert_eq!(fs::read(file).unwrap(), b"one");
    assert_eq!(archive.listing().entries[1].kind, EntryKind::File);
}
