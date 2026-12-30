//! Changing archives that already exist.

#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::Path;

use common::{contents, extract_all, noise, open, sample, tool};
use fardo_archive::{Archive, Control, Error, Recipe, Skip, create, incoming, modify};
use fardo_core::tree::Update;
use fardo_core::{ArchiveTree, Filter, Format, Level};
use pretty_assertions::assert_eq;

fn node(tree: &ArchiveTree, archive: &Archive, path: &str) -> fardo_core::NodeId {
    let entries = &archive.listing().entries;
    let entry = entries
        .iter()
        .position(|entry| entry.path.trim_end_matches('/') == path)
        .unwrap_or_else(|| panic!("{path} is not in the archive"));
    tree.node_of(entry).unwrap()
}

#[test]
fn every_change_is_written_and_the_rest_stays() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    fs::write(folder.join("quitar.txt"), "fuera").unwrap();
    let extra = root.path().join("nuevo");
    fs::create_dir(&extra).unwrap();
    fs::write(extra.join("dentro.txt"), "nuevo").unwrap();
    fs::write(root.path().join("otro.bin"), noise(50_000)).unwrap();

    // What it should be at the end.
    let expected = tempfile::tempdir().unwrap();
    let there = sample(expected.path());
    fs::rename(there.join("Planos"), there.join("Dibujos")).unwrap();
    fs::write(there.join("Léeme.txt"), noise(50_000)).unwrap();
    fs::create_dir(there.join("Dibujos/nuevo")).unwrap();
    fs::write(there.join("Dibujos/nuevo/dentro.txt"), "nuevo").unwrap();
    fs::create_dir(there.join("Notas")).unwrap();

    for (name, format, password, hide_names) in [
        ("a.zip", Format::Zip, None, false),
        ("b.zip", Format::Zip, Some("clave"), false),
        ("a.7z", Format::SevenZ, None, false),
        ("b.7z", Format::SevenZ, Some("clave"), false),
        ("c.7z", Format::SevenZ, Some("clave"), true),
        ("a.tar", Format::Tar(None), None, false),
        ("a.tar.gz", Format::Tar(Some(Filter::Gzip)), None, false),
        ("a.tar.zst", Format::Tar(Some(Filter::Zstd)), None, false),
    ] {
        let path = root.path().join(name);
        let recipe = Recipe {
            password: password.map(str::to_string),
            hide_names,
            ..Recipe::new(format)
        };
        create(
            std::slice::from_ref(&folder),
            &path,
            &recipe,
            false,
            &Control::new(),
        )
        .unwrap();
        let archive = Archive::open(&path, password, &Control::new()).unwrap();
        assert!(archive.can_modify(), "{name}");
        let mut tree = ArchiveTree::new(archive.listing());
        let planos = node(&tree, &archive, "Obra/Planos");
        let obra = node(&tree, &archive, "Obra");
        tree.add(
            Some(planos),
            vec![incoming(&extra, Skip::default(), &Control::new()).unwrap()],
        );
        tree.rename(planos, "Dibujos").unwrap();
        tree.remove(&[node(&tree, &archive, "Obra/quitar.txt")]);
        tree.new_folder(Some(obra), "Notas");
        tree.update(
            node(&tree, &archive, "Obra/Léeme.txt"),
            Update {
                source: root.path().join("otro.bin"),
                size: 50_000,
                modified: None,
            },
        );
        let control = Control::new();
        let saved = modify(&archive, &tree.plan(), Level::Normal, &control).unwrap();
        assert_eq!(saved.paths.len(), 1);
        assert!(saved.skipped.is_empty());
        assert!(!archive.is_current());

        let again = Archive::open(&path, password, &Control::new()).unwrap();
        assert_eq!(again.listing().is_encrypted(), password.is_some());
        assert_eq!(again.listing().hides_names, hide_names);
        let out = tempfile::tempdir().unwrap();
        let extracted = extract_all(&again, out.path()).unwrap();
        assert!(
            extracted.failed.is_empty(),
            "{name}: {:?}",
            extracted.failed
        );
        assert_eq!(contents(out.path()), contents(expected.path()), "{name}");

        let theirs = tempfile::tempdir().unwrap();
        let file = path.to_str().unwrap();
        let word = format!("-p{}", password.unwrap_or_default());
        let read = match format {
            Format::Tar(_) => tool(theirs.path(), "bsdtar", &["-xpf", file]),
            _ => tool(theirs.path(), "7z", &["x", "-y", "-snld", &word, file]),
        };
        if read.is_some() {
            assert_eq!(contents(theirs.path()), contents(expected.path()), "{name}");
        }
    }
}

