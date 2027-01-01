#[cfg(unix)]
use std::os::unix::fs as unix_fs;
use std::{
    ffi::OsStr,
    fs::{self, File},
    path::Path,
};

use super::Directory;

// A directory and lock file as a process leaves them when it is killed
// while it still owns them.
fn abandoned(parent: &Path, name: &str, executable: &str) -> File {
    let dir = parent.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(executable), b"program").unwrap();
    let lock = dir.with_extension("lock");
    fs::write(&lock, executable).unwrap();
    File::options().write(true).open(lock).unwrap()
}

#[test]
fn creating_a_directory_removes_only_unowned_siblings() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("tmp");
    drop(abandoned(&parent, "gone", "app"));
    let held = abandoned(&parent, "held", "app");
    held.lock().unwrap();
    fs::create_dir(parent.join("unlocked")).unwrap();
    fs::write(parent.join("notes.txt"), b"").unwrap();
    drop(abandoned(root.path(), "outside", "app"));

    let directory = Directory::create(&parent, OsStr::new("app")).unwrap();

    assert!(!parent.join("gone").exists());
    assert!(!parent.join("gone.lock").exists());
    assert!(parent.join("held/app").is_file());
    assert!(parent.join("held.lock").is_file());
    assert!(parent.join("unlocked").is_dir());
    assert!(parent.join("notes.txt").is_file());
    assert!(root.path().join("outside/app").is_file());
    assert!(root.path().join("outside.lock").is_file());
    assert!(directory.path().is_dir());
    assert_eq!(directory.path().parent(), Some(parent.as_path()));
}

#[test]
fn dropping_a_directory_lets_the_next_sweep_skip_it() {
    let parent = tempfile::tempdir().unwrap();
    let directory = Directory::create(parent.path(), OsStr::new("app")).unwrap();
    let path = directory.path().to_owned();
    fs::write(path.join("app"), b"program").unwrap();
    assert_eq!(super::sweep(parent.path()), 0);
    assert!(path.join("app").is_file());
    drop(directory);
    assert!(!path.exists());
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
}

// Windows refuses to remove a running executable. A directory standing in
// for it fails to be removed as a file on every platform.
#[test]
fn sweep_keeps_a_directory_whose_executable_cannot_be_removed() {
    let parent = tempfile::tempdir().unwrap();
    drop(abandoned(parent.path(), "running", "python.dll"));
    fs::create_dir_all(parent.path().join("running/app/data")).unwrap();
    fs::write(parent.path().join("running.lock"), "app").unwrap();
    assert_eq!(super::sweep(parent.path()), 0);
    assert!(parent.path().join("running/python.dll").is_file());
    assert!(parent.path().join("running.lock").is_file());
}

#[test]
fn sweep_ignores_executable_names_outside_the_directory() {
    let parent = tempfile::tempdir().unwrap();
    fs::write(parent.path().join("kept"), b"").unwrap();
    drop(abandoned(parent.path(), "gone", "app"));
    fs::write(parent.path().join("gone.lock"), "../kept").unwrap();
    assert_eq!(super::sweep(parent.path()), 1);
    assert!(parent.path().join("kept").is_file());
    assert!(!parent.path().join("gone").exists());
}

#[cfg(unix)]
#[test]
fn sweep_never_follows_a_link_out_of_the_parent() {
    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("tmp");
    let outside = abandoned(root.path(), "outside", "app");
    drop(outside);
    fs::create_dir(&parent).unwrap();
    unix_fs::symlink(root.path().join("outside"), parent.join("link")).unwrap();
    fs::write(parent.join("link.lock"), "app").unwrap();
    assert_eq!(super::sweep(&parent), 0);
    assert!(root.path().join("outside/app").is_file());
}
