use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;

use super::Artifact;

#[test]
fn temporary_artifact_owns_an_independent_copy_until_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("app");
    let library = dir.path().join("python.dll");
    fs::write(&executable, b"first program").unwrap();
    fs::write(&library, b"first library").unwrap();
    let libraries = ["python.dll".into()];
    let tmp = dir.path().join("tmp");
    let first = Artifact::temporary_in(&tmp, &executable, &libraries).unwrap();
    let first_path = first.path().to_owned();
    let second = Artifact::temporary_in(&tmp, &executable, &libraries).unwrap();
    assert_ne!(first.path(), second.path());
    fs::write(&executable, b"second program").unwrap();
    fs::write(&library, b"second library").unwrap();
    assert_eq!(fs::read(first.path()).unwrap(), b"first program");
    assert_eq!(
        fs::read(first.path().with_file_name("python.dll")).unwrap(),
        b"first library"
    );
    drop(first);
    assert!(!first_path.parent().unwrap().exists());
    assert!(!first_path.parent().unwrap().with_extension("lock").exists());
    assert!(second.path().exists());
}

#[test]
fn explicit_outputs_survive_dropping_the_artifact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app");
    fs::write(&path, b"program").unwrap();
    drop(Artifact::persistent(path.clone()));
    assert_eq!(fs::read(path).unwrap(), b"program");
}

#[cfg(unix)]
#[test]
fn temporary_artifact_preserves_executable_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("app");
    fs::write(&executable, b"program").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o751)).unwrap();
    let artifact = Artifact::temporary_in(&dir.path().join("tmp"), &executable, &[]).unwrap();
    assert_eq!(
        fs::metadata(artifact.path()).unwrap().permissions().mode() & 0o777,
        0o751
    );
}
