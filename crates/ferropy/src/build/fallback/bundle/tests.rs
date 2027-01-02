#[cfg(unix)]
use std::os::unix::fs as unix_fs;
use std::{
    collections::BTreeSet,
    fs,
    io::{Cursor, Read as _},
    path::{Path, PathBuf},
};

use ruff_db::system::SystemPathBuf;
use serde_json::json;
use zip::ZipArchive;

use crate::{
    build::{fallback::distribution::Python, resources::Resources},
    codegen::Sources,
    third_party::{Bundled, Location},
};

// Lay out a static `CPython` build with one standard library module and a
// pyc that a run of its interpreter left.
fn python(dir: &Path) -> Python {
    let python = dir.join("build/python");
    let lib = python.join("install/lib/python3.14");
    fs::create_dir_all(lib.join("__pycache__")).unwrap();
    fs::create_dir_all(python.join("licenses")).unwrap();
    fs::write(lib.join("os.py"), "sep = '/'\n").unwrap();
    fs::write(lib.join("__pycache__/os.cpython-314.pyc"), [0; 16]).unwrap();
    fs::write(python.join("licenses/LICENSE.txt"), "license\n").unwrap();
    Python {
        name: "build".to_owned(),
        dir: python,
    }
}

fn names(archive: &[u8]) -> Vec<String> {
    let archive = ZipArchive::new(Cursor::new(archive)).unwrap();
    archive
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect()
}

#[test]
fn rejects_archive_paths_that_cannot_be_extracted() {
    for name in ["../outside", "/absolute"] {
        let mut archive = super::Archive::new();
        archive.file(name, b"data").unwrap();
        assert!(archive.finish().is_err(), "{name}");
    }
}

#[cfg(windows)]
#[test]
fn rejects_windows_archive_filename_aliases() {
    for name in [
        "program/NUL",
        "program/CON.txt",
        "program/file.",
        "program/file ",
    ] {
        let mut archive = super::Archive::new();
        archive.file(name, b"data").unwrap();
        assert!(archive.finish().is_err(), "{name}");
    }
}

// The standard library is written beside the build once, and again only if
// that copy is damaged, without the build's pycs. The program has its own archive.
#[test]
fn archives_the_standard_library_separately() {
    let dir = tempfile::tempdir().unwrap();
    let python = python(dir.path());
    let metadata = json!({
        "python_paths": {"data": "install", "stdlib": "install/lib/python3.14"},
        "build_info": {"core": {"static_lib": "libpython3.14.a"}},
    });
    let root = dir.path().join("program");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.py"), "import os\n").unwrap();
    let root = SystemPathBuf::from_path_buf(root).unwrap();
    let sources = Sources {
        python: "3.14".parse().unwrap(),
        modules: vec![root.join("main.py")],
        root,
        files: Vec::new(),
        standard_library: BTreeSet::new(),
        embedded: Vec::new(),
        native: None,
        units: 1,
        marked: 0,
        warnings: Vec::new(),
    };
    let build = || super::stdlib(&python, &metadata, &sources).unwrap();

    let written = build();
    let cached: Vec<_> = fs::read_dir(dir.path().join("build"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("stdlib-"))
        .collect();
    let [cached] = &cached[..] else {
        panic!("{cached:?}");
    };
    assert_eq!(build(), written);
    let cached = dir.path().join("build").join(cached);
    fs::write(&cached, "truncated").unwrap();
    assert_eq!(build(), written);
    let stdlib = [
        "lib/python3.14/os.py",
        "lib/python3.14/lib-dynload/",
        "ferropy-licenses/LICENSE.txt",
    ];
    assert_eq!(names(&fs::read(&cached).unwrap()), stdlib);
    let program = ["program/__main__.py", "program/main.py", "program/"];
    assert_eq!(names(&written), stdlib);
    assert_eq!(
        names(&super::archive(&sources, &Resources::default()).unwrap()),
        program
    );
}

#[test]
fn standard_library_packages_keep_regular_resources() {
    let dir = tempfile::tempdir().unwrap();
    let kept = [
        "module.py",
        "package/Grammar.txt",
        "package/__init__.py",
        "package/data/grammar.pickle",
        "package/data/image.png",
        "package/data/settings.json",
        "package/template",
    ];
    let omitted = [
        "root-data.txt",
        "__pycache__/module.pyc",
        "config-3.14/Makefile",
        "config-3.14/config.py",
        "lib-dynload/extension.so",
        "site-packages/installed/data.txt",
        "test/data.txt",
        "test/__init__.py",
        "turtle.py",
        "package/__pycache__/cached.py",
        "package/__pycache__/cached.pyc",
        "package/stale.pyc",
        "package/stale.pyo",
        "package/build.o",
        "package/build.obj",
        "package/build.a",
        "package/build.lib",
    ];
    for name in kept.into_iter().chain(omitted) {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"resource\0\xff").unwrap();
    }
    let mut archive = super::Archive::new();
    archive
        .stdlib(dir.path(), "stdlib/", Some(&["test", "turtle"]))
        .unwrap();
    let contents = archive.finish().unwrap();
    assert_eq!(names(&contents), kept.map(|name| format!("stdlib/{name}")));
    let mut archive = ZipArchive::new(Cursor::new(contents)).unwrap();
    for name in kept {
        let mut contents = Vec::new();
        archive
            .by_name(&format!("stdlib/{name}"))
            .unwrap()
            .read_to_end(&mut contents)
            .unwrap();
        assert_eq!(contents, b"resource\0\xff");
    }
}

