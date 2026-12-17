use std::fs;

use super::*;

fn target(free_threaded: bool) -> Target {
    let tag = if free_threaded { "314t" } else { "314" };
    Target {
        suffixes: [
            format!(".cpython-{tag}-x86_64-linux-gnu.so"),
            ABI3.to_owned(),
            ".so".to_owned(),
        ]
        .to_vec(),
        free_threaded,
    }
}

fn found(target: &Target, directory: &Path, stem: &str) -> Option<String> {
    match target.find(directory, stem).unwrap()? {
        Extension::Loads(path) => Some(
            path.strip_prefix(directory)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/"),
        ),
        Extension::Refused(reason) => Some(format!("refused {reason}")),
    }
}

#[test]
fn finds_extension_modules_as_cpython_does() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for file in [
        "fast.py",
        "fast.abi3.so",
        "fast.cpython-314-x86_64-linux-gnu.so",
        "other.cpython-313-x86_64-linux-gnu.so",
        "plain.so",
        "stable.abi3.so",
        "pkg/__init__.abi3.so",
        "pkg.cpython-314-x86_64-linux-gnu.so",
        "source/__init__.py",
        "source.so",
        "namespace/data.txt",
        "namespace.so",
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    // CPython takes only files as modules and as a package's `__init__`.
    for directory in [
        "folder.cpython-314-x86_64-linux-gnu.so",
        "hollow/__init__.py",
    ] {
        fs::create_dir_all(root.join(directory)).unwrap();
    }
    fs::write(root.join("hollow.so"), "").unwrap();
    let gil = target(false);
    let found = |stem| found(&gil, root, stem);
    assert_eq!(
        found("fast").as_deref(),
        Some("fast.cpython-314-x86_64-linux-gnu.so")
    );
    assert_eq!(found("other"), None);
    assert_eq!(found("plain").as_deref(), Some("plain.so"));
    assert_eq!(found("pkg").as_deref(), Some("pkg/__init__.abi3.so"));
    assert_eq!(found("source"), None);
    assert_eq!(found("namespace").as_deref(), Some("namespace.so"));
    assert_eq!(found("folder"), None);
    assert_eq!(found("hollow").as_deref(), Some("hollow.so"));

    let free = target(true);
    assert_eq!(
        tests::found(&free, root, "stable").as_deref(),
        Some(
            "refused `stable.abi3.so`, a compiled extension module for the stable ABI, \
             which free-threaded CPython cannot run"
        )
    );
}
