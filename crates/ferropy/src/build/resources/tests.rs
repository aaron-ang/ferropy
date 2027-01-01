#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use ruff_db::system::SystemPathBuf;

use crate::codegen::Sources;

use super::{DataInclude, Resources};

fn sources(root: &Path) -> Sources {
    let root = SystemPathBuf::from_path_buf(root.to_path_buf()).unwrap();
    fs::write(root.join("app.py"), "import os\n").unwrap();
    Sources {
        python: "3.14".parse().unwrap(),
        modules: vec![root.join("app.py")],
        root,
        files: Vec::new(),
        standard_library: BTreeSet::new(),
        embedded: Vec::new(),
        native: None,
        units: 1,
        marked: 0,
        warnings: Vec::new(),
    }
}

#[test]
fn maps_data_without_escaping_the_program() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("project/nested");
    fs::create_dir_all(&entry).unwrap();
    let sources = sources(&entry);
    let file = root.path().join("names.txt");
    fs::write(&file, "names\n").unwrap();
    let includes = [format!("{}=../..", file.display()).parse().unwrap()];
    let resources = super::collect(&sources, &includes, &[]).unwrap();
    assert_eq!(resources.depth, 2);
    assert_eq!(resources.prefix(), "program/project/nested/");
    assert_eq!(resources.files["program/names.txt"], b"names\n");
    let includes = [format!("{}=pkg/../data", file.display()).parse().unwrap()];
    let resources = super::collect(&sources, &includes, &[]).unwrap();
    assert_eq!(resources.depth, 0);
    assert_eq!(resources.files["program/data/names.txt"], b"names\n");
}

#[cfg(unix)]
#[test]
fn preserves_colons_in_retained_source_directories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project:one/nested");
    fs::create_dir_all(&root).unwrap();
    let sources = sources(&root);
    let file = dir.path().join("names.txt");
    fs::write(&file, "names\n").unwrap();
    let include = format!("{}=../..", file.display()).parse().unwrap();
    let resources = super::collect(&sources, &[include], &[]).unwrap();
    assert_eq!(resources.prefix(), "program/project:one/nested/");
    assert_eq!(resources.files["program/names.txt"], b"names\n");
}

#[test]
fn rejects_data_that_replaces_an_empty_namespace_directory() {
    let root = tempfile::tempdir().unwrap();
    let mut sources = sources(root.path());
    sources
        .files
        .push((PathBuf::new(), "namespace/".to_owned()));
    let file = root.path().join("namespace");
    fs::write(&file, "data").unwrap();
    let include = format!("{}=.", file.display()).parse().unwrap();
    assert!(super::collect(&sources, &[include], &[]).is_err());
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn rejects_filename_aliases_on_case_insensitive_platforms() {
    let mut files = BTreeSet::from([super::paths::key("program/__main__.py")]);
    let mut directories = BTreeSet::new();
    assert!(
        super::paths::reserve(&mut files, &mut directories, "program/__MAIN__.PY", false).is_err()
    );
    files.insert(super::paths::key("program/café.txt"));
    assert!(
        super::paths::reserve(
            &mut files,
            &mut directories,
            "program/cafe\u{301}.txt",
            false
        )
        .is_err()
    );
}

#[test]
fn rejects_ambiguous_or_absolute_destinations() {
    for mapping in [
        "file",
        "=.",
        "file=",
        "file=/tmp",
        "file=C:/tmp",
        "file=..\\tmp",
        "file=bad\0name",
    ] {
        assert!(mapping.parse::<DataInclude>().is_err(), "{mapping:?}");
    }
}

#[test]
fn rejects_data_that_replaces_bundled_code_or_other_data() {
    let root = tempfile::tempdir().unwrap();
    let sources = sources(root.path());
    let file = root.path().join("app.py");
    let include = format!("{}=.", file.display())
        .parse::<DataInclude>()
        .unwrap();
    let error = super::collect(&sources, &[include], &[])
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("conflicts with bundled file"), "{error}");

    let mut resources = Resources::default();
    resources.add("data/a.txt", Vec::new()).unwrap();
    assert!(resources.add("data/./a.txt", Vec::new()).is_err());
}

#[cfg(unix)]
#[test]
fn rejects_symbolic_links_in_data_directories() {
    let root = tempfile::tempdir().unwrap();
    let sources = sources(root.path());
    fs::create_dir(root.path().join("data")).unwrap();
    symlink("../app.py", root.path().join("data/link")).unwrap();
    let include = format!("{}=data", root.path().join("data").display())
        .parse()
        .unwrap();
    let error = super::collect(&sources, &[include], &[])
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("not a regular file or directory"), "{error}");
}

#[test]
fn reads_only_valid_program_locations() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        super::layout::program(dir.path()).unwrap(),
        dir.path().join("program")
    );
    for location in [
        "../outside",
        "program/../outside",
        "/program/root",
        "program/bad\0name",
    ] {
        fs::write(dir.path().join(super::layout::LOCATION), location).unwrap();
        assert!(super::layout::program(dir.path()).is_err(), "{location}");
    }
    fs::write(dir.path().join(super::layout::LOCATION), "program/_/_").unwrap();
    assert_eq!(
        super::layout::program(dir.path()).unwrap(),
        dir.path().join("program/_/_")
    );
}

#[test]
fn splits_a_mapping_at_the_last_equals_sign() {
    let root = tempfile::tempdir().unwrap();
    let sources = sources(root.path());
    let file = root.path().join("key=value.txt");
    fs::write(&file, "data").unwrap();
    let include = format!("{}=data", file.display()).parse().unwrap();
    let resources = super::collect(&sources, &[include], &[]).unwrap();
    assert_eq!(resources.files["program/data/key=value.txt"], b"data");
}

#[test]
fn rejects_two_spellings_of_one_destination() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("project/nested");
    fs::create_dir_all(&entry).unwrap();
    let sources = sources(&entry);
    let includes = [("a", "."), ("b", "../nested")].map(|(directory, destination)| {
        let file = root.path().join(directory).join("x.txt");
        fs::create_dir(file.parent().unwrap()).unwrap();
        fs::write(&file, directory).unwrap();
        format!("{}={destination}", file.display()).parse().unwrap()
    });
    let error = super::collect(&sources, &includes, &[]).err().unwrap();
    assert!(
        error.to_string().contains("more than one data file"),
        "{error}"
    );
}
