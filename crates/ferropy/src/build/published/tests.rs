use std::{fs, thread};

use super::binary;

#[test]
fn publication_survives_rebuilding_the_same_output() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app");
    let library = dir.path().join("python.dll");
    fs::write(&source, b"first program").unwrap();
    fs::write(&library, b"first library").unwrap();
    let libraries = ["python.dll".into()];
    let first = binary(&source, &libraries, dir.path()).unwrap();
    assert_eq!(binary(&source, &libraries, dir.path()).unwrap(), first);
    fs::write(&source, b"second program").unwrap();
    fs::write(&library, b"second library").unwrap();
    let second = binary(&source, &libraries, dir.path()).unwrap();
    assert_ne!(first, second);
    assert_eq!(fs::read(&first).unwrap(), b"first program");
    assert_eq!(
        fs::read(first.with_file_name("python.dll")).unwrap(),
        b"first library"
    );
    assert_eq!(fs::read(&second).unwrap(), b"second program");
    assert_eq!(
        fs::read(second.with_file_name("python.dll")).unwrap(),
        b"second library"
    );
}

#[test]
fn libraries_contribute_to_the_publication_identity() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app");
    let library = dir.path().join("python.dll");
    fs::write(&source, b"program").unwrap();
    fs::write(&library, b"first").unwrap();
    let libraries = ["python.dll".into()];
    let first = binary(&source, &libraries, dir.path()).unwrap();
    fs::write(&library, b"second").unwrap();
    let second = binary(&source, &libraries, dir.path()).unwrap();
    assert_ne!(first, second);
}

#[test]
fn concurrent_publishers_return_complete_identical_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app");
    fs::write(&source, b"program").unwrap();
    thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| binary(&source, &[], dir.path()).unwrap()))
            .collect();
        let outputs: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        for output in &outputs {
            assert_eq!(output, &outputs[0]);
            assert_eq!(fs::read(output).unwrap(), b"program");
        }
    });
}

#[cfg(unix)]
#[test]
fn publication_preserves_executable_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app");
    fs::write(&source, b"program").unwrap();
    let mut permissions = fs::metadata(&source).unwrap().permissions();
    permissions.set_mode(0o751);
    fs::set_permissions(&source, permissions).unwrap();
    let output = binary(&source, &[], dir.path()).unwrap();
    assert_eq!(
        fs::metadata(output).unwrap().permissions().mode() & 0o777,
        0o751
    );
}