#[cfg(unix)]
#[test]
fn standard_library_resources_do_not_follow_symbolic_links() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("package");
    fs::create_dir(&package).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let resource = outside.path().join("resource.txt");
    fs::write(&resource, "outside").unwrap();
    unix_fs::symlink(&resource, package.join("linked.txt")).unwrap();
    unix_fs::symlink(outside.path(), package.join("linked-directory")).unwrap();
    let mut archive = super::Archive::new();
    archive
        .stdlib(dir.path(), "stdlib/", Some(&["test", "turtle"]))
        .unwrap();
    assert_eq!(names(&archive.finish().unwrap()), Vec::<String>::new());
}

#[test]
fn embedded_modules_replace_duplicate_installed_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = SystemPathBuf::from_path_buf(dir.path().to_path_buf()).unwrap();
    fs::write(dir.path().join("main.py"), "import ferropy\n").unwrap();
    let installed = dir.path().join("installed.py");
    fs::write(&installed, "installed\n").unwrap();
    let sources = Sources {
        python: "3.14".parse().unwrap(),
        modules: vec![root.join("main.py")],
        root,
        files: vec![
            (PathBuf::new(), Location::Program, "ferropy/"),
            (installed.clone(), Location::Program, "ferropy/__init__.py"),
            (installed.clone(), Location::Program, "ferropy/helper.py"),
            (installed.clone(), Location::Site(0), "ferropy/__init__.py"),
            (installed, Location::Licenses, "NOTICE.txt"),
        ]
        .into_iter()
        .map(|(path, location, name)| Bundled {
            path,
            location,
            name: name.to_owned(),
        })
        .collect(),
        standard_library: BTreeSet::new(),
        embedded: vec![
            ("ferropy/__init__.py", "embedded\n"),
            ("ferropy-licenses/NOTICE.txt", "embedded license\n"),
        ],
        native: None,
        units: 1,
        marked: 0,
        warnings: Vec::new(),
    };
    let contents = super::archive(&sources, &Resources::default()).unwrap();
    let mut archive = ZipArchive::new(Cursor::new(contents)).unwrap();
    let mut marker = String::new();
    archive
        .by_name("program/ferropy/__init__.py")
        .unwrap()
        .read_to_string(&mut marker)
        .unwrap();
    assert_eq!(marker, "embedded\n");
    let mut helper = String::new();
    archive
        .by_name("program/ferropy/helper.py")
        .unwrap()
        .read_to_string(&mut helper)
        .unwrap();
    assert_eq!(helper, "installed\n");
    for (name, expected) in [
        ("program/ferropy-licenses/NOTICE.txt", "embedded license\n"),
        ("ferropy-licenses/NOTICE.txt", "installed\n"),
        ("site/0/ferropy/__init__.py", "installed\n"),
    ] {
        let mut text = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, expected);
    }
}
