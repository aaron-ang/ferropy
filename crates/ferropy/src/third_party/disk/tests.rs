use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;

#[test]
fn refuses_paths_through_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("real")).unwrap();
    fs::write(root.join("real/file"), "").unwrap();
    symlink(root.join("real"), root.join("link")).unwrap();
    symlink(root.join("real/file"), root.join("real/alias")).unwrap();
    assert!(is_plain(root, Path::new("real/file")).unwrap());
    assert!(!is_plain(root, Path::new("link/file")).unwrap());
    assert!(!is_plain(root, Path::new("real/alias")).unwrap());
}

#[test]
fn treats_only_missing_paths_as_absent() {
    let dir = tempfile::tempdir().unwrap();
    let denied = dir.path().join("denied");
    fs::create_dir(&denied).unwrap();
    assert_eq!(
        names(&dir.path().join("missing")).unwrap(),
        Vec::<String>::new()
    );
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads the directory anyway.
    let enforced = fs::read_dir(&denied).is_err();
    let listed = names(&denied);
    fs::set_permissions(&denied, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(listed.is_err(), enforced);
}