#[test]
fn what_other_programs_wrote_can_be_changed() {
    let root = tempfile::tempdir().unwrap();
    sample(root.path());
    fs::hard_link(
        root.path().join("Obra/Léeme.txt"),
        root.path().join("Obra/igual.txt"),
    )
    .unwrap();
    let steps: [(&str, &str, &[&str]); 5] = [
        ("a.7z", "7z", &["a", "-y", "-snl", "a.7z", "Obra"]),
        ("a.zip", "7z", &["a", "-y", "-snl", "a.zip", "Obra"]),
        (
            "pax.tar.xz",
            "bsdtar",
            &["--format=pax", "-cJf", "pax.tar.xz", "Obra"],
        ),
        (
            "gnu.tar",
            "bsdtar",
            &["--format=gnutar", "-cf", "gnu.tar", "Obra"],
        ),
        (
            "ustar.tar",
            "bsdtar",
            &["--format=ustar", "-cf", "ustar.tar", "Obra"],
        ),
    ];
    for (name, program, arguments) in steps {
        if tool(root.path(), program, arguments).is_none() {
            continue;
        }
        let path = root.path().join(name);
        let archive = open(&path).unwrap();
        let mut tree = ArchiveTree::new(archive.listing());
        tree.rename(
            node(&tree, &archive, "Obra/Planos"),
            "Un nombre bastante más largo que antes",
        )
        .unwrap();
        tree.remove(&[node(&tree, &archive, "Obra/vacío.txt")]);
        modify(&archive, &tree.plan(), Level::Normal, &Control::new()).unwrap();

        let mut expected = contents(&root.path().join("Obra"));
        expected.remove("vacío.txt");
        let expected: std::collections::BTreeMap<_, _> = expected
            .into_iter()
            .map(|(path, what)| match path.strip_prefix("Planos") {
                Some(rest) => (
                    format!("Un nombre bastante más largo que antes{rest}"),
                    what,
                ),
                None => (path, what),
            })
            .collect();
        for program in ["fardo", if name.contains("tar") { "bsdtar" } else { "7z" }] {
            let out = tempfile::tempdir().unwrap();
            let file = path.to_str().unwrap();
            match program {
                "fardo" => {
                    let extracted = extract_all(&open(&path).unwrap(), out.path()).unwrap();
                    assert!(
                        extracted.failed.is_empty(),
                        "{name}: {:?}",
                        extracted.failed
                    );
                }
                "7z" => drop(tool(out.path(), "7z", &["x", "-y", "-snld", file])),
                _ => drop(tool(out.path(), "bsdtar", &["-xpf", file])),
            }
            assert_eq!(
                contents(&out.path().join("Obra")),
                expected,
                "{name} {program}"
            );
        }
    }
}

#[test]
fn the_original_stays_when_it_does_not_finish() {
    let root = tempfile::tempdir().unwrap();
    let folder = sample(root.path());
    for (name, format) in [
        ("a.zip", Format::Zip),
        ("a.7z", Format::SevenZ),
        ("a.tar.gz", Format::Tar(Some(Filter::Gzip))),
    ] {
        let path = root.path().join(name);
        create(
            std::slice::from_ref(&folder),
            &path,
            &Recipe::new(format),
            false,
            &Control::new(),
        )
        .unwrap();
        let before = fs::read(&path).unwrap();
        let archive = open(&path).unwrap();
        let mut tree = ArchiveTree::new(archive.listing());
        tree.remove(&[node(&tree, &archive, "Obra/Léeme.txt")]);
        let control = Control::new();
        control.cancel();
        let saved = modify(&archive, &tree.plan(), Level::Normal, &control);
        assert!(matches!(saved, Err(Error::Cancelled)), "{name}: {saved:?}");
        // A file that is not there any more does not go in silence.
        tree.add(
            None,
            vec![incoming(&folder.join("vacío.txt"), Skip::default(), &Control::new()).unwrap()],
        );
        fs::rename(folder.join("vacío.txt"), folder.join("v")).unwrap();
        let saved = modify(&archive, &tree.plan(), Level::Normal, &Control::new());
        assert!(
            matches!(saved, Err(Error::Unreadable(_))),
            "{name}: {saved:?}"
        );
        fs::rename(folder.join("v"), folder.join("vacío.txt")).unwrap();
        assert!(fs::read(&path).unwrap() == before, "{name}");
    }
    assert_eq!(hidden_files(root.path()), 0);
}

fn hidden_files(folder: &Path) -> usize {
    fs::read_dir(folder)
        .unwrap()
        .filter(|file| {
            let name = file.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with('.')
        })
        .count()
}
