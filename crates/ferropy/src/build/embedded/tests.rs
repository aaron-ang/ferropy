use std::{fs, path::Path};

use super::{HOST, RUNTIME};

#[test]
fn the_runtime_includes_its_library_root() {
    assert!(RUNTIME.files.iter().any(|(path, _)| *path == "src/lib.rs"));
}

#[test]
fn a_late_installer_preserves_the_copy_another_build_is_using() {
    let parent = tempfile::tempdir().unwrap();
    // Both builds missed the cache. The first finishes installing the host
    // and starts using it before the second resumes.
    let dir = HOST.install(parent.path()).unwrap();
    let lockfile = dir.join("Cargo.lock");
    fs::write(&lockfile, "in use").unwrap();

    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    HOST.install_missing(parent.path(), &dir, &manifest)
        .unwrap();
    assert_eq!(fs::read_to_string(lockfile).unwrap(), "in use");
}

#[test]
fn reinstalls_a_pruned_host() {
    let parent = tempfile::tempdir().unwrap();
    let dir = HOST.install(parent.path()).unwrap();
    let script = dir.join("build.rs");
    fs::remove_file(&script).unwrap();

    assert_eq!(HOST.install(parent.path()).unwrap(), dir);
    assert!(script.is_file());
}

#[test]
fn the_host_names_its_installed_dependencies() {
    let parent = tempfile::tempdir().unwrap();
    let host = HOST.install(parent.path()).unwrap();
    let manifest: toml::Table = fs::read_to_string(host.join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let cpython = manifest["dependencies"]["ferropy-cpython"]["path"]
        .as_str()
        .unwrap();
    let manifest: toml::Table = fs::read_to_string(Path::new(cpython).join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let runtime = manifest["dependencies"]["ferropy-runtime"]["path"]
        .as_str()
        .unwrap();
    assert!(Path::new(runtime).join("src/lib.rs").is_file());
}
