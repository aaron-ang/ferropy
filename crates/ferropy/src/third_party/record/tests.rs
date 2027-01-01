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

// The `.pth` file of an editable install names the source directory or imports
// the module that does, and its metadata may name either.
#[test]
fn leaves_out_what_names_the_source_of_an_editable_install() {
    let dir = tempfile::tempdir().unwrap();
    let info = dir.path().join("pkg-1.0.dist-info");
    fs::create_dir_all(info.join("sboms")).unwrap();
    for (file, text) in [
        ("pkg.py", ""),
        (
            "__editable___pkg_finder.py",
            "MAPPING = {'pkg': '/home/me/pkg'}\n",
        ),
        ("other_finder.py", ""),
        (
            "__editable__.pkg.pth",
            "/home/me/pkg\nimport sys, __editable___pkg_finder; install()\nimport\tother_finder\n",
        ),
        (
            "pkg-1.0.dist-info/direct_url.json",
            r#"{"url": "file:///home/me/pkg", "dir_info": {"editable": true}}"#,
        ),
        ("pkg-1.0.dist-info/uv_cache.json", "{}"),
        ("pkg-1.0.dist-info/sboms/pkg.json", "/home/me/pkg"),
        ("pkg-1.0.dist-info/METADATA", ""),
    ] {
        fs::write(dir.path().join(file), text).unwrap();
    }
    fs::write(
        info.join("RECORD"),
        indoc! {"
            pkg.py,,
            __editable___pkg_finder.py,,
            other_finder.py,,
            __editable__.pkg.pth,,
            pkg-1.0.dist-info/direct_url.json,,
            pkg-1.0.dist-info/uv_cache.json,,
            pkg-1.0.dist-info/sboms/pkg.json,,
            pkg-1.0.dist-info/METADATA,,
            pkg-1.0.dist-info/RECORD,,
        "},
    )
    .unwrap();
    let index = Index::read(&[dir.path().to_path_buf()]).unwrap();
    let names: Vec<_> = index
        .files(0)
        .unwrap()
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(
        names,
        [
            "pkg.py",
            "pkg-1.0.dist-info/METADATA",
            "pkg-1.0.dist-info/RECORD"
        ]
    );
}

#[test]
fn finds_nested_metadata_without_a_record() {
    let dir = tempfile::tempdir().unwrap();
    let licenses = dir.path().join("pkg-1.0.dist-info/licenses");
    fs::create_dir_all(&licenses).unwrap();
    fs::write(licenses.join("LICENSE"), "").unwrap();
    let index = Index::read(&[dir.path().to_path_buf()]).unwrap();
    let path = licenses.join("LICENSE");
    assert_eq!(
        index.metadata(0).unwrap(),
        [(path, "pkg-1.0.dist-info/licenses/LICENSE".to_owned())]
    );
}

// The `.pth` file of a wheel may import a module that the program uses too.
#[test]
fn keeps_modules_that_the_pth_file_of_a_local_wheel_imports() {
    let dir = tempfile::tempdir().unwrap();
    let info = dir.path().join("pkg-1.0.dist-info");
    fs::create_dir(&info).unwrap();
    fs::write(dir.path().join("startup.pth"), "import helper\n").unwrap();
    fs::write(dir.path().join("helper.py"), "").unwrap();
    fs::write(
        info.join("direct_url.json"),
        r#"{"url": "file:///home/me/pkg.whl", "archive_info": {}}"#,
    )
    .unwrap();
    fs::write(info.join("RECORD"), "startup.pth,,\nhelper.py,,\n").unwrap();
    let index = Index::read(&[dir.path().to_path_buf()]).unwrap();
    assert_eq!(
        index.files(0).unwrap(),
        [(dir.path().join("helper.py"), "helper.py".to_owned())]
    );
}

#[test]
fn removes_local_paths_from_metadata() {
    let clean = |name: &str, text: &str| {
        String::from_utf8(without_local_paths(name, text.into()).unwrap()).unwrap()
    };
    assert_eq!(
        clean(
            "pkg-1.0.dist-info/METADATA",
            indoc! {"
                Name: pkg
                Requires-Dist: dep[fast] @ file:///home/me/dep ; python_version >= '3.11'
                Requires-Dist: far @ https://example.com/far.whl
                Requires-Dist: near >=1
                Requires-Dist: bare @ /home/me/bare.whl
                Requires-Dist: folded @
                 file:///home/me/folded
                Requires-Dist: not valid @ file:///home/me/dep

                Requires-Dist: text @ file:///example
            "}
        ),
        indoc! {"
            Name: pkg
            Requires-Dist: dep[fast] ; python_full_version >= '3.11'
            Requires-Dist: far @ https://example.com/far.whl
            Requires-Dist: near >=1
            Requires-Dist: folded

            Requires-Dist: text @ file:///example
        "}
    );
    assert_eq!(
        clean(
            "pkg-1.0.dist-info/RECORD",
            "pkg.py,,\n/home/me/bin/pkg,,\n\"C:\\me\\pkg.exe\",,\n../../cache/home/me/pkg.pyc,,\n"
        ),
        "pkg.py,,\n"
    );
    let source = "Requires-Dist: dep @ file:///home/me/dep\n";
    assert_eq!(clean("pkg/METADATA", source), source);
}
