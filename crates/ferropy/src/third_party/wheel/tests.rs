use std::{collections::BTreeSet, fs::File, io::Write as _, path::Path};

use ruff_db::system::SystemPathBuf;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{
    codegen::Sources,
    third_party::{Bundled, Location},
};

fn sources(root: &Path) -> Sources {
    let root = SystemPathBuf::from_path_buf(root.to_path_buf()).unwrap();
    Sources {
        python: "3.14".parse().unwrap(),
        modules: vec![root.join("pkg/__init__.py")],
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

fn resources(path: &Path) -> anyhow::Result<Vec<(String, Vec<u8>)>> {
    super::resources(path, &sources(path.parent().unwrap())).map(|selection| {
        selection
            .files
            .into_iter()
            .map(|(_, name, contents)| (name, contents))
            .chain(selection.licenses)
            .collect()
    })
}

fn wheel(path: &Path, entries: &[(&str, &str)], record: &str) {
    let mut archive = ZipWriter::new(File::create(path).unwrap());
    for &(name, contents) in entries.iter().chain(&[
        (
            "demo-1.0.dist-info/WHEEL",
            "Wheel-Version: 1.0\nRoot-Is-Purelib: true\n",
        ),
        ("demo-1.0.dist-info/RECORD", record),
    ]) {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(contents.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
}

#[test]
fn uses_recorded_resources_with_wheel_installation_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo-1.0-py3-none-any.whl");
    wheel(
        &path,
        &[
            ("pkg/__init__.py", ""),
            ("pkg/data.txt", "data"),
            ("pkg/unrecorded.txt", "exclude"),
            ("pkg/window.pyw", "source"),
            ("pkg/a,b.txt", "comma"),
            ("demo-1.0.dist-info/licenses/LICENSE", "license"),
            ("pkg/__pycache__/compiled.pyc", "bytecode"),
            ("demo-1.0.data/purelib/pkg/pure.txt", "pure"),
            ("demo-1.0.data/platlib/pkg/platform.txt", "platform"),
            ("demo-1.0.data/scripts/tool", "not resource"),
        ],
        concat!(
            "pkg/__init__.py,,\n",
            "pkg/data.txt,,\n",
            "pkg/window.pyw,,\n",
            "\"pkg/a,b.txt\",,\n",
            "demo-1.0.dist-info/licenses/LICENSE,,\n",
            "pkg/__pycache__/compiled.pyc,,\n",
            "demo-1.0.data/purelib/pkg/pure.txt,,\n",
            "demo-1.0.data/platlib/pkg/platform.txt,,\n",
            "demo-1.0.data/scripts/tool,,\n",
            "../outside.txt,,\n",
        ),
    );
    assert_eq!(
        resources(&path).unwrap(),
        [
            ("pkg/data.txt".to_owned(), b"data".to_vec()),
            ("pkg/a,b.txt".to_owned(), b"comma".to_vec()),
            ("pkg/pure.txt".to_owned(), b"pure".to_vec()),
            ("pkg/platform.txt".to_owned(), b"platform".to_vec()),
            (
                "ferropy-licenses/demo/LICENSE".to_owned(),
                b"license".to_vec()
            ),
        ]
    );
}

#[test]
fn rejects_missing_recorded_resources_and_prefix_relative_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo-1.0-py3-none-any.whl");
    wheel(
        &path,
        &[("pkg/__init__.py", "")],
        "pkg/__init__.py,,\npkg/missing.txt,,\n",
    );
    let error = format!("{:#}", resources(&path).unwrap_err());
    assert!(error.contains("file not found"), "{error}");
    wheel(
        &path,
        &[("demo-1.0.data/data/share/config.txt", "config")],
        "demo-1.0.data/data/share/config.txt,,\n",
    );
    let error = format!("{:#}", resources(&path).unwrap_err());
    assert!(error.contains("no program-relative destination"), "{error}");
}

#[test]
fn maps_backend_source_roots_below_the_entry_directory() {
    let dir = tempfile::tempdir().unwrap();
    let mut sources = sources(dir.path());
    sources.modules = vec![
        sources.root.join("app.py"),
        sources.root.join("src../pkg/core.py"),
    ];
    let entries = vec!["pkg/core.py".to_owned()];
    let placement = super::placement::Placement::new(&entries, "demo.data/", &sources).unwrap();
    assert_eq!(placement.depth, 0);
    assert_eq!(
        placement.destination("pkg/data.txt").unwrap(),
        (Location::Program, "src../pkg/data.txt".to_owned())
    );
    assert_eq!(
        placement.destination("shared.txt").unwrap(),
        (Location::Program, "src../shared.txt".to_owned())
    );
}

#[test]
fn places_resources_only_where_one_location_has_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let mut sources = sources(dir.path());
    sources.root = sources.root.join("own");
    sources.modules = vec![sources.root.join("cli.py")];
    sources.files = [
        (0, "demo-1.0.dist-info/METADATA"),
        (0, "alpha/__init__.py"),
        (0, "pkg/__init__.py"),
        (1, "beta/__init__.py"),
        (1, "pkg/__init__.py"),
        (1, "pkg/right.py"),
    ]
    .into_iter()
    .map(|(site, name)| Bundled {
        path: dir.path().join(name),
        location: Location::Site(site),
        name: name.to_owned(),
    })
    .collect();
    let placement = |entries: &[&str]| {
        let entries: Vec<_> = entries.iter().map(|&entry| entry.to_owned()).collect();
        super::placement::Placement::new(&entries, "demo.data/", &sources).unwrap()
    };
    let editable = placement(&["own/cli.py", "demo-1.0.dist-info/METADATA"]);
    assert_eq!(
        editable.destination("shared.txt").unwrap(),
        (Location::Program, "../shared.txt".to_owned())
    );
    let installed = placement(&[
        "alpha/__init__.py",
        "beta/__init__.py",
        "pkg/__init__.py",
        "pkg/right.py",
    ]);
    assert_eq!(
        installed.destination("beta/data.txt").unwrap(),
        (Location::Site(1), "beta/data.txt".to_owned())
    );
    for ambiguous in ["pkg/data.txt", "shared.txt"] {
        let error = installed.destination(ambiguous).unwrap_err().to_string();
        assert!(error.contains("more than one possible"), "{error}");
    }
}

#[test]
fn ignores_redundant_parts_of_recorded_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut sources = sources(dir.path());
    sources.modules = vec![
        sources.root.join("app.py"),
        sources.root.join("src/pkg/__init__.py"),
    ];
    let path = dir.path().join("demo-1.0-py3-none-any.whl");
    let module = format!("pkg{}__init__.py", "/".repeat(64));
    let resources = [
        "pkg/./a.txt",
        "pkg//b.txt",
        "demo-1.0.data//purelib/pkg/c.txt",
    ];
    let mut entries = vec![(module.as_str(), "")];
    entries.extend(resources.map(|name| (name, "data")));
    let record = entries
        .iter()
        .map(|(name, _)| format!("{name},,"))
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    wheel(&path, &entries, &record);
    let selection = super::resources(&path, &sources).unwrap();
    let names: Vec<_> = selection.files.iter().map(|(_, name, _)| name).collect();
    assert_eq!(names, ["src/pkg/a.txt", "src/pkg/b.txt", "src/pkg/c.txt"]);
}

#[test]
fn rejects_ambiguous_backend_resource_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let mut sources = sources(dir.path());
    sources.modules = vec![
        sources.root.join("app.py"),
        sources.root.join("one/pkg/a.py"),
        sources.root.join("two/pkg/b.py"),
    ];
    let entries = vec!["pkg/a.py".to_owned(), "pkg/b.py".to_owned()];
    let placement = super::placement::Placement::new(&entries, "demo.data/", &sources).unwrap();
    assert!(placement.destination("pkg/data.txt").is_err());
}
