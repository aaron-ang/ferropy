use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime},
};

use super::distribution::Python;

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn age(path: &Path, time: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

// A copy that the target directory built before another one, or whose
// executable something else rebuilt, comes out newer than the last build,
// so Cargo rebuilds it. A copy built last stays as it is, so Cargo reuses
// its build.
#[test]
fn refresh_dates_a_copy_after_the_last_build() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    fs::create_dir_all(&target).unwrap();
    let copies = ["a", "b"].map(|name| {
        let copy = dir.path().join(name);
        fs::create_dir_all(copy.join("src")).unwrap();
        fs::write(copy.join("src/main.rs"), name).unwrap();
        copy
    });
    let [a, b] = &copies;
    let source = a.join("src/main.rs");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
    let executable = target.join("host");
    let build = |copy: &Path, contents: &str| {
        super::refresh(copy, &target).unwrap();
        fs::write(&executable, contents).unwrap();
        super::record(copy, &target, &executable).unwrap();
    };

    build(a, "a");
    age(&source, long_ago);
    super::refresh(a, &target).unwrap();
    assert_eq!(modified(&source), long_ago);

    build(b, "b");
    super::refresh(a, &target).unwrap();
    assert!(modified(&source) >= modified(&executable));

    build(a, "a");
    age(&source, long_ago);
    fs::write(&executable, "older").unwrap();
    super::refresh(a, &target).unwrap();
    assert!(modified(&source) >= modified(&executable));
}

// The LLVM that compiled libpython is read from the library once and then
// from the record beside the build, until the library's size or
// modification time changes.
#[test]
fn records_the_llvm_that_compiled_libpython() {
    let dir = tempfile::tempdir().unwrap();
    let python = Python {
        name: "build".to_owned(),
        dir: dir.path().join("build/python"),
    };
    fs::create_dir_all(&python.dir).unwrap();
    let library = Path::new("libpython.a");
    let path = python.dir.join(library);
    fs::write(&path, b"\0clang version 19.1.0 (x)\0").unwrap();
    let written = modified(&path);
    assert_eq!(super::built_llvm(&python, library).unwrap(), Some(19));

    fs::write(&path, b"\0clang version 99.1.0 (x)\0").unwrap();
    age(&path, written);
    assert_eq!(super::built_llvm(&python, library).unwrap(), Some(19));

    age(&path, written + Duration::from_secs(1));
    assert_eq!(super::built_llvm(&python, library).unwrap(), Some(99));

    fs::write(&path, b"no compiler named").unwrap();
    assert_eq!(super::built_llvm(&python, library).unwrap(), None);
    assert_eq!(super::built_llvm(&python, library).unwrap(), None);
}

// A library dated before the Unix epoch is read and recorded like any other.
#[test]
fn records_the_llvm_of_a_library_dated_before_the_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let python = Python {
        name: "build".to_owned(),
        dir: dir.path().join("build/python"),
    };
    fs::create_dir_all(&python.dir).unwrap();
    let library = Path::new("libpython.a");
    let path = python.dir.join(library);
    fs::write(&path, b"\0clang version 19.1.0 (x)\0").unwrap();
    let early = SystemTime::UNIX_EPOCH - Duration::from_hours(24);
    age(&path, early);
    assert_eq!(super::built_llvm(&python, library).unwrap(), Some(19));

    fs::write(&path, b"\0clang version 99.1.0 (x)\0").unwrap();
    age(&path, early);
    assert_eq!(super::built_llvm(&python, library).unwrap(), Some(19));

    age(&path, early - Duration::from_secs(1));
    assert_eq!(super::built_llvm(&python, library).unwrap(), Some(99));
}
