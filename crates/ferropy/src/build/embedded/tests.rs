use std::{fs, path::Path};

use super::{CPYTHON, HOST, RUNTIME};

#[test]
fn the_runtime_includes_its_library_root() {
    assert!(RUNTIME.files.iter().any(|(path, _)| *path == "src/lib.rs"));
}

#[test]
fn embedded_crates_retain_license_notices() {
    let parent = tempfile::tempdir().unwrap();
    for embedded in [RUNTIME, CPYTHON, HOST] {
        let dir = embedded.install(parent.path()).unwrap();
        for name in ["LICENSE-MIT", "LICENSE-APACHE", "LICENSE-PYTHON", "NOTICE"] {
            assert_eq!(
                fs::read_to_string(dir.join(name)).unwrap(),
                fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap(),
            );
        }
        fs::remove_file(dir.join("LICENSE-PYTHON")).unwrap();
        assert_eq!(embedded.install(parent.path()).unwrap(), dir);
        assert!(dir.join("LICENSE-PYTHON").is_file());
    }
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
