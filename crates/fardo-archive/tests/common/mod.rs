//! What the tests of the engine share.

// Each test file compiles its own copy, and does not use all of it.
#![allow(dead_code, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use fardo_archive::{Answer, Archive, Control, Extracted, Extraction, OnConflict, Result};

/// Runs a program in a folder and returns what it says, or `None` when it is not installed. The CI
/// sets `FARDO_REQUIRE_TOOLS`, so that a test that checks nothing does not pass there.
pub fn tool(folder: &Path, name: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(name)
        .args(arguments)
        .current_dir(folder)
        .output();
    let output = match output {
        Ok(output) => output,
        Err(_) if std::env::var_os("FARDO_REQUIRE_TOOLS").is_none_or(|set| set.is_empty()) => {
            eprintln!("{name} is not installed: not checked");
            return None;
        }
        Err(error) => panic!("{name}: {error}"),
    };
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{name} {arguments:?} failed: {said}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(said)
}

/// Bytes that do not compress.
pub fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut bytes = Vec::with_capacity(len + 8);
    while bytes.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(len);
    bytes
}

/// A folder with a bit of everything: `Obra`.
pub fn sample(root: &Path) -> PathBuf {
    let folder = root.join("Obra");
    let long = folder
        .join("Planos")
        .join("una carpeta con un nombre largo ".repeat(4).trim());
    fs::create_dir_all(&long).unwrap();
    fs::create_dir_all(folder.join("Vacía")).unwrap();
    fs::write(folder.join("Léeme.txt"), "hola\n".repeat(2000)).unwrap();
    fs::write(folder.join("vacío.txt"), "").unwrap();
    fs::write(folder.join("Planos/ruido.bin"), noise(300_000)).unwrap();
    fs::write(long.join("memoria con otro nombre largo.txt"), "memoria").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::os::unix::fs::symlink("../Léeme.txt", folder.join("Planos/enlace")).unwrap();
        fs::write(folder.join("run.sh"), "#!/bin/sh\n").unwrap();
        fs::set_permissions(folder.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    for file in ["Léeme.txt", "Planos/ruido.bin"] {
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_001);
        fs::set_times(folder.join(file), fs::FileTimes::new().set_modified(time)).unwrap();
    }
    folder
}

/// Everything a folder has, to compare it with another one.
pub fn contents(folder: &Path) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path).unwrap();
        let what = if metadata.is_dir() {
            pending.extend(
                fs::read_dir(&path)
                    .unwrap()
                    .map(|child| child.unwrap().path()),
            );
            "folder".to_string()
        } else if metadata.is_symlink() {
            format!("link to {}", fs::read_link(&path).unwrap().display())
        } else {
            let bytes = fs::read(&path).unwrap();
            let sum = bytes.iter().fold(0u64, |sum, byte| {
                sum.wrapping_mul(1_099_511_628_211) ^ u64::from(*byte)
            });
            format!("{} bytes, {sum:x}", bytes.len())
        };
        let name = path.strip_prefix(folder).unwrap().to_string_lossy();
        found.insert(name.replace('\\', "/"), what);
    }
    found
}

/// Opens an archive without a password.
pub fn open(path: &Path) -> Result<Archive> {
    Archive::open(path, None, &Control::new())
}

/// Extracts everything into a folder.
pub fn extract_all(archive: &Archive, folder: &Path) -> Result<Extracted> {
    let targets = fardo_archive::every_target(&archive.listing().entries);
    extract(archive, &targets, folder, OnConflict::Replace)
}

/// Extracts some entries without asking.
pub fn extract(
    archive: &Archive,
    targets: &[Option<String>],
    folder: &Path,
    on_conflict: OnConflict,
) -> Result<Extracted> {
    let extraction = Extraction {
        targets,
        folder,
        on_conflict,
        keep_attributes: true,
        ask: &|_| Answer::Cancel,
    };
    fardo_archive::extract(archive, extraction, &Control::new())
}
