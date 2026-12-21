use std::{fs, slice};

#[cfg(unix)]
use std::os::unix::fs::symlink;

use indoc::indoc;

use super::*;

#[test]
#[cfg(unix)]
fn bundles_the_readable_files_a_distribution_records() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("site");
    let info = root.join("pkg-1.0.dist-info");
    fs::create_dir_all(&info).unwrap();
    fs::create_dir_all(root.join("pkg/__pycache__")).unwrap();
    fs::create_dir_all(root.join("pkg.libs")).unwrap();
    fs::create_dir_all(dir.path().join("outside")).unwrap();
    for file in [
        "pkg/__init__.py",
        "pkg/data.txt",
        "pkg/fast.cpython-314-x86_64-linux-gnu.so",
        "pkg.libs/libhelper-1a2b3c4d.so.1.0",
        "pkg/old.pyc",
        "pkg/__pycache__/x.pyc",
        "../outside/secret.py",
        "pkg-1.0.dist-info/LICENSE",
    ] {
        fs::write(root.join(file), "").unwrap();
    }
    symlink(dir.path().join("outside"), root.join("pkg/linked")).unwrap();
    fs::write(
            info.join("RECORD"),
            "pkg/__init__.py,,\npkg/data.txt,,\npkg/fast.cpython-314-x86_64-linux-gnu.so,,\n\
             pkg.libs/libhelper-1a2b3c4d.so.1.0,,\n\
             pkg/old.pyc,,\npkg/__pycache__/x.pyc,,\n../outside/secret.py,,\n\
             pkg/linked/secret.py,,\npkg/gone.py,,\npkg-1.0.dist-info/LICENSE,,\n\"pkg-1.0.dist-info/RECORD\",,\n",
        )
        .unwrap();
    let index = Index::read(slice::from_ref(&root)).unwrap();
    let names: Vec<_> = index
        .files(0)
        .unwrap()
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(
        names,
        [
            "pkg/__init__.py",
            "pkg/data.txt",
            "pkg/fast.cpython-314-x86_64-linux-gnu.so",
            "pkg.libs/libhelper-1a2b3c4d.so.1.0",
            "ferropy-licenses/pkg/LICENSE",
            "pkg-1.0.dist-info/LICENSE",
            "pkg-1.0.dist-info/RECORD",
        ]
    );
}

#[test]
fn reads_csv_paths_and_filters_unsafe_entries() {
    assert_eq!(
        entries(indoc! {r#"
            "pkg/a,b.txt",,
            "pkg/a""b.txt",,
            "pkg/a
            b.txt",,
            ../outside.txt,,
            /outside.txt,,
            pkg\outside.txt,,
            ,,
        "#})
        .unwrap(),
        ["pkg/a,b.txt", "pkg/a\"b.txt", "pkg/a\nb.txt"],
    );
}

#[test]
fn reports_the_record_path_for_invalid_rows() {
    let dir = tempfile::tempdir().unwrap();
    let info = dir.path().join("pkg-1.0.dist-info");
    fs::create_dir(&info).unwrap();
    let record = info.join("RECORD");
    fs::write(&record, "pkg/data.txt\n").unwrap();
    let error = Index::read(slice::from_ref(&dir.path().to_path_buf()))
        .err()
        .unwrap();
    assert_eq!(
        error.to_string(),
        format!("cannot read {}", record.display())
    );
    assert!(error.downcast_ref::<csv::Error>().is_some());
}
